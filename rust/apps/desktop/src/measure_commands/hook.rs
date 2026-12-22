use super::dto::{
    BandSnrDto, CaptureSummaryDto, CaptureTargetRequest, DoneDto, ErrorDto, LevelDto, ProgressDto,
    SpectrumPointDto, TakeDto, WarningDto,
};
use super::job::{clear_active, measure_error};
use super::rates::RatesInUse;
use crate::app_state::{AppState, LiveSession};
use crate::capture_store::{CaptureStoreError, NewCapture};
use crate::correction_commands::CorrectionControl;
use crate::CommandError;
use nf_eq::GlobalEq;
use nf_measure::{
    LiveTapHook, MeasureError, MeasureWarning, MeasurementResult, MeasurementSession, SessionEvent,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

struct DesktopLiveTapHook {
    app: AppHandle,
    was_running: bool,
    /// The sweep checks the saved Correction, so it plays through the live chain.
    checks: bool,
    rates: Mutex<Option<RatesInUse>>,
}

impl LiveTapHook for DesktopLiveTapHook {
    fn suspend(&self) -> Result<(), MeasureError> {
        crate::audio_start::test_sound_begins();
        if self.was_running {
            if let Err(error) = self.stop_live() {
                // Without a suspend that worked, no `restore` follows.
                crate::audio_start::test_sound_ended(false, false);
                return Err(error);
            }
            // The software level cannot reach the output until `restore`.
            crate::volume_control::emit_current_from_watcher(&self.app);
        } else if self.checks {
            // The target is for the Correction alone, so the EQ stays out, and
            // so does Night, which adds nothing at full volume.
            set_extras(
                &self.app.state::<AppState>().correction,
                Some(GlobalEq::default()),
                1.0,
            );
        }
        self.use_rates(Some(RatesInUse::new()));
        Ok(())
    }

    fn restore(&self) {
        self.use_rates(None);
        let state = self.app.state::<AppState>();
        if self.checks {
            let volume = crate::volume_control::current_in(&state).level;
            set_extras(&state.correction, None, volume);
        }
        #[cfg(target_os = "windows")]
        if self.was_running {
            // Also after a stop meanwhile: the next session must process sound.
            crate::windows_audio::set_measurement_suspended(false);
            crate::windows_audio::publish_current(&state.correction);
        }
        let switch_on = crate::audio_commands::switch_is_on(&state);
        if crate::audio_start::test_sound_ended(self.was_running, switch_on) {
            self.restart();
            crate::tray::audio_changed(&self.app);
        }
    }
}

/// Set what live audio plays on top of the Correction: `eq` in place of the EQ
/// of the user, or theirs again with `None`, and Night for this listening
/// volume. The saved EQ stays as it is.
pub(super) fn set_extras(correction: &Mutex<CorrectionControl>, eq: Option<GlobalEq>, volume: f32) {
    if let Ok(mut control) = correction.lock() {
        control.set_audition(eq);
        control.set_night_volume(volume);
    }
}

impl DesktopLiveTapHook {
    fn use_rates(&self, rates: Option<RatesInUse>) {
        *self.rates.lock().unwrap_or_else(PoisonError::into_inner) = rates;
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn stop_live(&self) -> Result<(), MeasureError> {
        let state = self.app.state::<AppState>();
        let mut live = state.live.lock().map_err(|_| {
            MeasureError::Backend("live audio lock poisoned while suspending".to_string())
        })?;
        if let Some(session) = live.take() {
            session.stop();
            #[cfg(target_os = "linux")]
            crate::linux_audio::session_ended();
        }
        if let Ok(mut control) = state.correction.lock() {
            control.clear_session();
        }
        Ok(())
    }

    /// Start live audio again. On Windows only a session that ended meanwhile
    /// needs it.
    fn restart(&self) {
        let state = self.app.state::<AppState>();
        let Ok(mut live) = state.live.lock() else {
            return;
        };
        if live.is_some() {
            return;
        }
        let started = LiveSession::probe()
            .map_err(|error| error.to_string())
            .and_then(|info| {
                let runtime = state
                    .correction
                    .lock()
                    .map_err(|_| "correction state lock poisoned".to_string())?
                    .prepare_session(info.sample_rate.round() as u32)?;
                crate::audio_commands::start_session(&self.app, runtime)
            });
        crate::audio_commands::note_start(started.as_ref().err().map(String::as_str));
        let started = match started {
            Ok(session) => {
                *live = Some(session);
                true
            }
            Err(error) => {
                tracing::error!("measurement: could not restore live audio: {error}");
                false
            }
        };
        if let Ok(mut control) = state.correction.lock() {
            if started {
                control.refresh_after_start();
            } else {
                control.clear_session();
            }
        };
    }

    /// The session stays: its effect only passes sound through for the sweep.
    #[cfg(target_os = "windows")]
    fn stop_live(&self) -> Result<(), MeasureError> {
        crate::windows_audio::set_measurement_suspended(true);
        let state = self.app.state::<AppState>();
        crate::windows_audio::publish_current(&state.correction);
        if let Ok(live) = state.live.lock() {
            if let Some(session) = live.as_ref() {
                // Wait until the effect's state file confirms the switch, at most 1 s.
                session.wait_processing(false, Duration::from_secs(1));
            }
        };
        Ok(())
    }
}

/// Why a check sweep would not hear the saved Correction, if it would not.
pub(super) fn check_obstacle(
    running: bool,
    faulted: bool,
    correction: &CorrectionControl,
) -> Option<&'static str> {
    if !running {
        Some("Neutrafi is not processing audio. Start system audio before checking.")
    } else if faulted {
        Some("Correction stopped after an error. Restart it before checking.")
    } else if !correction.is_enabled() {
        Some("Correction is off, so the sweep would measure the room without it.")
    } else if correction.is_bypassed() {
        Some("Correction is bypassed, so the sweep would hear the original sound.")
    } else {
        None
    }
}

/// `suspend` stops the live chain for the sweep. Without it the sweep is a
/// check of the saved Correction, so it is refused when it would not play
/// through that Correction.
pub(crate) fn build_hook(
    app: &AppHandle,
    suspend: bool,
) -> Result<Arc<dyn LiveTapHook>, CommandError> {
    // A session that died is stopped for a sweep too: left in place, a device
    // change would start it again while the sweep plays.
    let (present, running, faulted) = {
        let state = app.state::<AppState>();
        let live = state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?;
        let session = live.as_ref();
        (
            session.is_some(),
            session.is_some_and(LiveSession::is_running),
            session.is_some_and(LiveSession::faulted),
        )
    };
    if !suspend {
        let state = app.state::<AppState>();
        let correction = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        if let Some(reason) = check_obstacle(running, faulted, &correction) {
            return Err(CommandError::new("measure.not_processing", reason));
        }
    }
    Ok(Arc::new(DesktopLiveTapHook {
        app: app.clone(),
        was_running: present && suspend,
        checks: running && !suspend,
        rates: Mutex::new(None),
    }))
}

/// Forward the events of one job. `pause` keeps the locating clicks silent
/// until the sweep is over.
pub(super) fn pump_events(
    app: AppHandle,
    job_id: String,
    session: MeasurementSession,
    capture_target: Option<CaptureTargetRequest>,
    metadata: crate::capture_store::CaptureMetadata,
    pause: crate::wired_tracking::SweepPause,
) {
    let ended = loop {
        match session.recv_timeout(Duration::from_millis(100)) {
            Ok(SessionEvent::Progress(progress)) => {
                let _ = app.emit(
                    "measure://progress",
                    ProgressDto {
                        job_id: job_id.clone(),
                        stage: progress.stage.as_str().to_string(),
                        fraction: progress.fraction,
                        recorded_frames: progress.recorded_frames,
                        total_frames: progress.total_frames,
                        message: progress.message,
                    },
                );
            }
            Ok(SessionEvent::Level(level)) => {
                let _ = app.emit(
                    "measure://level",
                    LevelDto {
                        job_id: job_id.clone(),
                        rms_dbfs: level.rms_dbfs,
                        peak_dbfs: level.peak_dbfs,
                        clipped: level.clipped,
                    },
                );
            }
            Ok(SessionEvent::Done(result)) => {
                break done_payload(
                    &job_id,
                    result,
                    capture_target.as_ref(),
                    &app.state::<AppState>().captures,
                    metadata,
                );
            }
            Ok(SessionEvent::Error(error)) => break Err(measure_error(error)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break Err(CommandError::new(
                    "measure.internal",
                    "Measurement worker exited without a result",
                ));
            }
        }
    };
    let _ = session.join();
    settle(&job_id, pause, || {
        let _ = match ended {
            Ok(payload) => app.emit("measure://done", payload),
            Err(error) => app.emit(
                "measure://error",
                ErrorDto {
                    job_id: job_id.clone(),
                    code: error.code,
                    message: error.message,
                },
            ),
        };
    });
}

/// End a job, then announce it. The page starts the next sweep as soon as it
/// hears of the end: an old job would still count as busy, and clicks that
/// restart late would play over that sweep.
pub(super) fn settle<P>(job_id: &str, pause: P, announce: impl FnOnce()) {
    clear_active(job_id);
    drop(pause);
    announce();
}

pub(super) fn band_snr_dto(ir: &[f32], sample_rate: u32) -> Option<BandSnrDto> {
    let ir: Vec<f64> = ir.iter().map(|sample| f64::from(*sample)).collect();
    nf_room::band_snr(&ir, sample_rate).map(|snr| BandSnrDto {
        low_db: snr.low_db,
        mid_db: snr.mid_db,
        high_db: snr.high_db,
        passes: snr.passes(),
        bass_fails: snr.bass_fails(),
    })
}

pub(super) fn done_payload(
    job_id: &str,
    result: MeasurementResult,
    capture_target: Option<&CaptureTargetRequest>,
    captures: &crate::capture_store::CaptureStore,
    metadata: crate::capture_store::CaptureMetadata,
) -> Result<DoneDto, CommandError> {
    let stored = store_capture(&result, capture_target, captures, metadata)?;
    let sample_rate = result.sample_rate;
    let takes = result
        .takes
        .into_iter()
        .map(|take| TakeDto {
            index: take.index,
            direct_delay_samples: take.direct_delay_samples,
            ir_offset_samples: take.ir_offset_samples,
            peak_index: take.analysis.peak_index,
            onset_index: take.analysis.onset_index,
            delay_samples: take.analysis.delay_samples,
            peak_amplitude: take.analysis.peak_amplitude,
            peak_db: take.analysis.peak_db,
            rt60_s: take.analysis.rt60_s,
            t20_s: take.analysis.t20_s,
            t30_s: take.analysis.t30_s,
            snr_db: take.analysis.snr_db,
            band_snr: band_snr_dto(&take.ir, sample_rate),
            loopback_delay_samples: take.loopback_delay_samples,
            magnitude: take
                .analysis
                .magnitude
                .into_iter()
                .map(|point| SpectrumPointDto {
                    hz: point.hz,
                    db: point.db,
                })
                .collect(),
        })
        .collect();
    Ok(DoneDto {
        job_id: job_id.to_string(),
        sample_rate: result.sample_rate,
        takes,
        capture: stored,
        drift_ppm: result.drift.map(|drift| drift.ppm),
        drift_samples: result.drift.map(|drift| drift.samples),
        drift_span_seconds: result.drift.map(|drift| drift.span_seconds),
        noise_floor_dbfs: result.diagnostics.noise_floor_dbfs,
        peak_dbfs: result.diagnostics.peak_dbfs,
        clipped: result.diagnostics.clipped,
        too_quiet: result.diagnostics.too_quiet,
        warnings: warning_dtos(&result.warnings),
        band_snr: None,
    })
}

/// Store the first take's IR and return the small handle payload.
pub(super) fn store_capture(
    result: &MeasurementResult,
    target: Option<&CaptureTargetRequest>,
    captures: &crate::capture_store::CaptureStore,
    metadata: crate::capture_store::CaptureMetadata,
) -> Result<Option<CaptureSummaryDto>, CommandError> {
    let Some(target) = target else {
        return Ok(None);
    };
    let take = result.takes.first().ok_or_else(|| {
        CommandError::new(
            "measure.no_signal",
            "The measurement finished without a usable impulse response.",
        )
    })?;
    let drift_warning = result
        .warnings
        .iter()
        .find(|warning| warning.code().contains("drift"))
        .map(|warning| warning.message().to_string());
    let summary = captures
        .insert_with_metadata(
            NewCapture {
                survey_id: target.survey_id.clone(),
                point_id: target.point_id.clone(),
                label: target
                    .label
                    .clone()
                    .unwrap_or_else(|| format!("Point {}", target.point_id)),
                channel: target.channel(),
                sample_rate: result.sample_rate,
                samples: take.ir.iter().map(|sample| f64::from(*sample)).collect(),
                arrival_ms: take.loopback_delay_samples.map(|latency| {
                    (take.direct_delay_samples - latency) * 1_000.0 / f64::from(result.sample_rate)
                }),
                clipped: result.diagnostics.clipped,
                drift_ppm: result.drift.map(|drift| drift.ppm),
                drift_warning,
            },
            metadata,
        )
        .map_err(capture_store_error)?;
    Ok(Some(summary))
}

pub(super) fn capture_store_error(error: CaptureStoreError) -> CommandError {
    CommandError::new(error.code(), error.to_string())
}

pub(super) fn warning_dtos(warnings: &[MeasureWarning]) -> Vec<WarningDto> {
    warnings
        .iter()
        .map(|warning| WarningDto {
            code: warning.code().to_string(),
            message: warning.message().to_string(),
        })
        .collect()
}
