//! Resolving capture handles and importing legacy phone impulse responses.

#[allow(clippy::wildcard_imports)]
use super::*;

impl CaptureStore {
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
                            arrival_ms: None,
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
}
