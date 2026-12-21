#[cfg(target_os = "macos")]
use super::dto::{
    BandSnrDto, CaptureSummaryDto, CaptureTargetRequest, DoneDto, ErrorDto, LevelDto, ProgressDto,
    SpectrumPointDto, TakeDto, WarningDto,
};
#[cfg(target_os = "macos")]
use super::job::clear_active;
#[cfg(target_os = "macos")]
use crate::app_state::{AppState, LiveEqProcessor};
#[cfg(target_os = "macos")]
use crate::capture_store::{CaptureStoreError, NewCapture};
#[cfg(target_os = "macos")]
use crate::CommandError;
#[cfg(target_os = "macos")]
use nf_measure::{
    LiveTapHook, MeasureError, MeasureWarning, MeasurementResult, MeasurementSession, SessionEvent,
};
#[cfg(target_os = "macos")]
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::time::Duration;
#[cfg(target_os = "macos")]
use tauri::{AppHandle, Emitter, Manager};

#[cfg(target_os = "macos")]
pub(super) struct DesktopLiveTapHook {
    pub(super) app: AppHandle,
    pub(super) settings: nf_eq::GlobalEq,
    pub(super) was_running: bool,
}

#[cfg(target_os = "macos")]
impl LiveTapHook for DesktopLiveTapHook {
    fn suspend(&self) -> Result<(), MeasureError> {
        if !self.was_running {
            return Ok(());
        }
        let state = self.app.state::<AppState>();
        {
            let mut live = state.live.lock().map_err(|_| {
                MeasureError::Backend("live audio lock poisoned while suspending".to_string())
            })?;
            if let Some(session) = live.take() {
                session.stop();
            }
        }
        if let Ok(mut control) = state.correction.lock() {
            control.clear_session();
        }
        // The software level cannot reach the output until `restore`.
        crate::volume_control::emit_current_from_watcher(&self.app);
        Ok(())
    }

    fn restore(&self) {
        if self.was_running {
            self.restart();
            crate::tray::audio_changed(&self.app);
        }
    }
}

#[cfg(target_os = "macos")]
impl DesktopLiveTapHook {
    fn restart(&self) {
        let state = self.app.state::<AppState>();
        let Ok(mut live) = state.live.lock() else {
            return;
        };
        if live.is_some() {
            return;
        }
        let sample_rate = nf_audio_macos::MacAudioSession::probe()
            .map(|info| info.sample_rate.round() as u32)
            .unwrap_or(48_000);
        let Ok(runtime) = state.correction.lock().map(|mut control| {
            control.set_eq(self.settings.clone());
            control.prepare_session(sample_rate)
        }) else {
            return;
        };
        let Ok(runtime) = runtime else {
            return;
        };
        match nf_audio_macos::MacAudioSession::start(Box::new(LiveEqProcessor::new(runtime))) {
            Ok(session) => {
                *live = Some(session);
                if let Ok(mut control) = state.correction.lock() {
                    control.refresh_after_start();
                }
            }
            Err(error) => {
                if let Ok(mut control) = state.correction.lock() {
                    control.clear_session();
                }
                tracing::error!("measurement: could not restore live audio: {error}");
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn build_hook(
    app: &AppHandle,
    suspend: bool,
) -> Result<Arc<dyn LiveTapHook>, CommandError> {
    let state = app.state::<AppState>();
    let was_running = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?
        .is_some();
    let settings = crate::current_settings(&state)?;
    Ok(Arc::new(DesktopLiveTapHook {
        app: app.clone(),
        settings,
        was_running: was_running && suspend,
    }))
}

#[cfg(target_os = "macos")]
pub(super) fn pump_events(
    app: AppHandle,
    job_id: String,
    session: MeasurementSession,
    capture_target: Option<CaptureTargetRequest>,
    metadata: crate::capture_store::CaptureMetadata,
) {
    let mut disconnected = false;
    loop {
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
                let state = app.state::<AppState>();
                match done_payload(
                    &job_id,
                    result,
                    capture_target.as_ref(),
                    &state.captures,
                    metadata.clone(),
                ) {
                    Ok(payload) => {
                        let _ = app.emit("measure://done", payload);
                    }
                    Err(error) => {
                        let _ = app.emit(
                            "measure://error",
                            ErrorDto {
                                job_id: job_id.clone(),
                                code: error.code.clone(),
                                message: error.message.clone(),
                            },
                        );
                    }
                }
                break;
            }
            Ok(SessionEvent::Error(error)) => {
                let _ = app.emit(
                    "measure://error",
                    ErrorDto {
                        job_id: job_id.clone(),
                        code: error.code().to_string(),
                        message: error.to_string(),
                    },
                );
                break;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if session.is_finished() {
                    continue;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                disconnected = true;
                break;
            }
        }
    }
    let _ = session.join();
    if disconnected {
        let _ = app.emit(
            "measure://error",
            ErrorDto {
                job_id: job_id.clone(),
                code: "measure.internal".to_string(),
                message: "Measurement worker exited without a result".to_string(),
            },
        );
    }
    clear_active(&job_id);
}

#[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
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
                clipped: result.diagnostics.clipped,
                drift_ppm: result.drift.map(|drift| drift.ppm),
                drift_warning,
            },
            metadata,
        )
        .map_err(capture_store_error)?;
    Ok(Some(summary))
}

#[cfg(target_os = "macos")]
pub(super) fn capture_store_error(error: CaptureStoreError) -> CommandError {
    CommandError::new(error.code(), error.to_string())
}

#[cfg(target_os = "macos")]
pub(super) fn warning_dtos(warnings: &[MeasureWarning]) -> Vec<WarningDto> {
    warnings
        .iter()
        .map(|warning| WarningDto {
            code: warning.code().to_string(),
            message: warning.message().to_string(),
        })
        .collect()
}
