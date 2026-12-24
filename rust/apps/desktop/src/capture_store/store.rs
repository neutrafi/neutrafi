//! Capture store construction and insertion.

#[allow(clippy::wildcard_imports)]
use super::*;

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

    pub(super) fn capture_dir(&self, survey_id: &str) -> Option<PathBuf> {
        self.root
            .as_ref()
            .map(|root| root.join("surveys").join(survey_id).join("captures"))
    }

    /// Check the limits for a recording of `samples` samples that takes the place
    /// of `existing` samples, or of none. Returns the total with it.
    ///
    /// Where the files are on disk, surveys other than `keep` leave the memory
    /// first. Resuming or refining one reads it from there again.
    pub(super) fn make_room(
        &self,
        inner: &mut Inner,
        keep: &[&str],
        existing: usize,
        samples: usize,
    ) -> Result<usize, CaptureStoreError> {
        let after = |inner: &Inner| {
            (
                inner.total_captures() + usize::from(existing == 0),
                inner.total_samples - existing + samples,
            )
        };
        let full = |(captures, samples)| captures > MAX_CAPTURES || samples > MAX_TOTAL_SAMPLES;
        if full(after(inner)) && self.root.is_some() {
            inner.surveys.retain(|id, _| keep.contains(&id.as_str()));
            let left = inner.surveys.values().flatten();
            inner.total_samples = left.map(|stored| stored.samples.len()).sum();
        }
        let (captures, samples) = after(inner);
        if full((captures, samples)) {
            return Err(CaptureStoreError::Full {
                captures,
                samples,
                max_captures: MAX_CAPTURES,
                max_samples: MAX_TOTAL_SAMPLES,
            });
        }
        Ok(samples)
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
            direct_delay_ms: capture.arrival_ms,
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
        let samples = capture.samples.len();
        let samples_after = self.make_room(&mut inner, &[survey_id], existing_samples, samples)?;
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
}
