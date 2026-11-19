//! Windows and Linux stubs. They return a single actionable Unsupported error
//! instead of quietly degrading, matching the cross-platform feature matrix.

use crate::service::{DeviceBackend, DeviceMonitor};
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceMute, DeviceVolume, Platform,
    ProcessAudioCapability,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct StubBackend;

fn unsupported() -> DeviceError {
    let platform = match Platform::current() {
        Platform::Win => "Windows",
        Platform::Linux => "Linux",
        Platform::Mac => "this platform",
    };
    DeviceError::Unsupported(format!(
        "audio device control is macOS-only in this build; {platform} uses its own OS mixer"
    ))
}

impl DeviceBackend for StubBackend {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        Err(unsupported())
    }

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        Err(unsupported())
    }

    fn set_default_output(&self, _uid: &str) -> Result<(), DeviceError> {
        Err(unsupported())
    }

    fn get_volume(&self, _uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        Err(unsupported())
    }

    fn set_volume(&self, _uid: &str, _level: f32) -> Result<DeviceVolume, DeviceError> {
        Err(unsupported())
    }

    fn get_mute(&self, _uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        Err(unsupported())
    }

    fn set_mute(&self, _uid: &str, _muted: bool) -> Result<DeviceMute, DeviceError> {
        Err(unsupported())
    }

    fn set_sample_rate(&self, _uid: &str, _rate: f64) -> Result<AudioDevice, DeviceError> {
        Err(unsupported())
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        Err(unsupported())
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        ProcessAudioCapability::unsupported(unsupported().to_string())
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        Err(unsupported())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_are_explicitly_unsupported() {
        let backend = StubBackend;
        for error in [
            backend.list_devices().unwrap_err(),
            backend.default_output_uid().unwrap_err(),
            backend.list_audio_processes().unwrap_err(),
        ] {
            assert!(error.is_unsupported());
            assert!(error.to_string().contains("macOS-only"));
        }
        assert!(!backend.process_capability().list_processes);
    }
}
