//! Tauri commands that read and set an output's buffer size and bit depth.
//!
//! The backend decides what each platform allows. The checks here run against
//! the format the device reports first, so every platform gives the same
//! message for a value the device does not offer.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::output_fallback::survey_running;
use nf_devices::OutputFormat;

/// The connected output with this id. Format changes act only on those.
fn connected_output(service: &DeviceService, id: &str) -> Result<AudioDevice, CommandError> {
    let devices = service.backend().list_devices()?;
    let device = output_device(&devices, id).ok_or_else(|| {
        CommandError::new("outputs.device_not_found", "That output is not connected.")
    })?;
    if !device.alive {
        return Err(CommandError::new(
            "outputs.device_missing",
            "That output is disconnected.",
        ));
    }
    Ok(device.clone())
}

pub(crate) fn check_buffer_frames(format: &OutputFormat, frames: u32) -> Result<(), CommandError> {
    match format.buffer_frames_range {
        Some(range) if !(range.min..=range.max).contains(&frames) => Err(CommandError::new(
            "outputs.buffer_invalid",
            format!(
                "This device takes a buffer from {} to {} frames.",
                range.min, range.max
            ),
        )),
        _ => Ok(()),
    }
}

/// On Linux, zero is the system's own choice: Neutrafi removes its setting.
pub(crate) fn check_bit_depth(format: &OutputFormat, bits: u32) -> Result<(), CommandError> {
    let system_default = cfg!(target_os = "linux") && bits == 0;
    if system_default
        || format.available_bit_depths.is_empty()
        || format.available_bit_depths.contains(&bits)
    {
        Ok(())
    } else {
        Err(CommandError::new(
            "outputs.bit_depth_invalid",
            "This device does not offer that bit depth.",
        ))
    }
}

/// `measuring`: another rate, buffer or bit depth would spoil the sweep.
pub(crate) fn refuse_in_a_measurement(measuring: bool) -> Result<(), CommandError> {
    if measuring {
        Err(CommandError::new(
            "outputs.survey_active",
            "Finish or exit the measurement first.",
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn read_format(service: &DeviceService, id: &str) -> Result<OutputFormat, CommandError> {
    let device = connected_output(service, id)?;
    Ok(service.backend().output_format(&device.uid)?)
}

pub(crate) fn set_buffer_frames(
    service: &DeviceService,
    id: &str,
    frames: u32,
    measuring: bool,
) -> Result<OutputFormat, CommandError> {
    refuse_in_a_measurement(measuring)?;
    let device = connected_output(service, id)?;
    check_buffer_frames(&service.backend().output_format(&device.uid)?, frames)?;
    Ok(service.backend().set_buffer_frames(&device.uid, frames)?)
}

pub(crate) fn set_bit_depth(
    service: &DeviceService,
    id: &str,
    bits: u32,
    measuring: bool,
) -> Result<OutputFormat, CommandError> {
    refuse_in_a_measurement(measuring)?;
    let device = connected_output(service, id)?;
    check_bit_depth(&service.backend().output_format(&device.uid)?, bits)?;
    Ok(service.backend().set_bit_depth(&device.uid, bits)?)
}

/// Run one format call on the device worker, off the command thread.
async fn on_worker<F>(work: F) -> Result<OutputFormat, CommandError>
where
    F: FnOnce() -> Result<OutputFormat, CommandError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))?
}

#[tauri::command]
pub async fn outputs_device_format(device_id: String) -> Result<OutputFormat, CommandError> {
    on_worker(move || read_format(service(), &device_id)).await
}

#[tauri::command]
pub async fn outputs_set_buffer_frames(
    app: AppHandle,
    device_id: String,
    frames: u32,
) -> Result<OutputFormat, CommandError> {
    on_worker(move || {
        let format = set_buffer_frames(service(), &device_id, frames, survey_running())?;
        follow_buffer(&app);
        Ok(format)
    })
    .await
}

/// The macOS engines play through a device of their own, which has to take the new size too.
fn follow_buffer(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    group_engine::follow_group_buffer();
    #[cfg(target_os = "macos")]
    if let Ok(live) = app.state::<AppState>().live.lock() {
        if let Some(session) = live.as_ref() {
            session.follow_buffer();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[tauri::command]
pub async fn outputs_set_bit_depth(
    device_id: String,
    bits: u32,
) -> Result<OutputFormat, CommandError> {
    on_worker(move || set_bit_depth(service(), &device_id, bits, survey_running())).await
}
