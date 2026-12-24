use super::{
    Deserialize, LinkError, PairedDevice, RemoteActionId, RestoreFailure, Serialize, ServerError,
    StoreError, SurveyError, SurveySnapshot, Value,
};
use nf_remote_server::PairingQuestion;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairing {
    pub code: String,
    pub uri: String,
    pub expires_at_ms: u64,
    pub expires_in_sec: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    /// The user has switched Remote on for this app run.
    pub enabled: bool,
    /// The listener is running.
    pub running: bool,
    pub desktop_name: String,
    pub pin: Option<String>,
    pub port: Option<u16>,
    pub host: Option<String>,
    pub path: Option<String>,
    pub mdns: bool,
    pub pairing: Option<RemotePairing>,
    /// A phone that sent the right code and waits to be allowed.
    pub pairing_question: Option<PairingQuestion>,
    /// Authenticated phone connections open right now (sockets, not devices).
    pub connected_phones: usize,
    /// Paired device ids with at least one open authenticated connection.
    pub connected_device_ids: Vec<String>,
    /// Why the listener could not start, when it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A paired phone plus whether it has an open authenticated connection.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDeviceEntry {
    #[serde(flatten)]
    pub device: PairedDevice,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDevices {
    pub devices: Vec<RemoteDeviceEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSurveyStatus {
    /// Whether a survey is accepting phone captures.
    pub active: bool,
    /// A phone is joined to the survey right now.
    pub phone_connected: bool,
    /// Current survey snapshot, when active.
    pub survey: Option<SurveySnapshot>,
    /// Arming details while a pairing window is open.
    pub pairing: Option<RemotePairing>,
    /// The remote listener status this survey belongs to.
    pub remote: RemoteStatus,
}

/// Structured command error, matching the `{ code, message }` shape the UI
/// already normalizes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteError {
    pub code: String,
    pub message: String,
}

impl RemoteError {
    pub(crate) fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Error code for a Remote start that found no local network yet; it is retried.
pub(crate) const NO_NETWORK_CODE: &str = "remote.no_network";

impl From<ServerError> for RemoteError {
    fn from(error: ServerError) -> Self {
        let code = match error {
            ServerError::NoLocalNetwork => NO_NETWORK_CODE,
            _ => "remote",
        };
        Self::new(code, error.to_string())
    }
}

impl From<StoreError> for RemoteError {
    fn from(error: StoreError) -> Self {
        Self::new("remote.store", error.to_string())
    }
}

impl From<std::io::Error> for RemoteError {
    fn from(error: std::io::Error) -> Self {
        Self::new("remote.io", error.to_string())
    }
}

impl From<SurveyError> for RemoteError {
    fn from(error: SurveyError) -> Self {
        let code = match error {
            SurveyError::AlreadyActive | SurveyError::ResumeBlocked => "remote.survey.active",
            SurveyError::Link(LinkError::Expired) => "remote.survey.link_expired",
            SurveyError::Link(LinkError::PinChanged) => "remote.survey.link_pin",
            SurveyError::NotActive => "remote.survey.not_active",
            SurveyError::InvalidSweep(_) => "remote.survey.sweep",
            SurveyError::Io(_) | SurveyError::Sidecar(_) => "remote.survey.io",
            SurveyError::CaptureBusy => "measure.busy",
            SurveyError::CaptureCancelled => "measure.cancelled",
            SurveyError::PhoneLeft => "remote.capture.phone_left",
            SurveyError::CaptureTimeout => "remote.capture.timeout",
            // The survey screen reads it as the code of a wired sweep.
            SurveyError::Playback { code, message } => return Self::new(code, message),
            SurveyError::CaptureFailed(_) => "remote.capture.failed",
            _ => "remote.survey",
        };
        Self::new(code, error.to_string())
    }
}

/// Payload of [`REMOTE_ACTION_EVENT`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteActionNotice {
    pub survey_id: String,
    pub action: RemoteActionId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

/// Outcome of resuming a saved phone survey.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSurveyResume {
    /// Survey status after the resume. The paired phone's join is reflected in
    /// `survey.phoneJoined` and `survey.joinRejection` once it reconnects.
    pub status: RemoteSurveyStatus,
    /// Positions restored from the desktop's recordings.
    pub restored_positions: usize,
    /// Recordings that could not be reloaded, each with its reason.
    pub restore_failures: Vec<RestoreFailure>,
}

/// One capture the survey screen asks the phone for.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneCaptureRequest {
    /// Wizard draft the recording is stored under.
    pub draft_id: String,
    pub point_id: String,
    /// `left`, `right` or `both`.
    pub channel: String,
    pub label: String,
    /// Output of the survey, also when another one is the default now.
    pub output_uid: String,
    /// Output channels carrying the sweep.
    pub output_route: Vec<u16>,
    /// Sweep level, dBFS: the one the level check used.
    pub level_dbfs: f32,
    /// Keep the live correction on (the verification sweep).
    #[serde(default)]
    pub keep_live_processing: bool,
}

/// `room_phone_level_check` input.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLevelRequest {
    /// Output of the survey.
    pub output_uid: String,
    /// Output channel for the burst; the first of the output when absent.
    pub output_channel: Option<u16>,
    /// Burst RMS level, dBFS.
    pub level_dbfs: f32,
    /// Output sample rate for the burst.
    pub sample_rate: u32,
}

/// What the phone heard, in the shape of the wired level check.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLevelDto {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
    pub snr_db: Option<f32>,
    pub clipped: bool,
    /// The phone's microphone removes quiet sounds.
    pub processed: bool,
    pub bands: nf_room::BandLevels,
}
