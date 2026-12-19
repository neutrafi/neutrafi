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
use tauri::AppHandle;

#[cfg(target_os = "macos")]
use std::time::Duration;
#[cfg(target_os = "macos")]
use tauri::Emitter;

#[cfg(target_os = "macos")]
pub(crate) use hook::build_hook;
#[cfg(target_os = "macos")]
use hook::pump_events;
#[cfg(target_os = "macos")]
use job::{clear_active, measure_error, next_job_id, ActiveJob, ACTIVE_JOB};
#[cfg(target_os = "macos")]
use nf_audio_macos::{
    default_output_uid, level_check_with, list_input_devices, output_channel_count,
    permission_status, request_permission, MeasurementSession, OutputRoute, SessionOptions,
};

// The capture store is only written by the macOS measurement path.
#[cfg(target_os = "macos")]
use crate::capture_store::CaptureChannel;
use crate::CommandError;

mod job;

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

mod dto;
pub use dto::*;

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

mod hook;

#[cfg(all(test, target_os = "macos"))]
mod tests;
