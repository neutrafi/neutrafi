//! The backend trait and the thin service facade the desktop shell uses.

use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceMute, DeviceVolume, Platform,
    ProcessAudioCapability,
};
use std::sync::mpsc::Receiver;

/// A live device-change subscription. Holding the monitor keeps the platform
/// listeners alive; dropping it removes them.
pub struct DeviceMonitor {
    pub receiver: Receiver<DeviceEvent>,
    stop: Option<Box<dyn FnOnce() + Send + 'static>>,
}

impl DeviceMonitor {
    pub fn new(receiver: Receiver<DeviceEvent>, stop: impl FnOnce() + Send + 'static) -> Self {
        Self {
            receiver,
            stop: Some(Box::new(stop)),
        }
    }

    /// A subscription with no platform cleanup, used by the fake backend.
    pub fn passive(receiver: Receiver<DeviceEvent>) -> Self {
        Self::new(receiver, || {})
    }
}

impl Drop for DeviceMonitor {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

const NO_APP_MIXER: &str = "this system has no per-app mixer of its own";

/// One audio backend. Implementations are cheap handles; every method is
/// synchronous and may block briefly on CoreAudio.
pub trait DeviceBackend: Send + Sync {
    fn platform(&self) -> Platform;

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError>;

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError>;

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError>;

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError>;

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError>;

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError>;

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError>;

    fn set_sample_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError>;

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError>;

    /// Per-app activity peaks in percent for the live app meter. Empty when
    /// the platform has no cheap source.
    fn app_activity(&self) -> Result<Vec<(String, u32)>, DeviceError> {
        Ok(Vec::new())
    }

    fn process_capability(&self) -> ProcessAudioCapability;

    /// Set one app's level in the system's own mixer, in percent. `app` is an
    /// [`AudioProcess::bundle_id`]; every stream of that app changes.
    fn set_app_level(&self, _app: &str, _percent: u32) -> Result<(), DeviceError> {
        Err(DeviceError::Unsupported(NO_APP_MIXER.to_string()))
    }

    /// Mute one app in the system's own mixer.
    fn set_app_mute(&self, _app: &str, _muted: bool) -> Result<(), DeviceError> {
        Err(DeviceError::Unsupported(NO_APP_MIXER.to_string()))
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError>;
}

/// Concrete service used by the Tauri command layer. Boxed so the platform
/// choice happens once and command state stays non-generic.
pub struct DeviceService {
    backend: Box<dyn DeviceBackend>,
}

impl DeviceService {
    pub fn new(backend: Box<dyn DeviceBackend>) -> Self {
        Self { backend }
    }

    pub fn platform(&self) -> Platform {
        self.backend.platform()
    }

    pub fn backend(&self) -> &dyn DeviceBackend {
        self.backend.as_ref()
    }
}

impl Default for DeviceService {
    fn default() -> Self {
        Self::new(crate::platform_backend())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;

    #[test]
    fn service_forwards_to_the_backend() {
        let backend = FakeBackend::default();
        let service = DeviceService::new(Box::new(backend));
        assert_eq!(service.platform(), Platform::current());
        assert!(service.backend().list_devices().is_ok());
    }
}
