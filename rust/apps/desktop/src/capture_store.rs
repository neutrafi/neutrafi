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

use nf_room::{analyze, fractional_octave_smoothing};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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

    /// Validate, analyse and store one capture.
    ///
    /// Re-inserting the same `survey / position / channel` replaces the old IR.
    pub fn insert(&self, capture: NewCapture) -> Result<CaptureSummary, CaptureStoreError> {
        let survey_id = capture.survey_id.trim();
        let point_id = capture.point_id.trim();
        if survey_id.is_empty() {
            return Err(CaptureStoreError::EmptyId("survey id"));
        }
        if point_id.is_empty() {
            return Err(CaptureStoreError::EmptyId("point id"));
        }
        if survey_id.contains('/') || point_id.contains('/') {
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
        if capture.samples.iter().any(|sample| !sample.is_finite()) {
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

/// Build the opaque handle for a capture.
pub fn make_handle(survey_id: &str, point_id: &str, channel: CaptureChannel) -> String {
    format!("{survey_id}/{point_id}/{}", channel.as_str())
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
        assert!(summary.snr_db.map_or(true, f64::is_finite));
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
