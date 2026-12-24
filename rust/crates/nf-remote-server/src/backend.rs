//! The seam between the protocol server and the desktop audio/profile layer.
//!
//! The server never owns playback state. It validates and routes NFRP messages
//! to a [`RemoteBackend`], which applies them to the real desktop objects. The
//! backend also owns the (currently desktop-local) room survey so the server
//! can stay a pure transport.
//!
//! Implementations must be fast and non-blocking: calls happen on the Tokio
//! connection task. File-backed profile operations in the desktop are small
//! JSON documents, which is why the desktop backend is synchronous.

use nf_remote_proto::{
    CaptureRequest, CaptureResult, ErrorCode, PositionGuidance, RemoteActionId, State, SurveyEnded,
    SurveyResume, SurveyRole, SurveyStatus,
};
use serde_json::Value;

/// Stateful operations the protocol server needs.
pub trait RemoteBackend: Send + Sync + 'static {
    /// Full authoritative control snapshot. The server overwrites `seq`,
    /// `survey` and (when absent) `updatedAt` before sending it.
    fn state(&self) -> State;

    /// Apply a master-volume value (already range-checked to 0–100).
    fn set_volume(&self, volume: f64) -> Result<(), BackendError>;

    /// Apply mute without touching volume.
    fn set_mute(&self, mute: bool) -> Result<(), BackendError>;

    /// Turn the main switch on or off without touching bypass.
    fn set_neutrafi(&self, enabled: bool) -> Result<(), BackendError>;

    /// Momentary bypass. Must never turn the main switch off.
    /// `true` when this call started the bypass, so it must end with the phone
    /// that asked; `false` when nothing changed.
    fn bypass_hold(&self) -> Result<bool, BackendError>;

    /// End a momentary bypass without turning on a main switch that was off.
    fn bypass_release(&self) -> Result<(), BackendError>;

    /// Activate an existing profile atomically.
    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError>;

    /// Switch the desktop's default output to an existing device, on the same
    /// path as choosing an output in the desktop Outputs page (v1.5).
    fn switch_output(&self, _device_id: &str) -> Result<(), BackendError> {
        Err(output_not_available(_device_id))
    }

    /// Keep the phone's redacted event log text (`phone_log`, v1.6). Called
    /// only for an authenticated phone. The desktop redacts again and writes
    /// it to its log folder. Default: the desktop does not keep phone logs.
    fn accept_phone_log(&self, _text: &str) -> Result<(), BackendError> {
        Err(BackendError::not_available(
            "This desktop does not keep phone logs.",
        ))
    }

    /// Join the active survey, or the named one, as the authenticated
    /// `device_id`. The backend decides whether that phone may take part (for
    /// a resumed survey, only a phone paired to it). Default: no survey support.
    fn join_survey(
        &self,
        _device_id: &str,
        _survey_id: Option<&str>,
        _role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        Err(BackendError::survey_not_active())
    }

    /// The survey this authenticated phone was paired to, when the desktop can
    /// continue it. Sent in `auth_ok` so the phone can show where it resumes.
    /// Default: nothing to resume.
    fn resume_hint(&self, _device_id: &str) -> Option<SurveyResume> {
        None
    }

    /// The live survey this phone may join. Its `state` carries it before it
    /// joins too, so a phone that is already connected can offer to join.
    /// Default: none.
    fn open_survey(&self, _device_id: &str) -> Option<SurveyStatus> {
        None
    }

    /// The phone has started recording and is ready for the sweep. The desktop
    /// should start playback without blocking this call. Default: the desktop
    /// cannot play a survey sweep.
    fn capture_ready(&self, _survey_id: &str, _point_id: &str) -> Result<(), BackendError> {
        Err(BackendError::not_available(
            "This desktop cannot play a survey sweep.",
        ))
    }

    /// Hand a fully reassembled, SHA-256-verified capture to the desktop.
    /// Default: capture is not supported.
    fn capture_complete(&self, _capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        Err(BackendError::capture_rejected(
            "This desktop is not accepting survey captures.",
        ))
    }

    /// The phone accepted a `mic_stream_request` and will send frames.
    fn mic_stream_started(&self, _survey_id: &str, _stream_no: u32) {}

    /// One frame of an open mic stream. Called on the connection task: hand
    /// the samples to a worker and return at once.
    fn mic_stream_chunk(&self, _chunk: MicStreamChunk) {}

    /// A mic stream ended. `reason` is `final`, `timeout`, `stopped`,
    /// `no_answer`, `unsupported`, `permission_denied`, `refused`,
    /// `disconnected`, or the phone's own `mic_stream_stop` reason.
    fn mic_stream_ended(&self, _survey_id: &str, _stream_no: u32, _reason: &str) {}

    /// The phone says it is held still or moving (`motion` capability).
    fn motion_state(&self, _survey_id: &str, _still: bool) {}

    /// The phone asked for a capture, or the last phone joined to `survey_id`,
    /// disconnected, so a capture the desktop waits for will not arrive. Keep
    /// it short: no other phone can join or leave meanwhile.
    fn phone_left(&self, _survey_id: &str) {}

    /// Something shown in the desktop's Remote status changed: a pairing
    /// window, a paired device, an authenticated connection, or a survey join.
    /// The desktop can refresh its settings and tray from this.
    fn status_changed(&self) {}

    /// Something went wrong that the server worked around. The desktop writes
    /// it to its log; `message` never holds a secret.
    fn warn(&self, _message: &str) {}

    /// The phone chose `action` on the current remote view (protocol v1.3).
    /// The server has already checked the survey, the revision and that the
    /// view offers the action; `value` matches the action's shape.
    fn remote_action(
        &self,
        _survey_id: &str,
        _action: RemoteActionId,
        _value: Option<&Value>,
    ) -> Result<(), BackendError> {
        Err(BackendError::not_available(
            "This desktop does not take remote actions yet.",
        ))
    }
}

/// What the server sends after a successful `survey_join`.
#[derive(Debug, Clone)]
pub struct SurveySession {
    /// Survey status mirrored inside `state`.
    pub status: SurveyStatus,
    /// First position guidance event.
    pub guidance: PositionGuidance,
    /// Capture request for the current point, when the desktop is ready.
    pub capture_request: Option<CaptureRequest>,
}

/// A complete phone capture after sequence and SHA-256 verification.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedPoint {
    /// Survey the capture belongs to.
    pub survey_id: String,
    /// Point id from `capture_request`.
    pub point_id: String,
    /// Always 48 000 in v1.
    pub sample_rate_hz: u32,
    /// Little-endian f32 samples, already decoded and hash-checked.
    pub samples: Vec<f32>,
    /// Lowercase hex SHA-256 of the concatenated little-endian bytes.
    pub sha256: String,
}

/// One binary `OVS1` frame of a phone mic stream (protocol v1.3).
#[derive(Debug, Clone, PartialEq)]
pub struct MicStreamChunk {
    pub survey_id: String,
    pub stream_no: u32,
    /// Index of the first sample since the stream began.
    pub first_sample: u64,
    /// Samples the phone dropped just before this frame; 0 when continuous.
    pub gap_samples: u64,
    /// 48 kHz mono samples.
    pub samples: Vec<f32>,
    /// The phone's last frame for this stream.
    pub final_frame: bool,
}

/// Desktop reaction to a capture.
#[derive(Debug, Clone)]
pub struct CaptureOutcome {
    /// Acoustic verdict sent to the phone.
    pub result: CaptureResult,
    /// Updated guidance after the point, if any.
    pub guidance: Option<PositionGuidance>,
    /// Next capture request for the current/next point.
    pub capture_request: Option<CaptureRequest>,
    /// Set when this capture completed the survey. The server sends
    /// `survey_ended` after the result and the final guidance.
    pub ended: Option<SurveyEnded>,
}

/// Error mapped directly onto an NFRP `error` payload.
#[derive(Debug, Clone, PartialEq)]
pub struct BackendError {
    /// Stable protocol code.
    pub code: ErrorCode,
    /// User-safe message, never containing secrets.
    pub message: String,
    /// Whether an immediate retry can succeed.
    pub retryable: bool,
    /// Optional machine-readable context.
    pub details: Option<Value>,
}

impl BackendError {
    /// Build an error with an explicit code and retryability.
    pub fn new(code: ErrorCode, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code,
            message: message.into(),
            retryable,
            details: None,
        }
    }

    /// The requested action is valid but unavailable right now.
    pub fn not_available(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotAvailable, message, true)
    }

    /// A well-formed request the desktop refuses.
    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::PermissionDenied, message, false)
    }

    /// No active survey, or a different survey than the one requested.
    pub fn survey_not_active() -> Self {
        Self::new(
            ErrorCode::SurveyNotActive,
            "No room survey is accepting a phone microphone.",
            true,
        )
    }

    /// The desktop refuses or cannot decode a capture.
    pub fn capture_rejected(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::CaptureRejected, message, true)
    }

    /// Unexpected desktop failure. The message must stay secret-free.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message, true)
    }
}

/// Convenience for simple backends that do not support a profile switch.
pub fn profile_not_available(profile_id: &str) -> BackendError {
    let mut error = BackendError::not_available("That profile is no longer on this desktop.");
    error.details = Some(serde_json::json!({ "profileId": profile_id }));
    error
}

/// The requested output is unknown, disconnected or cannot be switched to.
pub fn output_not_available(device_id: &str) -> BackendError {
    let mut error = BackendError::not_available("That output is no longer on this desktop.");
    error.details = Some(serde_json::json!({ "deviceId": device_id }));
    error
}
