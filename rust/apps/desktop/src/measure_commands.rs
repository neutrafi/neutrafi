//! Tauri surface for the exclusive measurement session.
//!
//! The command layer owns no DSP and no device state of its own. It validates
//! the UI request, builds the live-tap hook, starts an `nf-measure`
//! [`MeasurementSession`] on a worker, and forwards its event stream as
//! `measure://progress`, `measure://level`, `measure://done` and
//! `measure://error`. Recorded audio never crosses IPC: when the request names
//! a survey position/channel, the extracted IR goes into the desktop capture
//! store and only a small handle plus metrics cross the bridge.

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use nf_measure::{
    default_output_uid, level_check_with, list_input_devices, output_channel_count,
    permission_status, request_permission, MeasureConfig, MeasurementSession, OutputRoute,
    SessionOptions,
};
use std::time::Duration;
use tauri::Emitter;

use crate::capture_store::CaptureChannel;
use crate::CommandError;

use hook::pump_events;
pub(crate) use hook::{build_hook, check_output};
pub(crate) use job::LevelJob;
#[cfg(test)]
pub(crate) use job::TEST_TURN;
use job::{measure_error, ACTIVE_JOB};
pub(crate) use rates::{restore_rates_on_exit, RatesInUse};

mod job;

/// Whether a room measurement is recording (the tray asks before quitting).
pub(crate) fn measuring() -> bool {
    ACTIVE_JOB.lock().is_ok_and(|job| job.is_some())
}

mod dto;
pub use dto::*;

/// Enumerate input devices with channel counts, rates and transport.
#[tauri::command]
pub async fn measure_list_inputs() -> Result<Vec<InputDeviceDto>, CommandError> {
    tauri::async_runtime::spawn_blocking(|| {
        list_input_devices()
            .map(|devices| devices.into_iter().map(Into::into).collect())
            .map_err(measure_error)
    })
    .await
    .map_err(|error| CommandError::internal(format!("measurement worker failed: {error}")))?
}

/// UID of the current default output device, used by the setup step.
#[tauri::command]
pub fn measure_default_output() -> Result<DefaultOutputDto, CommandError> {
    let uid = default_output_uid().map_err(measure_error)?;
    let output_channels = output_channel_count(&uid).map_err(measure_error)?;
    // The name is only for messages: a failed device list leaves it out.
    let name = nf_devices::platform_backend()
        .list_devices()
        .ok()
        .and_then(|devices| devices.into_iter().find(|device| device.uid == uid))
        .map(|device| device.name);
    Ok(DefaultOutputDto {
        uid,
        output_channels,
        name,
    })
}

/// Current microphone authorization status.
#[tauri::command]
pub fn measure_permission_status() -> Result<PermissionDto, CommandError> {
    Ok(permission_status().into())
}

/// Ask the system for microphone access. Blocks on a worker while the user answers.
#[tauri::command]
pub async fn measure_request_permission() -> Result<PermissionDto, CommandError> {
    tauri::async_runtime::spawn_blocking(|| {
        Ok::<_, CommandError>(request_permission(Duration::from_secs(30)).into())
    })
    .await
    .map_err(|error| CommandError::internal(format!("permission worker failed: {error}")))?
}

/// Play a two-second pink-noise burst and report input RMS, peak and SNR.
#[tauri::command]
pub async fn measure_level_check(
    app: AppHandle,
    request: LevelCheckRequest,
) -> Result<LevelCheckDto, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = request.into_config()?;
        let job = LevelJob::begin()?;
        let _pause = crate::wired_tracking::pause_for_sweep(&app, config.level_dbfs);
        let hook = build_hook(&app, None)?;
        level_check_with(
            &config,
            SessionOptions::new().with_hook(hook),
            &job.cancel,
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

/// Start an exclusive measurement. Progress arrives as `measure://*` events;
/// the command returns the job id immediately.
#[tauri::command]
pub async fn measure_start(
    app: AppHandle,
    request: StartRequest,
) -> Result<StartResponse, CommandError> {
    // Stopping live audio waits for a start under way.
    tauri::async_runtime::spawn_blocking(move || start_job(app, request))
        .await
        .map_err(|error| CommandError::internal(format!("measurement worker failed: {error}")))?
}

fn start_job(app: AppHandle, request: StartRequest) -> Result<StartResponse, CommandError> {
    let keep_processing = request.keep_live_processing;
    if let Some(target) = &request.capture {
        target.validate()?;
    }
    let capture_target = request.capture.clone();
    let mut route = request.output_route.clone();
    let mut config = request.into_config()?;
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
    if keep_processing {
        config.output_uid = check_output(config.output_uid);
    }
    let sample_rate = f64::from(config.sample_rate);
    let level_dbfs = config.level_dbfs;
    let (job, session, pause) = begin_session(config, || {
        // Wired live locating: the clicks stop for the sweep and restart after it.
        let pause = crate::wired_tracking::pause_for_sweep(&app, level_dbfs);
        let hook = build_hook(&app, keep_processing.then_some(sample_rate))?;
        let mut options = SessionOptions::new().with_hook(hook);
        if let Some(channels) = route {
            options = options.with_output_route(OutputRoute::Channels(channels));
        }
        Ok((options, pause))
    })?;
    let job_id = job.id.clone();
    std::thread::Builder::new()
        .name("nf-measure-events".to_string())
        .spawn(move || {
            pump_events(app, job, session, capture_target, capture_metadata, pause);
        })
        .map_err(|error| {
            CommandError::internal(format!("cannot start measurement event pump: {error}"))
        })?;
    Ok(StartResponse { job_id })
}

/// Start a sweep as the active job. The job exists before `prepare`, which can
/// take a moment to stop the clicks, so [`measure_cancel`] stops it even then.
fn begin_session<P>(
    config: MeasureConfig,
    prepare: impl FnOnce() -> Result<(SessionOptions, P), CommandError>,
) -> Result<(LevelJob, MeasurementSession, P), CommandError> {
    let job = LevelJob::begin()?;
    let (options, prepared) = prepare()?;
    let options = options.with_cancel(job.cancel.clone());
    let session = MeasurementSession::start_with(config, options).map_err(measure_error)?;
    Ok((job, session, prepared))
}

/// Cancel the running measurement or level check. The worker still restores
/// live audio. A measurement then emits a terminal `measure://error` with code
/// `measure.cancelled`; a level check returns that error.
#[tauri::command(async)]
pub fn measure_cancel() -> Result<CancelResponse, CommandError> {
    let active = ACTIVE_JOB
        .lock()
        .map_err(|_| CommandError::internal("measurement lock poisoned"))?;
    match active.as_ref() {
        Some(job) => {
            job.cancel.cancel();
            Ok(CancelResponse { cancelled: true })
        }
        None => Ok(CancelResponse { cancelled: false }),
    }
}

/// The survey or hardware check is over: the devices get back the sample rates
/// a sweep changed.
#[tauri::command]
pub async fn measure_release_devices() -> Result<(), CommandError> {
    tauri::async_runtime::spawn_blocking(rates::measuring_over)
        .await
        .map_err(|error| CommandError::internal(format!("measurement worker failed: {error}")))
}

// ---------------------------------------------------------------------------
// Measurement helpers
// ---------------------------------------------------------------------------

mod hook;
mod rates;

#[cfg(test)]
mod tests;
