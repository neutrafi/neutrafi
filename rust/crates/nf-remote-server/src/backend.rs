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
    CaptureRequest, CaptureResult, ErrorCode, PositionGuidance, State, SurveyEnded, SurveyResume,
    SurveyRole, SurveyStatus,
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

    /// Apply the Correction switch without touching bypass.
    fn set_correction(&self, enabled: bool) -> Result<(), BackendError>;

    /// Momentary bypass. Must never clear the user's Correction switch.
    fn bypass_hold(&self) -> Result<(), BackendError>;

    /// End a momentary bypass without enabling Correction that was off.
    fn bypass_release(&self) -> Result<(), BackendError>;

    /// Activate an existing profile atomically.
    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError>;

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
