//! Loading and restoring saved surveys and drafts.

#[allow(clippy::wildcard_imports)]
use super::*;

impl CaptureStore {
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
}
