//! In-memory capture records, the on-disk sidecar format and restore reports.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone)]
pub(super) struct StoredCapture {
    pub(super) summary: CaptureSummary,
    pub(super) samples: Vec<f64>,
}

#[derive(Default)]
pub(super) struct Inner {
    /// Per-survey captures, in insertion order. Linear scans are fine at 64
    /// captures and keep the release/retry order deterministic.
    pub(super) surveys: HashMap<String, Vec<StoredCapture>>,
    pub(super) total_samples: usize,
}

impl Inner {
    pub(super) fn total_captures(&self) -> usize {
        self.surveys.values().map(Vec::len).sum()
    }

    pub(super) fn find(&self, handle: &str) -> Option<(&StoredCapture, &String)> {
        self.surveys.iter().find_map(|(survey, captures)| {
            captures
                .iter()
                .find(|capture| capture.summary.handle == handle)
                .map(|capture| (capture, survey))
        })
    }
}

/// Thread-safe bounded store of survey impulse responses.
#[derive(Default)]
pub struct CaptureStore {
    pub(super) inner: Mutex<Inner>,
    pub(super) root: Option<PathBuf>,
}

/// Capture provenance stored alongside the recording.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureMetadata {
    /// Parameters used to generate the sweep.
    pub sweep_params: Option<serde_json::Value>,
    /// Input device identifier, when available.
    pub input_device_id: Option<String>,
    /// Output device identifier, when available.
    pub output_device_id: Option<String>,
    /// SHA-256 of the phone's upload, for phone recordings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_sha256: Option<String>,
    /// Unix milliseconds when the recording was accepted. Defaults to the time
    /// the store saved it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captured_at_ms: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sidecar {
    pub(super) sample_rate: u32,
    pub(super) metrics: CaptureSummary,
    #[serde(flatten)]
    pub(super) metadata: CaptureMetadata,
    pub(super) created_at: u64,
    pub(super) sha256: String,
}

/// A recording that could not be restored.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreFailure {
    pub position: String,
    pub channel: String,
    pub reason: String,
}

/// A legacy phone impulse response that could not be imported.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyImportFailure {
    /// Survey directory the file was found in.
    pub survey_id: String,
    /// Position the file belonged to.
    pub point_id: String,
    /// Why the file was skipped.
    pub reason: String,
}

/// Outcome of [`CaptureStore::import_legacy_phone_irs`].
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyImportReport {
    /// Handles newly stored as `survey/point/both`.
    pub imported: Vec<String>,
    /// Positions that already had a stored recording and were left alone.
    pub already_stored: usize,
    /// Files that were skipped, each with its reason.
    pub failures: Vec<LegacyImportFailure>,
}

/// Results of restoring a survey.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub restored: Vec<CaptureSummary>,
    pub failures: Vec<RestoreFailure>,
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.contains(['/', '\\', ':'])
        && !id.chars().any(char::is_control)
}

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Snapshot used by tests and diagnostics.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureStoreStats {
    /// Captures currently stored.
    pub captures: usize,
    /// Samples currently stored.
    pub samples: usize,
    /// Surveys currently stored.
    pub surveys: usize,
}
