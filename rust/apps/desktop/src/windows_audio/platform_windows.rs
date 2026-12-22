//! The real Windows platform calls of the live session: MMDevice output,
//! effect setup status, the lock file with no write sharing, and audio activity.

use super::model::{OutputInfo, SetupState};
use super::platform::{HeldLock, LockAttempt, Platform};
use nf_audio_windows::native::{paths, WindowsHost};
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Shared error number for a file held without the sharing this open needs.
const SHARING_VIOLATION: i32 = 32;

pub struct WindowsPlatform;

pub static PLATFORM: WindowsPlatform = WindowsPlatform;

struct WindowsLock {
    _file: File,
}
impl HeldLock for WindowsLock {}

fn effect_paths() -> Result<nf_audio_windows::EffectPaths, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let install_dir = exe
        .parent()
        .ok_or_else(|| "the program path has no folder".to_string())?;
    Ok(paths(install_dir, env!("CARGO_PKG_VERSION")))
}

impl Platform for WindowsPlatform {
    fn data_dir(&self) -> Result<PathBuf, String> {
        effect_paths().map(|paths| paths.data_dir)
    }

    fn default_output(&self) -> Result<Option<OutputInfo>, String> {
        let backend = nf_devices::platform_backend();
        let uid = backend
            .default_output_uid()
            .map_err(|error| error.to_string())?;
        let Some(uid) = uid else {
            return Ok(None);
        };
        let devices = backend.list_devices().map_err(|error| error.to_string())?;
        let Some(device) = devices
            .into_iter()
            .find(|device| device.uid.eq_ignore_ascii_case(&uid))
        else {
            return Ok(None);
        };
        Ok(Some(OutputInfo {
            id: uid,
            name: device.name,
            sample_rate_hz: device.nominal_sample_rate.round() as u32,
            channels: device.output_channels,
        }))
    }

    fn setup_state(&self, output: &OutputInfo) -> Result<SetupState, String> {
        let paths = effect_paths()?;
        let report =
            nf_audio_windows::status(&WindowsHost, &paths).map_err(|error| error.to_string())?;
        let set_up = report
            .outputs
            .iter()
            .find(|entry| entry.id.eq_ignore_ascii_case(&output.id))
            .is_some_and(|entry| entry.set_up);
        if set_up {
            return Ok(SetupState::SetUp);
        }
        let any_set_up = report.outputs.iter().any(|entry| entry.set_up);
        if any_set_up || paths.registered_dll().exists() {
            Ok(SetupState::NotSetUp {
                output_id: output.id.clone(),
                output_name: output.name.clone(),
            })
        } else {
            Ok(SetupState::NotInstalled {
                output_id: output.id.clone(),
                output_name: output.name.clone(),
            })
        }
    }

    fn set_up_outputs(&self) -> Result<Vec<String>, String> {
        let report = nf_audio_windows::status(&WindowsHost, &effect_paths()?)
            .map_err(|error| error.to_string())?;
        let set_up = report.outputs.into_iter().filter(|output| output.set_up);
        Ok(set_up.map(|output| output.id).collect())
    }

    fn try_lock(&self, path: &Path) -> LockAttempt {
        let opened = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(path);
        match opened {
            Ok(file) => LockAttempt::Acquired(Box::new(WindowsLock { _file: file })),
            Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => LockAttempt::Busy,
            Err(error) => LockAttempt::Failed(error.to_string()),
        }
    }

    fn audio_activity(&self, output_id: &str) -> bool {
        nf_devices::output_playing(output_id).unwrap_or(false)
    }

    fn enhancements_off(&self, output_id: &str) -> bool {
        nf_audio_windows::enhancements_off(&WindowsHost, output_id).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn platform_is_available() {
        let _ = super::super::platform::system();
    }
}
