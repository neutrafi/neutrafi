use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Phone platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    /// iOS.
    Ios,
    /// Android.
    Android,
    /// Anything else (a desktop test client, CLI, …).
    Other,
}

/// Optional protocol capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Volume/mute/main switch/profile control.
    Control,
    /// Join a survey as a phone microphone.
    SurveyMic,
    /// The phone can act as a remote for the desktop calibration flow (v1.3).
    RemoteActions,
    /// Continuous phone-mic audio in binary frames (v1.3).
    MicStream,
    /// The phone reports when it is held still (v1.3).
    Motion,
    /// The phone may switch the desktop output (v1.5).
    SwitchOutput,
    /// The phone may send its redacted event log for the desktop log folder (v1.6).
    PhoneLog,
}

/// Deserialize a capability list, ignoring names this build does not know
/// (protocol v1.3 §1). Every other enum stays strict.
pub(crate) fn known_capabilities<'de, D>(deserializer: D) -> Result<Vec<Capability>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let names: Vec<String> = Vec::deserialize(deserializer)?;
    Ok(names
        .into_iter()
        .filter_map(|name| serde_json::from_value(Value::String(name)).ok())
        .collect())
}

/// How a client authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    /// One-time token from the QR code.
    PairingToken,
    /// Six-digit code shown on the desktop.
    PairingCode,
    /// Short-lived resume token.
    SessionToken,
}

/// Corpus kind of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
    /// Speaker/room correction.
    Speaker,
    /// Headphone correction.
    Headphone,
    /// No correction.
    None,
}

/// Point capture state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointStatus {
    /// Not yet captured.
    Pending,
    /// The point to capture now.
    Current,
    /// Already captured.
    Captured,
}

/// Guidance verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuidanceAction {
    /// Move to a new place.
    Move,
    /// Stay still.
    Hold,
    /// Wait for the desktop.
    Wait,
    /// Survey complete.
    Done,
}

/// Why a survey ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurveyEndReason {
    /// All points captured.
    Completed,
    /// The user cancelled.
    Cancelled,
    /// The desktop ended it.
    DesktopEnded,
}

/// Phone role in a survey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurveyRole {
    /// The phone supplies the measurement microphone.
    PhoneMic,
}

/// PCM sample encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleEncoding {
    /// 32-bit little-endian float.
    #[serde(rename = "f32le")]
    F32le,
}

/// Stable error codes (protocol §10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Protocol major mismatch.
    UnsupportedVersion,
    /// Auth required or session expired.
    NotAuthenticated,
    /// Wrong, burned or forgotten credential.
    PairingInvalid,
    /// Pairing window closed.
    PairingExpired,
    /// Too many requests.
    RateLimited,
    /// Unknown `type`.
    UnknownMessage,
    /// Malformed or out-of-range field.
    InvalidArgument,
    /// Valid request that cannot be satisfied now.
    NotAvailable,
    /// Desktop denied the action.
    PermissionDenied,
    /// No active survey.
    SurveyNotActive,
    /// Capture refused.
    CaptureRejected,
    /// Frame/upload over limit.
    MessageTooLarge,
    /// Unexpected desktop failure.
    Internal,
    /// `remote_action.revision` is older than the current view; retryable (v1.3).
    StaleView,
}
