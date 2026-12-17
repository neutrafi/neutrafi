//! In-memory store for live room-survey impulse responses.
//!
//! The measurement session extracts one IR per position and channel. Those IRs
//! are large (roughly 1 MB of JSON per position) and never need to reach the
//! UI: this store keeps them on the desktop side, keyed by
//! `survey id / position id / channel`, and hands the UI only a small handle
//! plus the metrics the wizard renders (peak, level, SNR, drift, clipping and
//! a 256-point smoothed magnitude preview).
//!
//! The store is bounded: a single IR is capped at [`MAX_CAPTURE_SAMPLES`], the
//! whole store at [`MAX_TOTAL_SAMPLES`] and [`MAX_CAPTURES`] captures. A full
//! store returns a clear `capture.full` error instead of growing without limit.
//! Re-capturing the same `survey / position / channel` replaces the old IR, so
//! retrying a channel never leaks memory. `release_survey` frees every IR for a
//! survey; the command layer calls it when a survey is cancelled or completed.
//!
//! Handles are opaque to the UI and validated on every analysis: an unknown
//! handle, a handle from another survey or the same handle twice is an error,
//! never a silent partial analysis.

use crate::survey_link;
use nf_room::{analyze, fractional_octave_smoothing};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Maximum number of stored captures across all surveys.
pub const MAX_CAPTURES: usize = 64;
/// Maximum samples in one impulse response (8 MB as `f64`).
pub const MAX_CAPTURE_SAMPLES: usize = 1_000_000;
/// Maximum samples across the whole store (64 MB as `f64`).
pub const MAX_TOTAL_SAMPLES: usize = 8_000_000;
/// Shortest IR accepted from a live capture.
pub const MIN_CAPTURE_SAMPLES: usize = 256;
/// Points in the smoothed magnitude preview sent to the UI.
pub const PREVIEW_POINTS: usize = 256;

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
    /// Magnitude in dB, normalised to 0 dB at 1 kHz.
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
    /// Direct-arrival delay in milliseconds.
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

#[derive(Clone)]
struct StoredCapture {
    summary: CaptureSummary,
    samples: Vec<f64>,
}

#[derive(Default)]
struct Inner {
    /// Per-survey captures, in insertion order. Linear scans are fine at 64
    /// captures and keep the release/retry order deterministic.
    surveys: HashMap<String, Vec<StoredCapture>>,
    total_samples: usize,
}

impl Inner {
    fn total_captures(&self) -> usize {
        self.surveys.values().map(Vec::len).sum()
    }

    fn find(&self, handle: &str) -> Option<(&StoredCapture, &String)> {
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
    inner: Mutex<Inner>,
    root: Option<PathBuf>,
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
struct Sidecar {
    sample_rate: u32,
    metrics: CaptureSummary,
    #[serde(flatten)]
    metadata: CaptureMetadata,
    created_at: u64,
    sha256: String,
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

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.contains(['/', '\\', ':'])
        && !id.chars().any(char::is_control)
}

fn digest(bytes: &[u8]) -> String {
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

impl CaptureStore {
    /// Create an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a store backed by the application's local data directory.
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            root: Some(root.into()),
        }
    }

    fn capture_dir(&self, survey_id: &str) -> Option<PathBuf> {
        self.root
            .as_ref()
            .map(|root| root.join("surveys").join(survey_id).join("captures"))
    }

    /// Validate, analyse and store one capture.
    ///
    /// Re-inserting the same `survey / position / channel` replaces the old IR.
    pub fn insert(&self, capture: NewCapture) -> Result<CaptureSummary, CaptureStoreError> {
        self.insert_with_metadata(capture, CaptureMetadata::default())
    }

    /// Store a capture with its measurement provenance.
    pub fn insert_with_metadata(
        &self,
        capture: NewCapture,
        metadata: CaptureMetadata,
    ) -> Result<CaptureSummary, CaptureStoreError> {
        let survey_id = capture.survey_id.trim();
        let point_id = capture.point_id.trim();
        if survey_id.is_empty() {
            return Err(CaptureStoreError::EmptyId("survey id"));
        }
        if point_id.is_empty() {
            return Err(CaptureStoreError::EmptyId("point id"));
        }
        if !valid_id(survey_id) || !valid_id(point_id) {
            return Err(CaptureStoreError::Invalid(
                format!("{survey_id}/{point_id}"),
                "survey and point ids must not contain '/'".to_string(),
            ));
        }
        let handle = make_handle(survey_id, point_id, capture.channel);
        if !(8_000..=384_000).contains(&capture.sample_rate) {
            return Err(CaptureStoreError::Invalid(
                handle,
                format!(
                    "sample rate {} Hz is outside 8000-384000 Hz",
                    capture.sample_rate
                ),
            ));
        }
        if capture.samples.len() < MIN_CAPTURE_SAMPLES {
            return Err(CaptureStoreError::Invalid(
                handle,
                format!(
                    "{} samples is shorter than the {MIN_CAPTURE_SAMPLES}-sample minimum",
                    capture.samples.len()
                ),
            ));
        }
        if capture.samples.len() > MAX_CAPTURE_SAMPLES {
            return Err(CaptureStoreError::TooLarge(
                handle,
                capture.samples.len(),
                MAX_CAPTURE_SAMPLES,
            ));
        }
        if capture
            .samples
            .iter()
            .any(|sample| !sample.is_finite() || !(*sample as f32).is_finite())
        {
            return Err(CaptureStoreError::Invalid(
                handle,
                "impulse response contains a non-finite sample".to_string(),
            ));
        }

        let analysis = analyze(&capture.samples, capture.sample_rate).map_err(|error| {
            CaptureStoreError::Invalid(handle.clone(), format!("analysis failed: {error}"))
        })?;
        let peak = capture
            .samples
            .iter()
            .fold(0.0_f64, |peak, sample| peak.max(sample.abs()));
        let peak_db = amplitude_db(peak);
        let rms = (capture
            .samples
            .iter()
            .map(|sample| sample * sample)
            .sum::<f64>()
            / capture.samples.len() as f64)
            .sqrt();
        let level_db = amplitude_db(rms);
        let preview = preview_curve(&analysis.magnitude)?;
        let captured_at_ms = metadata.captured_at_ms.unwrap_or_else(now_unix_ms);
        let summary = CaptureSummary {
            handle: handle.clone(),
            survey_id: survey_id.to_string(),
            point_id: point_id.to_string(),
            channel: capture.channel,
            label: capture.label,
            sample_rate: capture.sample_rate,
            samples: capture.samples.len(),
            peak_db,
            level_db,
            snr_db: analysis.snr_db,
            rt60_s: analysis.rt60.and_then(|rt60| rt60.rt60_s),
            direct_delay_ms: Some(
                analysis.direct.delay_samples / f64::from(capture.sample_rate) * 1_000.0,
            ),
            clipped: capture.clipped,
            drift_ppm: capture.drift_ppm,
            drift_warning: capture.drift_warning,
            preview,
            upload_sha256: metadata.upload_sha256.clone(),
            captured_at_ms: Some(captured_at_ms),
        };
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureStoreError::Invalid(handle.clone(), "store lock poisoned".into())
        })?;
        let existing_samples = inner
            .surveys
            .get(survey_id)
            .and_then(|captures| {
                captures
                    .iter()
                    .find(|stored| stored.summary.handle == handle)
            })
            .map(|stored| stored.samples.len())
            .unwrap_or(0);
        let captures_after = inner.total_captures() + usize::from(existing_samples == 0);
        let samples_after = inner.total_samples - existing_samples + capture.samples.len();
        if captures_after > MAX_CAPTURES || samples_after > MAX_TOTAL_SAMPLES {
            return Err(CaptureStoreError::Full {
                captures: captures_after,
                samples: samples_after,
                max_captures: MAX_CAPTURES,
                max_samples: MAX_TOTAL_SAMPLES,
            });
        }
        if let Some(dir) = self.capture_dir(survey_id) {
            persist(&dir, &summary, &capture.samples, metadata).map_err(|error| {
                CaptureStoreError::Invalid(
                    handle.clone(),
                    format!("could not save recording: {error}"),
                )
            })?;
        }
        let stored = StoredCapture {
            summary: summary.clone(),
            samples: capture.samples,
        };
        let captures = inner.surveys.entry(survey_id.to_string()).or_default();
        if let Some(index) = captures
            .iter()
            .position(|capture| capture.summary.handle == handle)
        {
            captures[index] = stored;
        } else {
            captures.push(stored);
        }
        inner.total_samples = samples_after;
        Ok(summary)
    }

    /// Reload all valid recordings, reporting damaged or incomplete files individually.
    pub fn load_survey(&self, survey_id: &str) -> Result<RestoreResult, CaptureStoreError> {
        if !valid_id(survey_id) {
            return Err(CaptureStoreError::Invalid(
                survey_id.into(),
                "invalid survey id".into(),
            ));
        }
        let mut result = RestoreResult::default();
        let Some(dir) = self.capture_dir(survey_id) else {
            return Ok(result);
        };
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(result),
            Err(error) => {
                return Err(CaptureStoreError::Invalid(
                    survey_id.into(),
                    error.to_string(),
                ))
            }
        };
        let mut names = std::collections::BTreeSet::new();
        for entry in entries {
            let entry =
                entry.map_err(|e| CaptureStoreError::Invalid(survey_id.into(), e.to_string()))?;
            let path = entry.path();
            if matches!(
                path.extension().and_then(|v| v.to_str()),
                Some("wav" | "json")
            ) {
                if let Some(stem) = path.file_stem().and_then(|v| v.to_str()) {
                    names.insert(stem.to_string());
                }
            }
        }
        for name in names {
            let (position, channel) = name.rsplit_once('-').unwrap_or((&name, ""));
            let loaded = (|| -> Result<StoredCapture, String> {
                let bytes =
                    std::fs::read(dir.join(format!("{name}.wav"))).map_err(|e| e.to_string())?;
                let sidecar: Sidecar = serde_json::from_slice(
                    &std::fs::read(dir.join(format!("{name}.json"))).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                if digest(&bytes) != sidecar.sha256 {
                    return Err("recording checksum mismatch".into());
                }
                if let Some(params) = &sidecar.metadata.sweep_params {
                    let params = params.as_object().ok_or("invalid sweep parameters")?;
                    for (key, min, max) in [
                        ("startHz", 1.0, 192_000.0),
                        ("endHz", 1.0, 192_000.0),
                        ("durationS", 0.01, 60.0),
                    ] {
                        if let Some(value) = params.get(key).filter(|v| !v.is_null()) {
                            if !value.as_f64().is_some_and(|value| {
                                value.is_finite() && (min..=max).contains(&value)
                            }) {
                                return Err(format!("invalid sweep parameter {key}"));
                            }
                        }
                    }
                    if let (Some(start), Some(end)) = (
                        params.get("startHz").and_then(|v| v.as_f64()),
                        params.get("endHz").and_then(|v| v.as_f64()),
                    ) {
                        if start >= end {
                            return Err("invalid sweep frequency range".into());
                        }
                    }
                    for key in ["sampleRate", "sampleRateHz"] {
                        if let Some(rate) = params.get(key).filter(|v| !v.is_null()) {
                            if rate.as_u64() != Some(u64::from(sidecar.sample_rate)) {
                                return Err("sweep sample rate mismatch".into());
                            }
                        }
                    }
                }
                let mut summary = sidecar.metrics;
                if summary.upload_sha256.is_none() {
                    summary.upload_sha256 = sidecar.metadata.upload_sha256.clone();
                }
                if summary.captured_at_ms.is_none() {
                    summary.captured_at_ms = sidecar.metadata.captured_at_ms;
                }
                if !valid_id(position)
                    || CaptureChannel::parse(channel) != Some(summary.channel)
                    || summary.point_id != position
                    || summary.survey_id != survey_id
                    || summary.handle != make_handle(survey_id, position, summary.channel)
                    || sidecar.sample_rate != summary.sample_rate
                    || !(8_000..=384_000).contains(&summary.sample_rate)
                {
                    return Err("recording parameters do not match".into());
                }
                let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes))
                    .map_err(|e| e.to_string())?;
                let spec = reader.spec();
                if spec.channels != 1
                    || spec.sample_rate != summary.sample_rate
                    || spec.bits_per_sample != 32
                    || spec.sample_format != hound::SampleFormat::Float
                {
                    return Err("invalid WAV parameters".into());
                }
                if !(MIN_CAPTURE_SAMPLES..=MAX_CAPTURE_SAMPLES)
                    .contains(&(reader.duration() as usize))
                {
                    return Err("invalid recording length".into());
                }
                let samples: Vec<f64> = reader
                    .samples::<f32>()
                    .map(|s| s.map(f64::from))
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())?;
                if samples.len() != summary.samples || samples.iter().any(|s| !s.is_finite()) {
                    return Err("invalid recording samples".into());
                }
                Ok(StoredCapture { summary, samples })
            })();
            match loaded {
                Ok(stored) => {
                    let mut inner = self.inner.lock().map_err(|_| {
                        CaptureStoreError::Invalid(survey_id.into(), "store lock poisoned".into())
                    })?;
                    let old = inner
                        .surveys
                        .get(survey_id)
                        .and_then(|items| {
                            items
                                .iter()
                                .find(|v| v.summary.handle == stored.summary.handle)
                        })
                        .map_or(0, |v| v.samples.len());
                    let total = inner.total_samples - old + stored.samples.len();
                    if total > MAX_TOTAL_SAMPLES
                        || (old == 0 && inner.total_captures() >= MAX_CAPTURES)
                    {
                        result.failures.push(RestoreFailure {
                            position: position.into(),
                            channel: channel.into(),
                            reason: "capture store is full".into(),
                        });
                        continue;
                    }
                    result.restored.push(stored.summary.clone());
                    let items = inner.surveys.entry(survey_id.into()).or_default();
                    if let Some(index) = items
                        .iter()
                        .position(|v| v.summary.handle == stored.summary.handle)
                    {
                        items[index] = stored;
                    } else {
                        items.push(stored);
                    }
                    inner.total_samples = total;
                }
                Err(reason) => result.failures.push(RestoreFailure {
                    position: position.into(),
                    channel: channel.into(),
                    reason,
                }),
            }
        }
        Ok(result)
    }

    /// Restore a wizard draft's recordings, including the phone recordings of
    /// the survey linked to it.
    ///
    /// Desktop recordings are stored under the draft id. The phone survey saved
    /// for the same draft keeps its recordings under its own `srv_` id; each one
    /// is copied under the draft as `draft/p<n>/both` (see
    /// [`survey_link::draft_point_id`]), so analysis resolves it with the draft's
    /// handles and it is never counted twice.
    ///
    /// Where a position has both a phone recording and desktop channel
    /// recordings, the newest wins: the phone recording when it was accepted
    /// after the newest desktop recording of that position, otherwise the
    /// desktop channels. A recording without a time counts as the oldest and
    /// ties keep the desktop recording. The losing recordings are left out of
    /// the result and dropped from memory; they stay on disk.
    pub fn restore_draft(&self, draft_id: &str) -> Result<RestoreResult, CaptureStoreError> {
        let linked = self
            .root
            .as_deref()
            .and_then(|root| survey_link::find_for_draft(root, draft_id))
            .map(|link| link.survey_id)
            .filter(|id| id != draft_id);
        if self.root.is_some() {
            // Reload from disk so a repeated restore cannot leave stale copies behind.
            self.release_survey(draft_id);
        }
        let mut result = self.load_survey(draft_id)?;
        let Some(phone_id) = linked else {
            return Ok(result);
        };
        let phone = self.load_survey(&phone_id)?;
        result.failures.extend(phone.failures);
        for phone_summary in phone.restored {
            let Some(point_id) = survey_link::draft_point_id(&phone_summary.point_id) else {
                continue;
            };
            let desktop_newest = result
                .restored
                .iter()
                .filter(|summary| summary.point_id == point_id)
                .map(|summary| summary.captured_at_ms.unwrap_or(0))
                .max();
            let phone_time = phone_summary.captured_at_ms.unwrap_or(0);
            let phone_wins = desktop_newest.is_none_or(|newest| phone_time > newest);
            if !phone_wins {
                continue;
            }
            let handle = make_handle(draft_id, &point_id, CaptureChannel::Both);
            let samples = match self.resolve(&phone_id, std::slice::from_ref(&phone_summary.handle))
            {
                Ok(mut resolved) => resolved.remove(0).samples,
                Err(error) => {
                    result.failures.push(RestoreFailure {
                        position: point_id,
                        channel: CaptureChannel::Both.as_str().into(),
                        reason: error.to_string(),
                    });
                    continue;
                }
            };
            let adopted = CaptureSummary {
                handle: handle.clone(),
                survey_id: draft_id.to_string(),
                point_id: point_id.clone(),
                channel: CaptureChannel::Both,
                ..phone_summary
            };
            if let Err(error) = self.adopt(draft_id, adopted.clone(), samples) {
                result.failures.push(RestoreFailure {
                    position: point_id,
                    channel: CaptureChannel::Both.as_str().into(),
                    reason: error.to_string(),
                });
                continue;
            }
            // The phone recording replaces the position's desktop channels. A
            // desktop "both" recording shares this handle and was just replaced.
            let superseded: Vec<String> = result
                .restored
                .iter()
                .filter(|summary| summary.point_id == point_id && summary.handle != handle)
                .map(|summary| summary.handle.clone())
                .collect();
            result
                .restored
                .retain(|summary| summary.point_id != point_id || summary.handle == handle);
            for superseded in &superseded {
                self.forget(draft_id, superseded);
            }
            result.restored.retain(|summary| summary.handle != handle);
            result.restored.push(adopted);
        }
        Ok(result)
    }

    /// Store a recording under `survey_id` in memory only, replacing any
    /// recording with the same handle.
    fn adopt(
        &self,
        survey_id: &str,
        summary: CaptureSummary,
        samples: Vec<f64>,
    ) -> Result<(), CaptureStoreError> {
        let mut inner = self.inner.lock().map_err(|_| {
            CaptureStoreError::Invalid(summary.handle.clone(), "store lock poisoned".into())
        })?;
        let existing = inner
            .surveys
            .get(survey_id)
            .and_then(|captures| {
                captures
                    .iter()
                    .find(|stored| stored.summary.handle == summary.handle)
            })
            .map_or(0, |stored| stored.samples.len());
        let captures_after = inner.total_captures() + usize::from(existing == 0);
        let samples_after = inner.total_samples - existing + samples.len();
        if captures_after > MAX_CAPTURES || samples_after > MAX_TOTAL_SAMPLES {
            return Err(CaptureStoreError::Full {
                captures: captures_after,
                samples: samples_after,
                max_captures: MAX_CAPTURES,
                max_samples: MAX_TOTAL_SAMPLES,
            });
        }
        let stored = StoredCapture { summary, samples };
        let captures = inner.surveys.entry(survey_id.to_string()).or_default();
        if let Some(index) = captures
            .iter()
            .position(|capture| capture.summary.handle == stored.summary.handle)
        {
            captures[index] = stored;
        } else {
            captures.push(stored);
        }
        inner.total_samples = samples_after;
        Ok(())
    }

    /// Drop one in-memory recording. The file on disk is kept.
    fn forget(&self, survey_id: &str, handle: &str) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let mut freed = 0;
        if let Some(captures) = inner.surveys.get_mut(survey_id) {
            captures.retain(|capture| {
                if capture.summary.handle == handle {
                    freed += capture.samples.len();
                    false
                } else {
                    true
                }
            });
        }
        inner.total_samples = inner.total_samples.saturating_sub(freed);
    }

    /// Resolve handles for one survey, preserving the caller's order.
    ///
    /// Every handle must exist and belong to `survey_id`; duplicates and
    /// foreign handles are rejected before any analysis work happens.
    pub fn resolve(
        &self,
        survey_id: &str,
        handles: &[String],
    ) -> Result<Vec<ResolvedCapture>, CaptureStoreError> {
        if survey_id.trim().is_empty() {
            return Err(CaptureStoreError::EmptyId("survey id"));
        }
        if handles.is_empty() {
            return Err(CaptureStoreError::Invalid(
                survey_id.to_string(),
                "no capture handles were provided".to_string(),
            ));
        }
        let inner = self.inner.lock().map_err(|_| {
            CaptureStoreError::Invalid(survey_id.to_string(), "store lock poisoned".into())
        })?;
        let mut seen = std::collections::HashSet::new();
        let mut resolved = Vec::with_capacity(handles.len());
        for handle in handles {
            if !seen.insert(handle.clone()) {
                return Err(CaptureStoreError::Duplicate(handle.clone()));
            }
            let Some((stored, actual)) = inner.find(handle) else {
                return Err(CaptureStoreError::Unknown(handle.clone()));
            };
            if actual != survey_id {
                return Err(CaptureStoreError::Foreign {
                    handle: handle.clone(),
                    actual: actual.clone(),
                    expected: survey_id.to_string(),
                });
            }
            resolved.push(ResolvedCapture {
                summary: stored.summary.clone(),
                samples: stored.samples.clone(),
            });
        }
        Ok(resolved)
    }

    /// Import phone impulse responses written before recordings were persisted.
    ///
    /// Earlier builds wrote each phone position to
    /// `room/<survey>/ir/<point>.wav` as a mono 32-bit float WAV, with no JSON
    /// sidecar and no checksum. Each such file is analysed and stored the way a
    /// live capture is, so it reloads through [`Self::load_survey`]. A position
    /// that already has a stored recording is skipped, so repeated runs import
    /// nothing new. Damaged or unsupported files are skipped and reported.
    pub fn import_legacy_phone_irs(&self) -> Result<LegacyImportReport, std::io::Error> {
        let mut report = LegacyImportReport::default();
        let Some(root) = &self.root else {
            return Ok(report);
        };
        let entries = match std::fs::read_dir(root.join("room")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
            Err(error) => return Err(error),
        };
        let mut surveys = std::collections::BTreeSet::new();
        for entry in entries {
            let entry = entry?;
            let Some(id) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if id.starts_with("srv_") && valid_id(&id) && entry.file_type()?.is_dir() {
                surveys.insert(id);
            }
        }
        for survey_id in surveys {
            let ir_dir = root.join("room").join(&survey_id).join("ir");
            let files = match std::fs::read_dir(&ir_dir) {
                Ok(files) => files,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let mut points = std::collections::BTreeSet::new();
            for file in files {
                let path = file?.path();
                if path.extension().and_then(|v| v.to_str()) != Some("wav") {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|v| v.to_str()) {
                    points.insert(stem.to_string());
                }
            }
            for point_id in points {
                let sidecar = root
                    .join("surveys")
                    .join(&survey_id)
                    .join("captures")
                    .join(format!("{point_id}-both.json"));
                if sidecar.exists() {
                    report.already_stored += 1;
                    continue;
                }
                let path = ir_dir.join(format!("{point_id}.wav"));
                let outcome = read_legacy_ir(&path).and_then(|(samples, sample_rate)| {
                    self.insert_with_metadata(
                        NewCapture {
                            survey_id: survey_id.clone(),
                            point_id: point_id.clone(),
                            label: point_id.clone(),
                            channel: CaptureChannel::Both,
                            sample_rate,
                            samples,
                            clipped: false,
                            drift_ppm: None,
                            drift_warning: None,
                        },
                        CaptureMetadata {
                            sweep_params: None,
                            input_device_id: Some("phone".into()),
                            output_device_id: None,
                            ..Default::default()
                        },
                    )
                    .map(|summary| summary.handle)
                    .map_err(|error| error.to_string())
                });
                match outcome {
                    Ok(handle) => report.imported.push(handle),
                    Err(reason) => report.failures.push(LegacyImportFailure {
                        survey_id: survey_id.clone(),
                        point_id,
                        reason,
                    }),
                }
            }
        }
        Ok(report)
    }

    /// Free every capture for a survey. Returns the number of released captures.
    pub fn release_survey(&self, survey_id: &str) -> usize {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        let Some(captures) = inner.surveys.remove(survey_id) else {
            return 0;
        };
        let released = captures.len();
        inner.total_samples = inner
            .total_samples
            .saturating_sub(captures.iter().map(|capture| capture.samples.len()).sum());
        released
    }

    /// Delete a survey's persisted files and release its in-memory recordings.
    pub fn delete_survey(&self, survey_id: &str) -> Result<usize, std::io::Error> {
        if !valid_id(survey_id) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid survey id",
            ));
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| std::io::Error::other("store lock poisoned"))?;
        if let Some(root) = &self.root {
            if survey_id.starts_with("srv_") {
                remove_directory(&root.join("room").join(survey_id).join("ir"))?;
            }
            remove_directory(&root.join("surveys").join(survey_id))?;
        }
        let captures = inner.surveys.remove(survey_id).unwrap_or_default();
        inner.total_samples = inner
            .total_samples
            .saturating_sub(captures.iter().map(|capture| capture.samples.len()).sum());
        Ok(captures.len())
    }

    /// Remove saved surveys untouched for thirty days, using the supplied clock.
    pub fn retain_recent(&self, now: std::time::SystemTime) -> Result<(), std::io::Error> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        let entries = match std::fs::read_dir(root.join("surveys")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let captures = entry.path().join("captures");
            let modified = match std::fs::metadata(&captures) {
                Ok(meta) => meta.modified()?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if now
                .duration_since(modified)
                .is_ok_and(|age| age > std::time::Duration::from_secs(30 * 24 * 60 * 60))
            {
                if let Some(id) = entry.file_name().to_str().filter(|id| valid_id(id)) {
                    self.delete_survey(id)?;
                }
            }
        }
        Ok(())
    }

    /// Total bytes used by saved survey recordings.
    pub fn storage_usage(&self) -> Result<u64, std::io::Error> {
        fn size(path: &Path) -> Result<u64, std::io::Error> {
            let entries = match std::fs::read_dir(path) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
                Err(e) => return Err(e),
            };
            let mut total = 0;
            for entry in entries {
                let entry = entry?;
                let ty = entry.file_type()?;
                if ty.is_dir() {
                    total += size(&entry.path())?;
                } else if ty.is_file() {
                    total += entry.metadata()?.len();
                }
            }
            Ok(total)
        }
        match &self.root {
            Some(root) => {
                let surveys = root.join("surveys");
                let mut total = size(&surveys)?;
                match std::fs::read_dir(&surveys) {
                    Ok(entries) => {
                        for entry in entries {
                            let entry = entry?;
                            if entry.file_type()?.is_dir() {
                                let id = entry.file_name();
                                if id
                                    .to_str()
                                    .is_some_and(|id| id.starts_with("srv_") && valid_id(id))
                                {
                                    total += size(&root.join("room").join(id).join("ir"))?;
                                }
                            }
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                Ok(total)
            }
            None => Ok(0),
        }
    }

    /// Delete all saved survey recordings and clear their in-memory copies.
    pub fn clear_all(&self) -> Result<(), std::io::Error> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| std::io::Error::other("store lock poisoned"))?;
        if let Some(root) = &self.root {
            let surveys = root.join("surveys");
            match std::fs::read_dir(&surveys) {
                Ok(entries) => {
                    for entry in entries {
                        let entry = entry?;
                        let id = entry.file_name();
                        if entry.file_type()?.is_dir()
                            && id
                                .to_str()
                                .is_some_and(|id| id.starts_with("srv_") && valid_id(id))
                        {
                            remove_directory(&root.join("room").join(id).join("ir"))?;
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            remove_directory(&surveys)?;
        }
        *inner = Inner::default();
        Ok(())
    }

    /// Current capture/sample/survey counts.
    #[allow(dead_code)]
    pub fn stats(&self) -> CaptureStoreStats {
        let Ok(inner) = self.inner.lock() else {
            return CaptureStoreStats::default();
        };
        CaptureStoreStats {
            captures: inner.total_captures(),
            samples: inner.total_samples,
            surveys: inner.surveys.len(),
        }
    }

    /// Number of captures stored for one survey.
    #[allow(dead_code)]
    pub fn survey_len(&self, survey_id: &str) -> usize {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.surveys.get(survey_id).map(Vec::len))
            .unwrap_or(0)
    }
}

/// Read one legacy mono float WAV: its samples and sample rate.
fn read_legacy_ir(path: &Path) -> Result<(Vec<f64>, u32), String> {
    let mut reader = hound::WavReader::open(path)
        .map_err(|error| format!("not a readable WAV file ({error})"))?;
    let spec = reader.spec();
    if spec.channels != 1
        || spec.sample_format != hound::SampleFormat::Float
        || spec.bits_per_sample != 32
    {
        return Err("unsupported WAV format; expected mono 32-bit float".to_string());
    }
    let samples = reader
        .samples::<f32>()
        .map(|sample| sample.map(f64::from))
        .collect::<Result<Vec<f64>, _>>()
        .map_err(|error| format!("damaged WAV data ({error})"))?;
    Ok((samples, spec.sample_rate))
}

fn remove_directory(path: &Path) -> Result<(), std::io::Error> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn persist(
    dir: &Path,
    summary: &CaptureSummary,
    samples: &[f64],
    metadata: CaptureMetadata,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let name = format!("{}-{}", summary.point_id, summary.channel.as_str());
    let wav_tmp = dir.join(format!("{name}.wav.tmp"));
    let json_tmp = dir.join(format!("{name}.json.tmp"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: summary.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&wav_tmp, spec)?;
    for &sample in samples {
        writer.write_sample(sample as f32)?;
    }
    writer.finalize()?;
    let sidecar = Sidecar {
        sample_rate: summary.sample_rate,
        metrics: summary.clone(),
        metadata,
        created_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
        sha256: digest(&std::fs::read(&wav_tmp)?),
    };
    std::fs::write(&json_tmp, serde_json::to_vec(&sidecar)?)?;
    std::fs::rename(wav_tmp, dir.join(format!("{name}.wav")))?;
    std::fs::rename(json_tmp, dir.join(format!("{name}.json")))?;
    Ok(())
}

/// Persist a deconvolved phone recording using the same store as desktop
/// captures, under the draft, spot and channel it was measured for.
pub fn store_phone_capture(
    store: &CaptureStore,
    capture: crate::survey_session::PhoneCapture<'_>,
) -> Result<CaptureSummary, String> {
    let metadata = CaptureMetadata {
        sweep_params: serde_json::to_value(capture.sweep).ok(),
        input_device_id: Some("phone".into()),
        output_device_id: None,
        upload_sha256: Some(capture.upload_sha256.into()),
        captured_at_ms: Some(capture.captured_at_ms),
    };
    store
        .insert_with_metadata(
            NewCapture {
                survey_id: capture.survey_id.into(),
                point_id: capture.point_id.into(),
                label: capture.label.into(),
                channel: capture.channel,
                sample_rate: capture.sweep.sample_rate_hz,
                samples: capture.samples.to_vec(),
                clipped: capture.clipped,
                drift_ppm: capture.drift_ppm,
                drift_warning: capture.warning,
            },
            metadata,
        )
        .map_err(|error| error.to_string())
}

/// Build the opaque handle for a capture.
pub fn make_handle(survey_id: &str, point_id: &str, channel: CaptureChannel) -> String {
    format!("{survey_id}/{point_id}/{}", channel.as_str())
}

/// Current Unix time in milliseconds.
fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

fn amplitude_db(amplitude: f64) -> f64 {
    20.0 * amplitude.max(1e-12).log10()
}

fn preview_curve(
    spectrum: &nf_room::MagnitudeSpectrum,
) -> Result<Vec<CapturePreviewPoint>, CaptureStoreError> {
    let curve = spectrum
        .normalized_log_curve(20.0, 20_000.0, PREVIEW_POINTS, 1_000.0)
        .ok_or_else(|| {
            CaptureStoreError::Invalid(
                "preview".to_string(),
                "magnitude preview unavailable".to_string(),
            )
        })?;
    let frequencies: Vec<f64> = curve.iter().map(|(hz, _)| *hz).collect();
    let raw: Vec<f64> = curve.iter().map(|(_, db)| *db).collect();
    let smoothed = fractional_octave_smoothing(&frequencies, &raw, 6.0).map_err(|error| {
        CaptureStoreError::Invalid("preview".to_string(), format!("smoothing failed: {error}"))
    })?;
    Ok(frequencies
        .into_iter()
        .zip(smoothed)
        .map(|(hz, db)| CapturePreviewPoint { hz, db })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survey_link::{self, SurveyLink};
    use crate::survey_session::SweepSettings;
    use nf_room::{ShoeboxDimensions, ShoeboxRoom, Vec3};

    const SAMPLE_RATE: u32 = 48_000;

    fn impulse(offset: f64, length: usize) -> Vec<f64> {
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(5.0, 4.0, 3.0),
            0.3,
            Vec3::new(1.4, 1.2, 1.1),
            Vec3::new(3.0 + offset, 2.2, 1.3),
            SAMPLE_RATE,
        )
        .expect("room");
        let mut samples = room.simulate().expect("impulse");
        samples.resize(length.max(samples.len()), 0.0);
        samples
    }

    fn capture(survey: &str, point: &str, channel: CaptureChannel) -> NewCapture {
        NewCapture {
            survey_id: survey.to_string(),
            point_id: point.to_string(),
            label: format!("Point {point}"),
            channel,
            sample_rate: SAMPLE_RATE,
            samples: impulse(0.0, 2_048),
            clipped: false,
            drift_ppm: Some(1.5),
            drift_warning: None,
        }
    }

    #[test]
    fn disk_round_trip_and_corruption() {
        let root = std::env::temp_dir().join(format!(
            "nf-capture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let source = capture("survey-a", "p0", CaptureChannel::Left);
        let expected: Vec<f64> = source
            .samples
            .iter()
            .map(|&s| f64::from(s as f32))
            .collect();
        CaptureStore::with_root(&root).insert(source).unwrap();
        let store = CaptureStore::with_root(&root);
        let result = store.load_survey("survey-a").unwrap();
        assert_eq!(result.restored.len(), 1);
        assert!(result.failures.is_empty());
        assert_eq!(
            store
                .resolve("survey-a", &["survey-a/p0/left".into()])
                .unwrap()[0]
                .samples,
            expected
        );
        std::fs::write(
            root.join("surveys/survey-a/captures/p0-left.wav"),
            b"broken",
        )
        .unwrap();
        let result = CaptureStore::with_root(&root)
            .load_survey("survey-a")
            .unwrap();
        assert!(result.restored.is_empty());
        assert_eq!(result.failures[0].position, "p0");
        assert!(result.failures[0].reason.contains("checksum"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retention_uses_injected_clock() {
        let root = std::env::temp_dir().join(format!(
            "nf-retention-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = CaptureStore::with_root(&root);
        store
            .insert(capture("recent", "p0", CaptureChannel::Left))
            .unwrap();
        let now = std::time::SystemTime::now();
        store
            .retain_recent(now + std::time::Duration::from_secs(29 * 86400))
            .unwrap();
        assert!(store.storage_usage().unwrap() > 0);
        store
            .retain_recent(now + std::time::Duration::from_secs(31 * 86400))
            .unwrap();
        assert_eq!(store.storage_usage().unwrap(), 0);
        assert_eq!(store.stats().captures, 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn inserts_summarises_and_carries_a_small_preview() {
        let store = CaptureStore::new();
        let source = capture("survey-a", "p0", CaptureChannel::Left);
        let expected_samples = source.samples.len();
        let summary = store.insert(source).expect("insert");
        assert_eq!(summary.handle, "survey-a/p0/left");
        assert_eq!(summary.survey_id, "survey-a");
        assert_eq!(summary.point_id, "p0");
        assert_eq!(summary.channel, CaptureChannel::Left);
        assert_eq!(summary.samples, expected_samples);
        assert_eq!(summary.preview.len(), PREVIEW_POINTS);
        assert!(summary.points_free());
        assert!(summary.peak_db.is_finite() && summary.peak_db < 0.0);
        assert!(summary.level_db.is_finite() && summary.level_db <= summary.peak_db);
        assert!(summary.snr_db.is_none_or(f64::is_finite));
        assert!(summary.rt60_s.is_some());
        assert!(summary.direct_delay_ms.unwrap() > 0.0);
        assert!(summary.drift_warning.is_none());
        assert!((summary.preview.first().unwrap().hz - 20.0).abs() < 1e-9);
        assert!(summary.preview.last().unwrap().hz >= 19_000.0);
        // The preview is normalised to 0 dB at 1 kHz.
        let reference = summary
            .preview
            .iter()
            .min_by(|left, right| {
                (left.hz - 1_000.0)
                    .abs()
                    .partial_cmp(&(right.hz - 1_000.0).abs())
                    .unwrap()
            })
            .unwrap();
        assert!(reference.db.abs() < 8.0);
        assert_eq!(store.survey_len("survey-a"), 1);
        assert_eq!(store.stats().captures, 1);
    }

    #[test]
    fn retrying_a_channel_replaces_instead_of_duplicating() {
        let store = CaptureStore::new();
        let first = store
            .insert(capture("survey-a", "p0", CaptureChannel::Right))
            .expect("first");
        let mut retry = capture("survey-a", "p0", CaptureChannel::Right);
        retry.samples = impulse(0.2, 2_048);
        let second = store.insert(retry).expect("retry");
        assert_eq!(first.handle, second.handle);
        assert_eq!(store.survey_len("survey-a"), 1);
        assert_eq!(store.stats().captures, 1);
        assert!(second.level_db.is_finite());
    }

    #[test]
    fn resolves_handles_and_rejects_misuse() {
        let store = CaptureStore::new();
        store
            .insert(capture("survey-a", "p0", CaptureChannel::Left))
            .expect("left");
        store
            .insert(capture("survey-a", "p0", CaptureChannel::Right))
            .expect("right");
        store
            .insert(capture("survey-b", "p0", CaptureChannel::Left))
            .expect("other survey");

        let handles = vec![
            "survey-a/p0/left".to_string(),
            "survey-a/p0/right".to_string(),
        ];
        let resolved = store.resolve("survey-a", &handles).expect("resolve");
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].summary.channel, CaptureChannel::Left);
        assert_eq!(resolved[1].summary.channel, CaptureChannel::Right);
        assert!(!resolved[0].samples.is_empty());

        let unknown = vec!["survey-a/p9/left".to_string()];
        assert_eq!(
            store.resolve("survey-a", &unknown).unwrap_err().code(),
            "capture.unknown"
        );

        let foreign = vec!["survey-b/p0/left".to_string()];
        let error = store.resolve("survey-a", &foreign).unwrap_err();
        assert_eq!(error.code(), "capture.foreign");
        match error {
            CaptureStoreError::Foreign {
                actual, expected, ..
            } => {
                assert_eq!(actual, "survey-b");
                assert_eq!(expected, "survey-a");
            }
            other => panic!("expected foreign error, got {other:?}"),
        }

        let duplicate = vec![
            "survey-a/p0/left".to_string(),
            "survey-a/p0/left".to_string(),
        ];
        assert_eq!(
            store.resolve("survey-a", &duplicate).unwrap_err().code(),
            "capture.duplicate"
        );

        assert_eq!(
            store.resolve("", &handles).unwrap_err().code(),
            "capture.invalid"
        );
        assert_eq!(
            store.resolve("survey-a", &[]).unwrap_err().code(),
            "capture.invalid"
        );
    }

    #[test]
    fn rejects_invalid_captures_with_clear_codes() {
        let store = CaptureStore::new();
        let mut short = capture("survey-a", "p0", CaptureChannel::Left);
        short.samples.truncate(8);
        assert_eq!(store.insert(short).unwrap_err().code(), "capture.invalid");

        let mut bad_rate = capture("survey-a", "p0", CaptureChannel::Left);
        bad_rate.sample_rate = 0;
        assert_eq!(
            store.insert(bad_rate).unwrap_err().code(),
            "capture.invalid"
        );

        let mut non_finite = capture("survey-a", "p0", CaptureChannel::Left);
        non_finite.samples[10] = f64::NAN;
        assert_eq!(
            store.insert(non_finite).unwrap_err().code(),
            "capture.invalid"
        );

        let mut empty_survey = capture("   ", "p0", CaptureChannel::Left);
        assert_eq!(
            store.insert(empty_survey.clone()).unwrap_err().code(),
            "capture.invalid"
        );
        empty_survey.survey_id = "survey-a".to_string();
        empty_survey.point_id = String::new();
        assert_eq!(
            store.insert(empty_survey).unwrap_err().code(),
            "capture.invalid"
        );

        for bad in ["..", "C:outside", "bad\\name", "bad\nname"] {
            let bad_capture = capture(bad, "p0", CaptureChannel::Left);
            assert_eq!(
                store.insert(bad_capture).unwrap_err().code(),
                "capture.invalid"
            );
        }

        let mut too_long = capture("survey-a", "p0", CaptureChannel::Left);
        too_long.samples = vec![0.0; MAX_CAPTURE_SAMPLES + 1];
        assert_eq!(store.insert(too_long).unwrap_err().code(), "capture.full");
    }

    #[test]
    fn enforces_the_total_memory_bound_with_a_clear_error() {
        let store = CaptureStore::new();
        // Each capture is 400k samples; the global bound is 8M, so the 21st
        // capture would cross it.
        let per_capture = 400_000;
        for point in 0..MAX_TOTAL_SAMPLES / per_capture {
            let mut next = capture("survey-a", &format!("p{point}"), CaptureChannel::Left);
            next.samples = vec![0.0; per_capture];
            next.samples[0] = 1.0;
            store.insert(next).expect("within the bound");
        }
        let mut overflow = capture("survey-a", "too-many", CaptureChannel::Left);
        overflow.samples = vec![0.0; per_capture];
        overflow.samples[0] = 1.0;
        let error = store.insert(overflow).unwrap_err();
        assert_eq!(error.code(), "capture.full");
        match error {
            CaptureStoreError::Full {
                max_samples,
                samples,
                ..
            } => {
                assert_eq!(max_samples, MAX_TOTAL_SAMPLES);
                assert!(samples > MAX_TOTAL_SAMPLES);
            }
            other => panic!("expected full error, got {other:?}"),
        }
        // Replacing an existing capture is still possible at the bound.
        let mut retry = capture("survey-a", "p0", CaptureChannel::Left);
        retry.samples = vec![0.0; per_capture];
        retry.samples[0] = 1.0;
        store.insert(retry).expect("replace at the bound");
    }

    #[test]
    fn releases_surveys_on_cancel_or_complete() {
        let store = CaptureStore::new();
        store
            .insert(capture("survey-a", "p0", CaptureChannel::Left))
            .expect("a left");
        store
            .insert(capture("survey-a", "p0", CaptureChannel::Right))
            .expect("a right");
        store
            .insert(capture("survey-b", "p0", CaptureChannel::Both))
            .expect("b both");
        assert_eq!(store.stats().captures, 3);
        assert_eq!(store.release_survey("survey-a"), 2);
        assert_eq!(store.survey_len("survey-a"), 0);
        assert_eq!(store.stats().captures, 1);
        assert_eq!(store.release_survey("survey-a"), 0);
        assert_eq!(
            store
                .resolve("survey-a", &["survey-a/p0/left".to_string()])
                .unwrap_err()
                .code(),
            "capture.unknown"
        );
        assert_eq!(store.release_survey("survey-b"), 1);
        assert_eq!(store.stats(), CaptureStoreStats::default());
    }

    fn write_float_ir(path: &Path, samples: &[f64]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for &sample in samples {
            writer.write_sample(sample as f32).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn imports_legacy_phone_irs_once_and_reports_damage() {
        let root = std::env::temp_dir().join(format!(
            "nf-legacy-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let legacy = root.join("room/srv_legacy_1/ir");
        write_float_ir(&legacy.join("pt_001.wav"), &impulse(0.0, 2_048));
        std::fs::write(legacy.join("pt_002.wav"), b"RIFF but not really a wav").unwrap();
        let int_path = legacy.join("pt_003.wav");
        let int_spec = hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut int_writer = hound::WavWriter::create(&int_path, int_spec).unwrap();
        for _ in 0..2_048 {
            int_writer.write_sample(0_i16).unwrap();
        }
        int_writer.finalize().unwrap();
        // Room profiles keep their own IRs and must never be imported as phone captures.
        write_float_ir(
            &root.join("room/room_profile/ir/pt_009.wav"),
            &impulse(0.0, 2_048),
        );

        let store = CaptureStore::with_root(&root);
        let first = store.import_legacy_phone_irs().unwrap();
        assert_eq!(first.imported, vec!["srv_legacy_1/pt_001/both".to_string()]);
        assert_eq!(first.already_stored, 0);
        assert_eq!(first.failures.len(), 2, "{:?}", first.failures);
        assert!(first
            .failures
            .iter()
            .any(|failure| failure.point_id == "pt_002"));
        assert!(first
            .failures
            .iter()
            .any(|failure| failure.point_id == "pt_003" && failure.reason.contains("unsupported")));
        assert!(!root.join("surveys/room_profile").exists());

        // A second run imports nothing new; damaged files are still reported.
        let second = store.import_legacy_phone_irs().unwrap();
        assert!(second.imported.is_empty());
        assert_eq!(second.already_stored, 1);
        assert_eq!(second.failures.len(), 2);

        // The imported position reloads through the normal sidecar path.
        let restored = CaptureStore::with_root(&root)
            .load_survey("srv_legacy_1")
            .unwrap();
        assert_eq!(restored.restored.len(), 1);
        assert_eq!(restored.restored[0].handle, "srv_legacy_1/pt_001/both");
        assert!(restored.failures.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nf-restore-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    /// Store one recording with an explicit acceptance time.
    fn store_at(
        store: &CaptureStore,
        survey_id: &str,
        point_id: &str,
        channel: CaptureChannel,
        samples: Vec<f64>,
        captured_at_ms: u64,
        upload_sha256: Option<&str>,
    ) -> CaptureSummary {
        store
            .insert_with_metadata(
                NewCapture {
                    survey_id: survey_id.into(),
                    point_id: point_id.into(),
                    label: point_id.into(),
                    channel,
                    sample_rate: SAMPLE_RATE,
                    samples,
                    clipped: false,
                    drift_ppm: None,
                    drift_warning: None,
                },
                CaptureMetadata {
                    captured_at_ms: Some(captured_at_ms),
                    upload_sha256: upload_sha256.map(str::to_string),
                    ..Default::default()
                },
            )
            .unwrap()
    }

    /// A saved phone link for `draft` whose phone recordings live under `srv`.
    fn link_draft(root: &Path, srv: &str, draft: &str) {
        let mut link = SurveyLink::new(srv, "Room", 3, SweepSettings::default(), 1_000);
        link.draft_id = Some(draft.to_string());
        survey_link::save(root, &link).unwrap();
    }

    fn handles_of(result: &RestoreResult) -> Vec<String> {
        let mut handles: Vec<String> = result.restored.iter().map(|s| s.handle.clone()).collect();
        handles.sort();
        handles
    }

    #[test]
    fn restore_draft_adds_phone_recordings_and_keeps_the_newest_per_position() {
        let root = temp_root("merge");
        link_draft(&root, "srv_phone_1", "draft-1");
        let store = CaptureStore::with_root(&root);
        // Position 1: desktop L/R (t=1000) against a phone recording (t=2000). Phone is newer.
        store_at(
            &store,
            "draft-1",
            "p0",
            CaptureChannel::Left,
            impulse(0.0, 2_048),
            1_000,
            None,
        );
        store_at(
            &store,
            "draft-1",
            "p0",
            CaptureChannel::Right,
            impulse(0.0, 2_048),
            1_000,
            None,
        );
        store_at(
            &store,
            "srv_phone_1",
            "pt_001",
            CaptureChannel::Both,
            impulse(0.5, 2_048),
            2_000,
            Some("sha-first"),
        );
        // Position 2: desktop L/R (t=5000) against a phone recording (t=3000). Desktop is newer.
        store_at(
            &store,
            "draft-1",
            "p1",
            CaptureChannel::Left,
            impulse(0.0, 2_048),
            5_000,
            None,
        );
        store_at(
            &store,
            "draft-1",
            "p1",
            CaptureChannel::Right,
            impulse(0.0, 2_048),
            5_000,
            None,
        );
        store_at(
            &store,
            "srv_phone_1",
            "pt_002",
            CaptureChannel::Both,
            impulse(0.5, 2_048),
            3_000,
            Some("sha-second"),
        );
        // Position 3: only a phone recording, so it is added.
        store_at(
            &store,
            "srv_phone_1",
            "pt_003",
            CaptureChannel::Both,
            impulse(0.5, 2_048),
            100,
            None,
        );

        // A fresh store reloads everything from disk, as after a restart.
        let fresh = CaptureStore::with_root(&root);
        let result = fresh.restore_draft("draft-1").unwrap();
        assert!(result.failures.is_empty(), "{:?}", result.failures);
        assert_eq!(
            handles_of(&result),
            vec![
                "draft-1/p0/both".to_string(),
                "draft-1/p1/left".to_string(),
                "draft-1/p1/right".to_string(),
                "draft-1/p2/both".to_string(),
            ]
        );
        let adopted_first = result
            .restored
            .iter()
            .find(|s| s.handle == "draft-1/p0/both")
            .unwrap();
        assert_eq!(adopted_first.survey_id, "draft-1");
        assert_eq!(adopted_first.point_id, "p0");
        assert_eq!(adopted_first.upload_sha256.as_deref(), Some("sha-first"));
        assert_eq!(adopted_first.captured_at_ms, Some(2_000));

        // Analysis resolves the draft's handles, and the phone samples are the ones stored.
        let resolved = fresh
            .resolve("draft-1", &handles_of(&result))
            .expect("every restored handle resolves under the draft");
        assert_eq!(resolved.len(), 4);
        let phone_samples = fresh
            .resolve("srv_phone_1", &["srv_phone_1/pt_001/both".to_string()])
            .unwrap()
            .remove(0)
            .samples;
        let adopted = resolved
            .iter()
            .find(|capture| capture.summary.handle == "draft-1/p0/both")
            .unwrap();
        assert_eq!(adopted.samples, phone_samples);

        // Restoring again changes nothing: no duplicates, no double counting.
        let again = fresh.restore_draft("draft-1").unwrap();
        assert_eq!(handles_of(&again), handles_of(&result));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_position_captured_in_both_channel_modes_counts_once() {
        let root = temp_root("collision");
        link_draft(&root, "srv_phone_2", "draft-mono");
        link_draft(&root, "srv_phone_3", "draft-sub");
        let store = CaptureStore::with_root(&root);
        // Mono draft: the desktop "both" recording shares the phone's handle. The phone is newer.
        store_at(
            &store,
            "draft-mono",
            "p0",
            CaptureChannel::Both,
            impulse(0.0, 2_048),
            1_000,
            None,
        );
        store_at(
            &store,
            "srv_phone_2",
            "pt_001",
            CaptureChannel::Both,
            impulse(0.5, 2_048),
            2_000,
            Some("sha-mono"),
        );
        // Sub draft: the desktop recording is newer, so the phone one is left out.
        store_at(
            &store,
            "draft-sub",
            "p0",
            CaptureChannel::Both,
            impulse(0.0, 2_048),
            9_000,
            None,
        );
        store_at(
            &store,
            "srv_phone_3",
            "pt_001",
            CaptureChannel::Both,
            impulse(0.5, 2_048),
            2_000,
            Some("sha-sub"),
        );

        let fresh = CaptureStore::with_root(&root);
        let mono = fresh.restore_draft("draft-mono").unwrap();
        assert_eq!(handles_of(&mono), vec!["draft-mono/p0/both".to_string()]);
        assert_eq!(mono.restored[0].upload_sha256.as_deref(), Some("sha-mono"));

        let sub = fresh.restore_draft("draft-sub").unwrap();
        assert_eq!(handles_of(&sub), vec!["draft-sub/p0/both".to_string()]);
        assert_eq!(sub.restored[0].upload_sha256, None);
        assert_eq!(sub.restored[0].captured_at_ms, Some(9_000));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_draft_without_a_link_restores_only_its_own_recordings() {
        let root = temp_root("unlinked");
        let store = CaptureStore::with_root(&root);
        store_at(
            &store,
            "draft-solo",
            "p0",
            CaptureChannel::Left,
            impulse(0.0, 2_048),
            1_000,
            None,
        );
        store_at(
            &store,
            "srv_elsewhere",
            "pt_001",
            CaptureChannel::Both,
            impulse(0.5, 2_048),
            2_000,
            None,
        );
        let result = CaptureStore::with_root(&root)
            .restore_draft("draft-solo")
            .unwrap();
        assert_eq!(handles_of(&result), vec!["draft-solo/p0/left".to_string()]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn upload_hash_and_capture_time_survive_a_restart_and_old_sidecars_still_load() {
        let root = temp_root("sidecar");
        let store = CaptureStore::with_root(&root);
        store_at(
            &store,
            "srv_sidecar",
            "pt_001",
            CaptureChannel::Both,
            impulse(0.0, 2_048),
            4_242,
            Some("abc123"),
        );
        // A recording saved without a time gets the store's clock.
        let desktop = store
            .insert(NewCapture {
                survey_id: "srv_sidecar".into(),
                point_id: "pt_002".into(),
                label: "pt_002".into(),
                channel: CaptureChannel::Left,
                sample_rate: SAMPLE_RATE,
                samples: impulse(0.0, 2_048),
                clipped: false,
                drift_ppm: None,
                drift_warning: None,
            })
            .unwrap();
        assert!(desktop.captured_at_ms.is_some());

        let restored = CaptureStore::with_root(&root)
            .load_survey("srv_sidecar")
            .unwrap();
        let phone = restored
            .restored
            .iter()
            .find(|s| s.point_id == "pt_001")
            .unwrap();
        assert_eq!(phone.upload_sha256.as_deref(), Some("abc123"));
        assert_eq!(phone.captured_at_ms, Some(4_242));

        // A sidecar written before these fields existed loads with them empty.
        let sidecar = root.join("surveys/srv_sidecar/captures/pt_001-both.json");
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
        value.as_object_mut().unwrap().remove("uploadSha256");
        value.as_object_mut().unwrap().remove("capturedAtMs");
        value["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("uploadSha256");
        value["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("capturedAtMs");
        std::fs::write(&sidecar, serde_json::to_vec(&value).unwrap()).unwrap();
        let legacy = CaptureStore::with_root(&root)
            .load_survey("srv_sidecar")
            .unwrap();
        let old = legacy
            .restored
            .iter()
            .find(|s| s.point_id == "pt_001")
            .unwrap();
        assert_eq!(old.upload_sha256, None);
        assert_eq!(old.captured_at_ms, None);
        assert!(legacy.failures.is_empty(), "{:?}", legacy.failures);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_channel_spellings() {
        assert_eq!(CaptureChannel::parse("L"), Some(CaptureChannel::Left));
        assert_eq!(CaptureChannel::parse("left"), Some(CaptureChannel::Left));
        assert_eq!(CaptureChannel::parse(" R "), Some(CaptureChannel::Right));
        assert_eq!(CaptureChannel::parse("both"), Some(CaptureChannel::Both));
        assert_eq!(CaptureChannel::parse("mono"), Some(CaptureChannel::Both));
        assert_eq!(CaptureChannel::parse("centre"), None);
        assert_eq!(CaptureChannel::Left.as_str(), "left");
    }

    impl CaptureSummary {
        fn points_free(&self) -> bool {
            self.preview
                .iter()
                .all(|point| point.hz.is_finite() && point.db.is_finite())
        }
    }
}
