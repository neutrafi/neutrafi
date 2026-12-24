//! Accepting and deconvolving phone captures for the active survey.

#[allow(clippy::wildcard_imports)]
use super::*;

impl ActiveSurvey {
    /// The phone has started recording the requested capture: play the sweep.
    /// Returns the sweep, whether the live correction stays on, and the flag
    /// that stops it.
    ///
    /// Idempotent while playback/upload is already in flight, so a retried
    /// `capture_ready` does not start a second sweep.
    pub(super) fn capture_ready(
        &mut self,
        survey_id: &str,
        point_id: &str,
    ) -> Result<Option<(SweepSettings, bool, SweepStop)>, BackendError> {
        if survey_id != self.survey_id {
            return Err(BackendError::survey_not_active());
        }
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| pending.request_id == point_id)
        else {
            return Err(BackendError::capture_rejected(
                "The desktop is not waiting for that capture.",
            ));
        };
        if matches!(
            pending.phase,
            CapturePhase::Playing | CapturePhase::Uploading
        ) {
            return Ok(None);
        }
        pending.phase = CapturePhase::Playing;
        if let Some(sink) = &self.event_sink {
            sink(SurveyEvent::SweepStarted {
                survey_id: self.survey_id.clone(),
                point_id: pending.ask.point_id.clone(),
                duration_ms: pending.sweep.capture_duration_ms(),
            });
        }
        Ok(Some((
            pending.sweep.clone(),
            pending.ask.keep_live_processing,
            pending.stop.clone(),
        )))
    }

    /// Playback worker result: wait for the upload, or fail the request.
    pub(super) fn playback_finished(
        &mut self,
        point_id: &str,
        result: Result<PlaybackReport, String>,
    ) {
        let matches = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.request_id == point_id);
        if !matches {
            return;
        }
        match result {
            Ok(_) => {
                if let Some(pending) = self.pending.as_mut() {
                    pending.phase = CapturePhase::Uploading;
                }
            }
            Err(message) => {
                // The recording would hold no sweep, so the upload is not awaited.
                self.cancel_pending(SurveyError::Playback(message));
            }
        }
    }

    /// Accept a complete, hash-verified phone capture for the pending request.
    pub fn capture_complete(
        &mut self,
        capture: CapturedPoint,
    ) -> Result<CaptureOutcome, BackendError> {
        let sweep = self.sweep_for(&capture)?;
        self.capture_measured(&capture, measure(&sweep, &capture))
    }

    /// The sweep that `capture` recorded, if the desktop still waits for it.
    pub(super) fn sweep_for(&self, capture: &CapturedPoint) -> Result<SweepSettings, BackendError> {
        if capture.survey_id != self.survey_id {
            return Err(BackendError::survey_not_active());
        }
        self.pending
            .as_ref()
            .filter(|pending| pending.request_id == capture.point_id)
            .map(|pending| pending.sweep.clone())
            .ok_or_else(|| {
                BackendError::capture_rejected("The desktop is not waiting for that capture.")
            })
    }

    /// Store what [`measure`] found and answer the request, unless the desktop
    /// stopped waiting for it meanwhile.
    pub(super) fn capture_measured(
        &mut self,
        capture: &CapturedPoint,
        measured: Result<Measured, BackendError>,
    ) -> Result<CaptureOutcome, BackendError> {
        self.sweep_for(capture)?;
        let pending = self
            .pending
            .take()
            .ok_or_else(BackendError::survey_not_active)?;
        match measured.and_then(|measured| self.store(&pending, capture, measured)) {
            Ok((result, done)) => {
                if let Some(sink) = &self.event_sink {
                    sink(SurveyEvent::CaptureReceived {
                        survey_id: self.survey_id.clone(),
                        point_id: pending.ask.point_id.clone(),
                        channel: pending.ask.channel,
                        snr_db: done.summary.snr_db,
                    });
                }
                pending.finish(Ok(done));
                Ok(CaptureOutcome {
                    result,
                    guidance: None,
                    capture_request: None,
                    ended: None,
                })
            }
            Err(error) => {
                pending.finish(Err(SurveyError::CaptureFailed(error.message.clone())));
                Err(error)
            }
        }
    }

    /// Store one measured recording.
    fn store(
        &self,
        pending: &PendingCapture,
        capture: &CapturedPoint,
        measured: Measured,
    ) -> Result<(CaptureResult, PhoneCaptureDone), BackendError> {
        let sink = self
            .capture_sink
            .as_ref()
            .ok_or_else(|| BackendError::internal("The desktop cannot store captures."))?;
        let summary = sink(PhoneCapture {
            survey_id: &pending.ask.draft_id,
            point_id: &pending.ask.point_id,
            label: &pending.ask.label,
            channel: pending.ask.channel,
            samples: &measured.ir,
            clipped: measured.clipped,
            sweep: &pending.sweep,
            drift_ppm: measured.drift_ppm,
            warning: measured.warning.clone(),
            upload_sha256: &capture.sha256,
            captured_at_ms: unix_ms(),
        })
        .map_err(BackendError::internal)?;
        let radius_m = self.guidance().uncertainty.radius_m;
        let result = CaptureResult {
            survey_id: self.survey_id.clone(),
            point_id: capture.point_id.clone(),
            accepted: true,
            reason: None,
            warning: measured.warning.clone(),
            metrics: CaptureMetrics {
                snr_db: summary.snr_db.unwrap_or(40.0).clamp(0.0, 120.0),
                drift_ms: measured.drift_ms.unwrap_or(0.0),
                drift_ppm: measured.drift_ppm,
                position_uncertainty_m: radius_m,
            },
            // Positions guide only; a capture never changes them.
            uncertainty: UncertaintyDelta {
                before_radius_m: radius_m,
                after_radius_m: radius_m,
                improved_pct: 0.0,
            },
            response_preview: measured.response_preview,
        };
        let done = PhoneCaptureDone {
            band_snr: measured.band_snr,
            summary,
            peak_dbfs: measured.peak_dbfs,
            clipped: measured.clipped,
            too_quiet: measured.peak_dbfs < MIN_PEAK_DBFS,
            drift_ppm: measured.drift_ppm,
            drift_ms: measured.drift_ms,
            onset_delay_samples: measured.onset_delay_samples,
            warning: measured.warning,
        };
        Ok((result, done))
    }
}

/// What [`measure`] found in one recording.
pub(super) struct Measured {
    ir: Vec<f64>,
    peak_dbfs: f64,
    clipped: bool,
    drift_ppm: Option<f64>,
    drift_ms: Option<f64>,
    onset_delay_samples: f64,
    warning: Option<String>,
    band_snr: Option<BandSnr>,
    response_preview: Option<Vec<ResponsePoint>>,
}

/// Deconvolve one recording and correct its drift. This is most of the work of
/// a capture and needs nothing of the survey, so it runs without its lock.
pub(super) fn measure(
    sweep_settings: &SweepSettings,
    capture: &CapturedPoint,
) -> Result<Measured, BackendError> {
    if capture.sample_rate_hz != CAPTURE_SAMPLE_RATE_HZ {
        return Err(BackendError::capture_rejected(
            "The capture must be 48 kHz mono audio.",
        ));
    }
    if capture.samples.is_empty() {
        return Err(BackendError::capture_rejected(
            "The capture arrived with no audio samples.",
        ));
    }
    if capture.samples.iter().any(|sample| !sample.is_finite()) {
        return Err(BackendError::capture_rejected(
            "The capture contained a non-finite sample.",
        ));
    }
    let peak = capture
        .samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    let clipped = peak >= CLIP_LEVEL;
    let peak_dbfs = 20.0 * f64::from(peak).max(1e-12).log10();

    let recording: Vec<f64> = capture
        .samples
        .iter()
        .map(|sample| f64::from(*sample))
        .collect();
    let sweep = Sweep::new(sweep_settings.spec())
        .map_err(|error| BackendError::capture_rejected(format!("Sweep setup failed: {error}.")))?;
    let deconvolution = sweep.deconvolve(&recording).map_err(|error| {
        BackendError::capture_rejected(format!(
            "The phone capture could not be deconvolved: {error}."
        ))
    })?;
    let located = locate_response(deconvolution.aligned(), CAPTURE_SAMPLE_RATE_HZ)
        .map_err(BackendError::capture_rejected)?;
    let sweep_arrival = located.peak_delay_samples.max(0.0) as usize;
    let mark_lead = (nf_room::timing::MARK_LEAD_S * f64::from(CAPTURE_SAMPLE_RATE_HZ)) as usize;
    let before_sound = capture
        .samples
        .get(..sweep_arrival.saturating_sub(mark_lead))
        .unwrap_or_default();
    if nf_measure::digital_silence(before_sound, CAPTURE_SAMPLE_RATE_HZ) {
        return Err(BackendError::capture_rejected(
            nf_measure::MeasureWarning::ProcessedMic.message(),
        ));
    }
    // Timing marks around the sweep give the phone's clock drift; undo it
    // and measure again. Without marks, fall back to the sweep estimate.
    let marked = nf_room::timing::marked_sweep(&sweep);
    let corrected = nf_room::timing::mark_drift(
        &recording,
        &marked,
        located.peak_delay_samples,
        CAPTURE_SAMPLE_RATE_HZ,
    )
    .and_then(|found| {
        let resampled = nf_room::timing::undo_clock_drift(&recording, found.ppm)?;
        let deconvolution = sweep.deconvolve(&resampled).ok()?;
        let located = locate_response(deconvolution.aligned(), CAPTURE_SAMPLE_RATE_HZ).ok()?;
        let nominal = (marked.mark_starts[1] - marked.mark_starts[0]) as f64;
        Some((
            located,
            CaptureDrift {
                ppm: found.ppm,
                measured_span_samples: nominal * found.clock_ratio,
                nominal_span_samples: nominal,
            },
        ))
    });
    let drift_corrected = corrected.is_some();
    let (located, drift) = match corrected {
        Some((located, drift)) => (located, Some(drift)),
        None => {
            let drift = estimate_capture_drift(
                &recording,
                &sweep,
                located.peak_delay_samples,
                CAPTURE_SAMPLE_RATE_HZ,
            );
            (located, drift)
        }
    };
    let ir = located.ir.clone();
    let drift_ppm = drift.map(|drift| drift.ppm);
    let drift_ms = drift.map(|drift| drift.drift_ms(sweep_settings.duration_s));
    // A drift the marks corrected no longer costs timing or phase.
    let warning = drift
        .filter(|drift| !drift_corrected && drift.is_high())
        .map(|drift| {
            format!(
                "Clock drift {:.0} ppm is above the {:.0} ppm threshold; timing and phase may be less accurate.",
                drift.ppm, DRIFT_WARN_PPM
            )
        });
    let analysis = analyze(&ir, CAPTURE_SAMPLE_RATE_HZ).ok();
    Ok(Measured {
        band_snr: nf_room::band_snr(&ir, CAPTURE_SAMPLE_RATE_HZ),
        response_preview: response_preview(analysis.as_ref().map(|a| &a.magnitude)),
        ir,
        peak_dbfs,
        clipped,
        drift_ppm,
        drift_ms,
        onset_delay_samples: located.peak_delay_samples,
        warning,
    })
}
