//! Capture channel, handle inputs and the capture store error type.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Channel a capture was measured on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureChannel {
    /// Left speaker.
    Left,
    /// Right speaker.
    Right,
    /// One capture that applies to both channels (mono/sub-only setup).
    Both,
}

impl CaptureChannel {
    /// Stable lower-case label used in JSON and handle strings.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Both => "both",
        }
    }

    /// Parse the UI spelling (`L`, `left`, `R`, `right`, `both`, `mono`).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "l" | "left" => Some(Self::Left),
            "r" | "right" => Some(Self::Right),
            "b" | "both" | "mono" | "sub" => Some(Self::Both),
            _ => None,
        }
    }
}

/// A point on the smoothed magnitude preview.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturePreviewPoint {
    /// Frequency in Hz.
    pub hz: f64,
    /// Magnitude in dB, normalised to 0 dB at the mean of 500 Hz to 2 kHz.
    pub db: f64,
}

/// One capture handed to [`CaptureStore::insert`].
#[derive(Clone, Debug)]
pub struct NewCapture {
    /// Survey (draft) id.
    pub survey_id: String,
    /// Listening-position id.
    pub point_id: String,
    /// Human label shown by the wizard.
    pub label: String,
    /// Measured channel.
    pub channel: CaptureChannel,
    /// Native sample rate.
    pub sample_rate: u32,
    /// Extracted impulse response.
    pub samples: Vec<f64>,
    /// Travel time of the direct sound, when a loopback reference exists. The
    /// impulse response alone cannot tell: it starts a fixed time before it.
    pub arrival_ms: Option<f64>,
    /// Whether the raw capture clipped.
    pub clipped: bool,
    /// Clock drift between input and output, when a loopback reference exists.
    pub drift_ppm: Option<f64>,
    /// Drift warning text supplied by the measurement session.
    pub drift_warning: Option<String>,
}

/// Small handle + metrics returned to the UI after a capture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSummary {
    /// Opaque handle, `survey/position/channel`.
    pub handle: String,
    /// Survey id.
    pub survey_id: String,
    /// Position id.
    pub point_id: String,
    /// Measured channel.
    pub channel: CaptureChannel,
    /// Label shown by the wizard.
    pub label: String,
    /// Native sample rate.
    pub sample_rate: u32,
    /// IR length in samples.
    pub samples: usize,
    /// Peak absolute sample in dBFS.
    pub peak_db: f64,
    /// Broadband IR level in dBFS (used for the L/R level match).
    pub level_db: f64,
    /// Estimated SNR in dB.
    pub snr_db: Option<f64>,
    /// RT60 estimate in seconds.
    pub rt60_s: Option<f64>,
    /// Travel time of the direct sound in milliseconds, when a loopback
    /// reference exists.
    pub direct_delay_ms: Option<f64>,
    /// Whether the raw capture clipped.
    pub clipped: bool,
    /// Clock drift in ppm, when a loopback reference exists.
    pub drift_ppm: Option<f64>,
    /// Drift warning text, when the session produced one.
    pub drift_warning: Option<String>,
    /// 256-point 1/6-octave smoothed magnitude preview.
    pub preview: Vec<CapturePreviewPoint>,
    /// SHA-256 the phone reported for its upload. Phone recordings only, and
    /// only when the sidecar was written with it (protocol v1.2 desktops on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_sha256: Option<String>,
    /// Unix milliseconds when the recording was accepted. Older sidecars do not
    /// have it; those recordings count as the oldest when two conflict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captured_at_ms: Option<u64>,
}

/// A capture resolved for analysis or saving, including its IR.
#[derive(Clone, Debug)]
pub struct ResolvedCapture {
    /// Small summary.
    pub summary: CaptureSummary,
    /// Extracted impulse response.
    pub samples: Vec<f64>,
}

/// Structured store error, mapped to a UI `{ code, message }` contract.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum CaptureStoreError {
    /// The handle is not in the store.
    #[error("capture handle {0:?} is not in the store; capture that position again")]
    Unknown(String),
    /// The handle belongs to a different survey.
    #[error("capture {handle:?} belongs to survey {actual:?}, not {expected:?}")]
    Foreign {
        /// Handle that was requested.
        handle: String,
        /// Survey the handle belongs to.
        actual: String,
        /// Survey the caller supplied.
        expected: String,
    },
    /// The same handle was requested twice.
    #[error("capture handle {0:?} was requested more than once")]
    Duplicate(String),
    /// One impulse response is larger than the per-capture limit.
    #[error(
        "capture {0:?} has {1} samples; the per-capture limit is {2}. Reduce the sweep length or sample rate"
    )]
    TooLarge(String, usize, usize),
    /// The store is at its memory/capture limit.
    #[error(
        "the capture store is full ({captures} captures, {samples} samples; limits {max_captures} / {max_samples}); cancel the survey or reduce its point budget"
    )]
    Full {
        /// Current capture count.
        captures: usize,
        /// Current total sample count.
        samples: usize,
        /// Capture limit.
        max_captures: usize,
        /// Sample limit.
        max_samples: usize,
    },
    /// A capture was malformed.
    #[error("capture {0:?} is invalid: {1}")]
    Invalid(String, String),
    /// A required id was empty.
    #[error("{0} must not be empty")]
    EmptyId(&'static str),
}

impl CaptureStoreError {
    /// Stable error code for the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unknown(_) => "capture.unknown",
            Self::Foreign { .. } => "capture.foreign",
            Self::Duplicate(_) => "capture.duplicate",
            Self::TooLarge(_, _, _) | Self::Full { .. } => "capture.full",
            Self::Invalid(_, _) => "capture.invalid",
            Self::EmptyId(_) => "capture.invalid",
        }
    }
}
