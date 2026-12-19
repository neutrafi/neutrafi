//! Serializable survey state and events for the phone hand-off and the UI.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Capture state of one position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurveyPointStatus {
    /// Not captured yet.
    Pending,
    /// The point the phone should capture now.
    Current,
    /// Captured and stored.
    Captured,
}

/// A capture that reached the desktop and was deconvolved to an IR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRecord {
    /// Point id.
    pub point_id: String,
    /// Number of f32 samples received.
    pub sample_count: usize,
    /// SHA-256 of all received little-endian bytes.
    pub sha256: String,
    /// Estimated SNR of the IR, when analysis succeeded.
    pub snr_db: Option<f64>,
    /// Direct-arrival delay in the windowed IR, when analysis succeeded.
    pub direct_delay_samples: Option<f64>,
    /// Sweep onset relative to the first recorded sample, when located.
    pub onset_delay_samples: Option<f64>,
    /// Estimated phone/desktop clock drift, when measurable.
    pub drift_ppm: Option<f64>,
    /// Accumulated drift over the sweep, in milliseconds.
    pub drift_ms: Option<f64>,
    /// Non-fatal quality warning shown in the capture result.
    pub warning: Option<String>,
    /// Host time of the desktop's first played sweep sample, when reported.
    pub playback_start_host_time_ns: Option<u64>,
    /// App-data-relative path of the mono float WAV impulse response.
    pub ir_path: Option<String>,
    /// SHA-256 of the WAV sidecar.
    pub ir_sha256: Option<String>,
    /// Analysis cache id, when the shell registered the IR.
    pub analysis_id: Option<String>,
    /// Desktop clock when the capture was accepted.
    pub captured_at_ms: u64,
}

/// Per-position capture phase shown in the desktop hand-off sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapturePhase {
    /// Not this position's turn yet.
    Pending,
    /// The phone has the request and may start recording.
    Ready,
    /// The desktop is playing the sweep.
    Playing,
    /// Playback finished; the phone is recording/uploading.
    Uploading,
    /// The point was accepted and converted to an IR.
    Captured,
    /// Playback or ingest failed; the point can be retried.
    Failed,
}

/// One position in the survey.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyPointView {
    /// Protocol point id.
    pub id: String,
    /// Short label.
    pub label: String,
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
    /// Human-readable placement note.
    pub note: String,
    /// Capture state.
    pub status: SurveyPointStatus,
    /// Whether this point has an accepted capture.
    pub captured: bool,
    /// Capture-handshake phase.
    pub phase: CapturePhase,
    /// Desktop host time of the first played sweep sample, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback_start_host_time_ns: Option<u64>,
    /// Capture details when captured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureRecord>,
}

/// Serializable survey state for the phone-hand-off UI and diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveySnapshot {
    /// Stable survey id.
    pub survey_id: String,
    /// Display name.
    pub name: String,
    /// 1-based current point number.
    pub point_index: u32,
    /// Total points.
    pub point_count: u32,
    /// Whether a phone has joined as a measurement mic.
    pub phone_joined: bool,
    /// Whether every point has been captured.
    pub completed: bool,
    /// Unix milliseconds when the survey started.
    pub started_at_ms: u64,
    /// Sweep and capture parameters.
    pub sweep: SweepSettings,
    /// Every position with its status.
    pub points: Vec<SurveyPointView>,
    /// Accepted captures in point order.
    pub captures: Vec<CaptureRecord>,
    /// Restored from a saved link after a desktop restart.
    #[serde(default)]
    pub resumed: bool,
    /// Why the last phone join was refused, when it was.
    #[serde(default)]
    pub join_rejection: Option<String>,
}

/// Events the desktop shell publishes for the phone hand-off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurveyEvent {
    /// A phone joined the active survey.
    PhoneJoined {
        /// Survey id.
        survey_id: String,
        /// Current 1-based point.
        point_index: u32,
        /// Total points.
        point_count: u32,
    },
    /// A requested capture was stored.
    CaptureReceived {
        /// Survey id.
        survey_id: String,
        /// Spot id in the draft.
        point_id: String,
        /// Speaker the sweep played on.
        channel: CaptureChannel,
        /// Estimated SNR, when available.
        snr_db: Option<f64>,
    },
    /// The phone is recording and the sweep for a requested capture started.
    SweepStarted {
        /// Survey id.
        survey_id: String,
        /// Spot id in the draft.
        point_id: String,
        /// Expected recording length in milliseconds.
        duration_ms: u32,
    },
    /// The survey stopped for any reason.
    SurveyEnded {
        /// Survey id.
        survey_id: String,
        /// Why it ended.
        reason: SurveyEndReason,
    },
}

impl SurveyEvent {
    /// Stable Tauri event name for this value.
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::PhoneJoined { .. } => "remote-survey:phone-joined",
            Self::CaptureReceived { .. } => "remote-survey:capture-received",
            Self::SweepStarted { .. } => "remote-survey:sweep-started",
            Self::SurveyEnded { .. } => "remote-survey:ended",
        }
    }
}
