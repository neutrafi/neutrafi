use super::dto::{
    BandSnrDto, CaptureSummaryDto, CaptureTargetRequest, DoneDto, ErrorDto, LevelDto, ProgressDto,
    SpectrumPointDto, TakeDto, WarningDto,
};
use super::job::{measure_error, LevelJob};
use super::rates::{change_rate, runs_at_another_rate, RatesInUse};
use crate::app_state::{AppState, LiveSession};
use crate::audio_commands::Muted;
use crate::capture_store::{CaptureStoreError, NewCapture};
use crate::correction_commands::CorrectionControl;
use crate::CommandError;
use nf_eq::GlobalEq;
use nf_measure::{
    LiveTapHook, MeasureError, MeasureWarning, MeasurementResult, MeasurementSession, SessionEvent,
};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "macos")]
use std::sync::Weak;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// What keeps the apps silent now, for a sound that begins while another plays:
/// each holds it, so it goes with the last one.
#[cfg(target_os = "macos")]
static MUTED: Mutex<Weak<Muted>> = Mutex::new(Weak::new());

struct DesktopLiveTapHook {
    app: AppHandle,
    /// The sample rate of a sweep that checks the saved Correction, so it plays
    /// through the live chain. Empty for any other sweep.
    check_rate: Option<f64>,
    /// `suspend` stopped live audio.
    stopped: AtomicBool,
    /// Keeps the apps silent until live audio is back.
    muted: Mutex<Option<Arc<Muted>>>,
    rates: Mutex<Option<RatesInUse>>,
}

impl LiveTapHook for DesktopLiveTapHook {
    fn suspend(&self) -> Result<(), MeasureError> {
        if self.check_rate.is_some() {
            #[cfg(target_os = "macos")]
            nf_audio_macos::play_sweeps_through_live(true);
            // The target is for the Correction alone, so the EQ stays out, and
            // so do Night, which adds nothing at full volume, and the mode and
            // the level of the route.
            set_extras(
                &self.app.state::<AppState>().correction,
                Some(GlobalEq::default()),
                1.0,
            );
        } else if crate::audio_start::test_sound_begins(|| self.stop_live(false)) {
            self.stopped.store(true, Ordering::Release);
            // The software level cannot reach the output until `restore`.
            crate::volume_control::emit_current_from_watcher(&self.app);
        }
        #[cfg(target_os = "windows")]
        if self.check_rate.is_none() && !self.passes_through() {
            self.restore();
            return Err(MeasureError::StillCorrected);
        }
        self.use_rates(Some(RatesInUse::new()));
        if let Some(rate) = self.check_rate.filter(|_| cfg!(target_os = "macos")) {
            if let Err(error) = self.move_live_to(rate) {
                self.restore();
                return Err(error);
            }
        }
        Ok(())
    }

    fn restore(&self) {
        self.use_rates(None);
        // Dropped on return, with live audio back or not to come back.
        let _muted = self.take_muted();
        let state = self.app.state::<AppState>();
        if self.check_rate.is_some() {
            #[cfg(target_os = "macos")]
            nf_audio_macos::play_sweeps_through_live(false);
            let volume = crate::volume_control::current_in(&state).listening();
            set_extras(&state.correction, None, volume);
            return;
        }
        let stopped = self.stopped.swap(false, Ordering::AcqRel);
        let needed = crate::audio_commands::needs_audio(&self.app);
        if crate::audio_start::test_sound_ended(stopped, needed, resume_live) {
            crate::audio_commands::start_after_a_sound(&self.app);
            crate::tray::audio_changed(&self.app);
        }
    }
}

/// Set what live audio plays on top of the Correction: `eq` in place of the EQ
/// of the user and only the channels of the route, or theirs again with `None`,
/// and Night for this listening volume. The saved EQ stays as it is.
pub(super) fn set_extras(correction: &Mutex<CorrectionControl>, eq: Option<GlobalEq>, volume: f32) {
    if let Ok(mut control) = correction.lock() {
        control.set_checking(eq.is_some());
        control.set_audition(eq);
        control.set_night_volume(volume);
    }
}

/// Lets the Windows effects process sound again, also after a stop meanwhile: the
/// next session must do so too. Elsewhere live audio starts again instead.
fn resume_live() {
    #[cfg(target_os = "windows")]
    crate::windows_audio::set_measurement_suspended(false);
}

impl DesktopLiveTapHook {
    fn take_muted(&self) -> Option<Arc<Muted>> {
        self.muted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn use_rates(&self, rates: Option<RatesInUse>) {
        *self.rates.lock().unwrap_or_else(PoisonError::into_inner) = rates;
    }

    /// A sweep sets its rate on the output. Live audio at another rate would
    /// start again in the middle of the check to follow it, so it moves first.
    fn move_live_to(&self, rate: f64) -> Result<(), MeasureError> {
        let backend = nf_devices::platform_backend();
        let Some(output) = crate::correction_commands::default_output() else {
            return Ok(());
        };
        if !runs_at_another_rate(backend.as_ref(), &output, rate) {
            return Ok(());
        }
        // As for a test sound, nothing else starts live audio meanwhile.
        let stopped = crate::audio_start::test_sound_begins(|| self.stop_live(true));
        let moved = change_rate(backend.as_ref(), &output, rate);
        let state = self.app.state::<AppState>();
        let needed = crate::audio_commands::needs_audio(&self.app);
        if crate::audio_start::test_sound_ended(stopped, needed, resume_live) {
            crate::audio_commands::start_after_a_sound(&self.app);
        }
        drop(self.take_muted());
        crate::tray::audio_changed(&self.app);
        moved.map_err(MeasureError::Backend)?;
        if crate::live_tap_running(&state) {
            Ok(())
        } else {
            Err(MeasureError::Backend(format!(
                "Live audio did not start at the {rate} Hz of the check."
            )))
        }
    }

    /// Whether there was live audio to stop. A session that died is stopped
    /// too: left in place, a device change would start it again. The apps stay
    /// silent when it `starts_again` at once, or when the software volume or mute
    /// held them down: they would play past it, at full level.
    #[cfg(target_os = "macos")]
    fn stop_live(&self, starts_again: bool) -> bool {
        let state = self.app.state::<AppState>();
        let lowered = state
            .correction
            .lock()
            .is_ok_and(|control| control.software_volume_lowers());
        if !starts_again && !lowered {
            return crate::audio_commands::end_session(&state);
        }
        let mut shared = MUTED.lock().unwrap_or_else(PoisonError::into_inner);
        let ended = crate::audio_commands::end_session_muted(&state).map(Arc::new);
        let stopped = ended.is_some();
        let muted = ended.or_else(|| shared.upgrade());
        *shared = muted.as_ref().map_or_else(Weak::new, Arc::downgrade);
        *self.muted.lock().unwrap_or_else(PoisonError::into_inner) = muted;
        stopped
    }

    #[cfg(target_os = "linux")]
    fn stop_live(&self, _starts_again: bool) -> bool {
        crate::audio_commands::end_session(&self.app.state::<AppState>())
    }

    /// The session stays: its effects only pass sound through for the sweep.
    #[cfg(target_os = "windows")]
    fn stop_live(&self, _starts_again: bool) -> bool {
        crate::windows_audio::set_measurement_suspended(true);
        let state = self.app.state::<AppState>();
        let live = state.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.is_some()
    }

    /// Whether the state files confirm within a second that `stop_live` worked.
    #[cfg(target_os = "windows")]
    fn passes_through(&self) -> bool {
        let state = self.app.state::<AppState>();
        let live = state.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.as_ref()
            .is_none_or(|session| session.wait_passing(Duration::from_secs(1)))
    }
}

/// The output that takes a check sweep to the saved Correction. On Linux a stream
/// on the device itself goes past it, so the sweep plays on the sink of Neutrafi.
/// On macOS live audio takes the sweep over, and on Windows the effect of the
/// output gets every stream.
pub(crate) fn check_output(output_uid: String) -> String {
    if cfg!(target_os = "linux") {
        nf_devices::LINUX_SINK_NODE_NAME.to_string()
    } else {
        output_uid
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
        Some("Neutrafi stopped after an error. Restart it before checking.")
    } else if !correction.is_enabled() {
        Some("Neutrafi is off, so the sweep would measure the room without correction.")
    } else if correction.is_bypassed() {
        Some("Neutrafi is bypassed, so the sweep would hear the original sound.")
    } else {
        None
    }
}

/// A group keeps every output busy with the sound of the apps, and it corrects
/// for itself, so neither a measurement nor a check can run beside it.
pub(super) fn group_obstacle(group: Option<String>) -> Result<(), CommandError> {
    group.map_or(Ok(()), |_| {
        Err(CommandError::new(
            "measure.group_plays",
            "An output group is playing. Stop it on the Outputs page, then try again.",
        ))
    })
}

/// The live chain stops for the sweep. With `check_rate`, the sample rate of
/// the sweep, it stays: the sweep is a check of the saved Correction, so it is
/// refused when it would not play through that Correction.
pub(crate) fn build_hook(
    app: &AppHandle,
    check_rate: Option<f64>,
) -> Result<Arc<dyn LiveTapHook>, CommandError> {
    group_obstacle(crate::device_commands::running_group_id())?;
    if check_rate.is_some() {
        let state = app.state::<AppState>();
        let (running, faulted) = {
            let live = state
                .live
                .lock()
                .map_err(|_| CommandError::internal("live audio lock poisoned"))?;
            let session = live.as_ref();
            (
                session.is_some_and(LiveSession::is_running),
                session.is_some_and(LiveSession::faulted),
            )
        };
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
        check_rate,
        stopped: AtomicBool::new(false),
        muted: Mutex::new(None),
        rates: Mutex::new(None),
    }))
}

/// Forward the events of one job. `pause` keeps the locating clicks silent
/// until the sweep is over.
pub(super) fn pump_events(
    app: AppHandle,
    job: LevelJob,
    session: MeasurementSession,
    capture_target: Option<CaptureTargetRequest>,
    metadata: crate::capture_store::CaptureMetadata,
    pause: crate::wired_tracking::SweepPause,
) {
    let job_id = job.id.clone();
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
    settle(job, pause, || {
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
pub(super) fn settle<P>(job: LevelJob, pause: P, announce: impl FnOnce()) {
    drop(job);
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
                    .unwrap_or_else(|| format!("Spot {}", target.point_id)),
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
