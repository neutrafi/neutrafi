//! Tauri surface for the exclusive macOS measurement session.
//!
//! The command layer owns no DSP and no device state of its own. It validates
//! the UI request, builds the live-tap hook, starts an `nf-audio-macos`
//! [`MeasurementSession`] on a worker, and forwards its event stream as
//! `measure://progress`, `measure://level`, `measure://done` and
//! `measure://error`. Recorded audio never crosses IPC: when the request names
//! a survey position/channel, the extracted IR goes into the desktop capture
//! store and only a small handle plus metrics cross the bridge.

use serde::{Deserialize, Serialize};
#[cfg(target_os = "macos")]
use std::sync::Mutex;
use tauri::AppHandle;

#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "macos")]
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::time::Duration;
#[cfg(target_os = "macos")]
use tauri::{Emitter, Manager};

#[cfg(target_os = "macos")]
use crate::{AppState, LiveEqProcessor};
#[cfg(target_os = "macos")]
use nf_audio_macos::{
    default_output_uid, level_check_with, list_input_devices, output_channel_count,
    permission_status, request_permission, InputDevice, LevelCheckConfig, LevelCheckResult,
    LiveTapHook, MeasureConfig, MeasureError, MeasureWarning, MeasurementResult,
    MeasurementSession, OutputRoute, PermissionStatus, SessionControl, SessionEvent,
    SessionOptions, SweepSpec,
};

// The capture store is only written by the macOS measurement path.
#[cfg(target_os = "macos")]
use crate::capture_store::{CaptureChannel, CaptureStoreError, NewCapture};
use crate::CommandError;

#[cfg(target_os = "macos")]
static JOB_COUNTER: AtomicU64 = AtomicU64::new(1);
#[cfg(target_os = "macos")]
static ACTIVE_JOB: Mutex<Option<ActiveJob>> = Mutex::new(None);

/// Whether a room measurement is recording (the tray asks before quitting).
pub(crate) fn measuring() -> bool {
    #[cfg(target_os = "macos")]
    {
        ACTIVE_JOB.lock().is_ok_and(|job| job.is_some())
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(not(target_os = "macos"))]
fn unsupported() -> CommandError {
    CommandError::new(
        "measure.unsupported",
        "Room measurement is implemented for macOS 14.2+ in this slice.",
    )
}

#[cfg(target_os = "macos")]
fn next_job_id() -> String {
    let counter = JOB_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("measure-{}-{counter}", std::process::id())
}

#[cfg(target_os = "macos")]
struct ActiveJob {
    id: String,
    control: Arc<SessionControl>,
}

// ---------------------------------------------------------------------------
// Request / response DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct StartRequest {
    pub output_uid: String,
    #[serde(default)]
    pub output_channel: u32,
    #[serde(default)]
    pub output_route: Option<Vec<u16>>,
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    #[serde(default)]
    pub loopback_channel: Option<u32>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub start_hz: Option<f64>,
    #[serde(default)]
    pub end_hz: Option<f64>,
    #[serde(default)]
    pub duration_s: Option<f64>,
    #[serde(default)]
    pub level_dbfs: Option<f32>,
    #[serde(default)]
    pub repeats: Option<u16>,
    /// Verification sweeps keep the live correction running instead of
    /// suspending it, so the measured response includes the applied filter.
    #[serde(default)]
    pub keep_live_processing: bool,
    /// Where to store the extracted IR on the desktop side. When present the
    /// capture never crosses IPC: only a handle and small metrics come back.
    #[serde(default)]
    pub capture: Option<CaptureTargetRequest>,
}

/// Survey position/channel a measurement belongs to.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct CaptureTargetRequest {
    pub survey_id: String,
    pub point_id: String,
    #[serde(default)]
    pub label: Option<String>,
    /// `left`, `right` or `both`.
    pub channel: String,
}

#[cfg(target_os = "macos")]
impl CaptureTargetRequest {
    fn validate(&self) -> Result<(), CommandError> {
        if self.survey_id.trim().is_empty() || self.point_id.trim().is_empty() {
            return Err(CommandError::new(
                "measure.invalid_config",
                "capture target needs a survey id and a position id",
            ));
        }
        CaptureChannel::parse(&self.channel).ok_or_else(|| {
            CommandError::new(
                "measure.invalid_config",
                format!("unknown capture channel {:?}", self.channel),
            )
        })?;
        Ok(())
    }

    fn channel(&self) -> CaptureChannel {
        CaptureChannel::parse(&self.channel).unwrap_or(CaptureChannel::Both)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct LevelCheckRequest {
    pub output_uid: String,
    #[serde(default)]
    pub output_channel: u32,
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub level_dbfs: Option<f32>,
    #[serde(default)]
    pub burst_s: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartResponse {
    pub job_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultOutputDto {
    pub uid: String,
    pub output_channels: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelResponse {
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionDto {
    pub status: String,
    pub authorized: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDeviceDto {
    pub uid: String,
    pub name: String,
    pub input_channels: u32,
    pub output_channels: u32,
    pub transport: String,
    pub nominal_sample_rate: f64,
    pub available_sample_rates: Vec<f64>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelCheckDto {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
    pub snr_db: Option<f32>,
    pub clipped: bool,
    pub bands: nf_room::BandLevels,
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressDto {
    pub job_id: String,
    pub stage: String,
    pub fraction: f32,
    pub recorded_frames: usize,
    pub total_frames: usize,
    pub message: String,
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelDto {
    pub job_id: String,
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub clipped: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpectrumPointDto {
    pub hz: f32,
    pub db: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BandSnrDto {
    pub low_db: f64,
    pub mid_db: f64,
    pub high_db: f64,
    /// Every band meets the capture thresholds (20, 15 and 10 dB).
    pub passes: bool,
    /// The 30–300 Hz band falls short.
    pub bass_fails: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeDto {
    pub index: u16,
    pub direct_delay_samples: f64,
    pub ir_offset_samples: usize,
    pub peak_index: usize,
    pub onset_index: usize,
    pub delay_samples: f64,
    pub peak_amplitude: f64,
    pub peak_db: f64,
    pub rt60_s: Option<f64>,
    pub t20_s: Option<f64>,
    pub t30_s: Option<f64>,
    pub snr_db: Option<f64>,
    /// Per-band SNR of the take's IR; `None` when the IR is too short.
    pub band_snr: Option<BandSnrDto>,
    pub loopback_delay_samples: Option<f64>,
    pub magnitude: Vec<SpectrumPointDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarningDto {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoneDto {
    pub job_id: String,
    pub sample_rate: u32,
    pub takes: Vec<TakeDto>,
    /// Handle + small metrics for the stored IR; the IR itself stays desktop-side.
    pub capture: Option<CaptureSummaryDto>,
    pub drift_ppm: Option<f64>,
    pub drift_samples: Option<f64>,
    pub drift_span_seconds: Option<f64>,
    pub noise_floor_dbfs: Option<f32>,
    pub peak_dbfs: f32,
    pub clipped: bool,
    pub too_quiet: bool,
    pub warnings: Vec<WarningDto>,
    /// Per-band SNR of a phone capture, which has no takes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band_snr: Option<BandSnrDto>,
}

/// Small capture payload returned to the UI after a stored measurement.
pub type CaptureSummaryDto = crate::capture_store::CaptureSummary;

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDto {
    pub job_id: String,
    pub code: String,
    pub message: String,
}

// ---------------------------------------------------------------------------
// Command implementations
// ---------------------------------------------------------------------------

/// Enumerate Core Audio input devices with channel counts, rates and transport.
#[tauri::command]
pub async fn measure_list_inputs() -> Result<Vec<InputDeviceDto>, CommandError> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            list_input_devices()
                .map(|devices| devices.into_iter().map(Into::into).collect())
                .map_err(measure_error)
        })
        .await
        .map_err(|error| CommandError::internal(format!("measurement worker failed: {error}")))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(unsupported())
    }
}

/// UID of the current default output device, used by the setup step.
#[tauri::command]
pub fn measure_default_output() -> Result<DefaultOutputDto, CommandError> {
    #[cfg(target_os = "macos")]
    {
        let uid = default_output_uid().map_err(measure_error)?;
        let output_channels = output_channel_count(&uid).map_err(measure_error)?;
        Ok(DefaultOutputDto {
            uid,
            output_channels,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(unsupported())
    }
}

/// Current microphone TCC authorization status.
#[tauri::command]
pub fn measure_permission_status() -> Result<PermissionDto, CommandError> {
    #[cfg(target_os = "macos")]
    {
        Ok(permission_status().into())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(unsupported())
    }
}

/// Ask macOS for microphone access. Blocks on a worker while the user answers.
#[tauri::command]
pub async fn measure_request_permission() -> Result<PermissionDto, CommandError> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            Ok::<_, CommandError>(request_permission(Duration::from_secs(30)).into())
        })
        .await
        .map_err(|error| CommandError::internal(format!("permission worker failed: {error}")))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(unsupported())
    }
}

/// Play a two-second pink-noise burst and report input RMS, peak and SNR.
#[tauri::command]
pub async fn measure_level_check(
    app: AppHandle,
    request: LevelCheckRequest,
) -> Result<LevelCheckDto, CommandError> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            let _pause = crate::wired_tracking::pause_for_sweep(&app);
            let config = request.into_config()?;
            let hook = build_hook(&app, true)?;
            level_check_with(
                &config,
                SessionOptions::new().with_hook(hook),
                &mut |level| {
                    let _ = app.emit(
                        "measure://level",
                        LevelDto {
                            job_id: "level-check".to_string(),
                            rms_dbfs: level.rms_dbfs,
                            peak_dbfs: level.peak_dbfs,
                            clipped: level.clipped,
                        },
                    );
                },
            )
            .map(Into::into)
            .map_err(measure_error)
        })
        .await
        .map_err(|error| CommandError::internal(format!("level check worker failed: {error}")))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, request);
        Err(unsupported())
    }
}

/// Start an exclusive measurement. Progress arrives as `measure://*` events;
/// the command returns the job id immediately.
#[tauri::command]
pub async fn measure_start(
    app: AppHandle,
    request: StartRequest,
) -> Result<StartResponse, CommandError> {
    #[cfg(target_os = "macos")]
    {
        let keep_processing = request.keep_live_processing;
        if let Some(target) = &request.capture {
            target.validate()?;
        }
        let capture_target = request.capture.clone();
        let mut route = request.output_route.clone();
        let config = request.into_config()?;
        let capture_metadata = crate::capture_store::CaptureMetadata {
            sweep_params: Some(serde_json::json!({
                "startHz": config.sweep_spec.start_hz,
                "endHz": config.sweep_spec.end_hz,
                "durationS": config.sweep_spec.duration_s,
                "fadeS": config.sweep_spec.fade_s,
                "sampleRate": config.sample_rate,
                "levelDbfs": config.level_dbfs,
                "repeats": config.repeats,
            })),
            input_device_id: Some(config.input_uid.clone()),
            output_device_id: Some(config.output_uid.clone()),
            ..Default::default()
        };
        if capture_target
            .as_ref()
            .is_some_and(|target| target.channel() == CaptureChannel::Both)
        {
            let channels = route.get_or_insert_with(|| {
                vec![
                    config.output_channel as u16,
                    (config.output_channel + 1) as u16,
                ]
            });
            if channels.len() != 2 || channels[0] == channels[1] {
                return Err(CommandError::new(
                    "measure.route",
                    "A summed capture requires two distinct output channels",
                ));
            }
        }
        // Wired live locating: the clicks stop for the sweep and restart after it.
        let pause = crate::wired_tracking::pause_for_sweep(&app);
        let hook = build_hook(&app, !keep_processing)?;
        let mut active = ACTIVE_JOB
            .lock()
            .map_err(|_| CommandError::internal("measurement lock poisoned"))?;
        if active.is_some() {
            return Err(CommandError::new(
                "measure.busy",
                "A measurement is already running",
            ));
        }
        let job_id = next_job_id();
        let mut options = SessionOptions::new().with_hook(hook);
        if let Some(channels) = route {
            options = options.with_output_route(OutputRoute::Channels(channels));
        }
        let session = MeasurementSession::start_with(config, options).map_err(measure_error)?;
        *active = Some(ActiveJob {
            id: job_id.clone(),
            control: session.control(),
        });
        drop(active);
        let pump_id = job_id.clone();
        std::thread::Builder::new()
            .name("nf-measure-events".to_string())
            .spawn(move || {
                let _pause = pause;
                pump_events(app, pump_id, session, capture_target, capture_metadata)
            })
            .map_err(|error| {
                clear_active(&job_id);
                CommandError::internal(format!("cannot start measurement event pump: {error}"))
            })?;
        Ok(StartResponse { job_id })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, request);
        Err(unsupported())
    }
}

/// Cancel the running measurement. The worker still restores live audio and
/// emits a terminal `measure://error` with code `measure.cancelled`.
#[tauri::command]
pub fn measure_cancel() -> Result<CancelResponse, CommandError> {
    #[cfg(target_os = "macos")]
    {
        let active = ACTIVE_JOB
            .lock()
            .map_err(|_| CommandError::internal("measurement lock poisoned"))?;
        match active.as_ref() {
            Some(job) => {
                job.control.cancel();
                Ok(CancelResponse { cancelled: true })
            }
            None => Ok(CancelResponse { cancelled: false }),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(CancelResponse { cancelled: false })
    }
}

// ---------------------------------------------------------------------------
// macOS helpers
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn measure_error(error: MeasureError) -> CommandError {
    CommandError::new(error.code(), error.to_string())
}

#[cfg(target_os = "macos")]
fn clear_active(job_id: &str) {
    if let Ok(mut active) = ACTIVE_JOB.lock() {
        if active.as_ref().is_some_and(|job| job.id == job_id) {
            *active = None;
        }
    }
}

#[cfg(target_os = "macos")]
struct DesktopLiveTapHook {
    app: AppHandle,
    settings: nf_eq::GlobalEq,
    was_running: bool,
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
        Ok(())
    }

    fn restore(&self) {
        if !self.was_running {
            return;
        }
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
            control.set_tone(self.settings.clone());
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
    let settings = crate::current_settings(&state)
        .map_err(|message| CommandError::new("internal", message))?;
    Ok(Arc::new(DesktopLiveTapHook {
        app: app.clone(),
        settings,
        was_running: was_running && suspend,
    }))
}

#[cfg(target_os = "macos")]
fn pump_events(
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
fn band_snr_dto(ir: &[f32], sample_rate: u32) -> Option<BandSnrDto> {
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
fn done_payload(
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
fn store_capture(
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
fn capture_store_error(error: CaptureStoreError) -> CommandError {
    CommandError::new(error.code(), error.to_string())
}

#[cfg(target_os = "macos")]
fn warning_dtos(warnings: &[MeasureWarning]) -> Vec<WarningDto> {
    warnings
        .iter()
        .map(|warning| WarningDto {
            code: warning.code().to_string(),
            message: warning.message().to_string(),
        })
        .collect()
}

#[cfg(target_os = "macos")]
impl StartRequest {
    fn into_config(self) -> Result<MeasureConfig, CommandError> {
        let sample_rate = self.sample_rate.unwrap_or(48_000);
        let mut sweep_spec = SweepSpec {
            sample_rate,
            ..SweepSpec::default()
        };
        if let Some(start_hz) = self.start_hz {
            sweep_spec.start_hz = start_hz;
        }
        if let Some(end_hz) = self.end_hz {
            sweep_spec.end_hz = end_hz;
        }
        if let Some(duration_s) = self.duration_s {
            sweep_spec.duration_s = duration_s;
        }
        let config = MeasureConfig {
            output_uid: self.output_uid,
            output_channel: self.output_channel,
            input_uid: self.input_uid,
            input_channel: self.input_channel,
            loopback_channel: self.loopback_channel,
            sample_rate,
            sweep_spec,
            level_dbfs: self.level_dbfs.unwrap_or(-20.0),
            repeats: self.repeats.unwrap_or(1),
            ..MeasureConfig::default()
        };
        config.validate().map_err(measure_error)?;
        Ok(config)
    }
}

#[cfg(target_os = "macos")]
impl LevelCheckRequest {
    fn into_config(self) -> Result<LevelCheckConfig, CommandError> {
        let config = LevelCheckConfig {
            output_uid: self.output_uid,
            output_channel: self.output_channel,
            input_uid: self.input_uid,
            input_channel: self.input_channel,
            sample_rate: self.sample_rate.unwrap_or(48_000),
            level_dbfs: self.level_dbfs.unwrap_or(-20.0),
            burst_s: self.burst_s.unwrap_or(2.0),
        };
        config.validate().map_err(measure_error)?;
        Ok(config)
    }
}

#[cfg(target_os = "macos")]
impl From<InputDevice> for InputDeviceDto {
    fn from(device: InputDevice) -> Self {
        Self {
            uid: device.uid,
            name: device.name,
            input_channels: device.input_channels,
            output_channels: device.output_channels,
            transport: device.transport.as_str().to_string(),
            nominal_sample_rate: device.nominal_sample_rate,
            available_sample_rates: device.available_sample_rates,
            is_default: device.is_default,
        }
    }
}

#[cfg(target_os = "macos")]
impl From<PermissionStatus> for PermissionDto {
    fn from(status: PermissionStatus) -> Self {
        Self {
            status: status.as_str().to_string(),
            authorized: status.is_authorized(),
        }
    }
}

#[cfg(target_os = "macos")]
impl From<LevelCheckResult> for LevelCheckDto {
    fn from(result: LevelCheckResult) -> Self {
        Self {
            rms_dbfs: result.rms_dbfs,
            peak_dbfs: result.peak_dbfs,
            noise_floor_dbfs: result.noise_floor_dbfs,
            snr_db: result.snr_db,
            clipped: result.clipped,
            bands: result.bands,
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn request() -> StartRequest {
        StartRequest {
            output_uid: "out".to_string(),
            output_channel: 1,
            output_route: None,
            input_uid: "in".to_string(),
            input_channel: 0,
            loopback_channel: Some(2),
            sample_rate: None,
            start_hz: Some(30.0),
            end_hz: Some(18_000.0),
            duration_s: Some(2.0),
            level_dbfs: Some(-24.0),
            repeats: Some(2),
            keep_live_processing: false,
            capture: None,
        }
    }

    #[test]
    fn start_request_maps_to_a_valid_measure_config() {
        let config = request().into_config().expect("config");
        assert_eq!(config.sample_rate, 48_000);
        assert_eq!(config.sweep_spec.sample_rate, 48_000);
        assert!((config.sweep_spec.start_hz - 30.0).abs() < 1e-9);
        assert!((config.sweep_spec.duration_s - 2.0).abs() < 1e-9);
        assert_eq!(config.loopback_channel, Some(2));
        assert_eq!(config.repeats, 2);
        assert!((config.level_dbfs + 24.0).abs() < 1e-6);
    }

    #[test]
    fn start_request_rejects_invalid_sweep_and_channels() {
        let mut bad = request();
        bad.duration_s = Some(0.0);
        assert!(bad.into_config().is_err());
        let mut bad = request();
        bad.loopback_channel = Some(0);
        assert!(bad.into_config().is_err());
        let mut bad = request();
        bad.output_uid.clear();
        assert!(bad.into_config().is_err());
    }

    #[test]
    fn level_check_request_maps_to_a_valid_config() {
        let config = LevelCheckRequest {
            output_uid: "out".to_string(),
            output_channel: 0,
            input_uid: "in".to_string(),
            input_channel: 0,
            sample_rate: Some(44_100),
            level_dbfs: Some(-18.0),
            burst_s: Some(2.0),
        }
        .into_config()
        .expect("config");
        assert_eq!(config.sample_rate, 44_100);
        assert!((config.level_dbfs + 18.0).abs() < 1e-6);
    }

    #[test]
    fn band_snr_dto_reports_a_clean_take() {
        let mut ir = vec![0.0_f32; 96_000];
        ir[480] = 1.0;
        let dto = super::band_snr_dto(&ir, 48_000).expect("band snr");
        assert!(dto.passes && !dto.bass_fails);
        assert!(super::band_snr_dto(&ir[..2_000], 48_000).is_none());
    }
}
