//! The backend trait and the thin service facade the desktop shell uses.

use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceMute, DeviceVolume, OutputFormat,
    Platform, ProcessAudioCapability,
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

/// One audio backend. Implementations are cheap handles; every method is
/// synchronous and may block briefly on CoreAudio.
pub trait DeviceBackend: Send + Sync {
    fn platform(&self) -> Platform;

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError>;

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError>;

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError>;

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError>;

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError>;

    /// Whether the device holds the level that `volume`, read from `uid`, says.
    /// One that takes a level but never tells it reads as 0.0 until the first
    /// write.
    fn volume_known(&self, _uid: &str, _volume: &DeviceVolume) -> bool {
        true
    }

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError>;

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError>;

    fn set_sample_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError>;

    /// The output format as far as this backend can read it. The default
    /// reports only the channel count, which every backend can list.
    fn output_format(&self, uid: &str) -> Result<OutputFormat, DeviceError> {
        let device = self
            .list_devices()?
            .into_iter()
            .find(|device| device.uid == uid && device.is_output())
            .ok_or_else(|| DeviceError::NotFound(uid.to_string()))?;
        Ok(OutputFormat::unreported(device.output_channels))
    }

    /// Set the buffer size in frames and return the format that results.
    fn set_buffer_frames(&self, _uid: &str, _frames: u32) -> Result<OutputFormat, DeviceError> {
        Err(DeviceError::Unsupported(
            "this backend cannot set the buffer size".to_string(),
        ))
    }

    /// Set the bits per channel the device receives and return the format that results.
    fn set_bit_depth(&self, _uid: &str, _bits: u32) -> Result<OutputFormat, DeviceError> {
        Err(DeviceError::Unsupported(
            "this backend cannot set the bit depth".to_string(),
        ))
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError>;

    fn process_capability(&self) -> ProcessAudioCapability;

    /// The system's own per-app mixer, or `None` when it has none. A backend
    /// returns one only where it really sets each app's level and mute;
    /// elsewhere per-app control, if any, lives outside the backend.
    fn app_mixer(&self) -> Option<&dyn AppMixer> {
        None
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError>;
}

/// Per-app level control in the system's own mixer. [`DeviceBackend::app_mixer`]
/// returns this only where the mixer exists; callers ask for it rather than
/// checking capability flags.
pub trait AppMixer: Send + Sync {
    /// Per-app activity peaks in percent for the live app meter. Empty when
    /// the mixer has no cheap source.
    fn app_activity(&self) -> Result<Vec<(String, u32)>, DeviceError> {
        Ok(Vec::new())
    }

    /// Set one app's level in the system's own mixer, in percent. `app` is an
    /// [`AudioProcess::bundle_id`]; every stream of that app changes.
    fn set_app_level(&self, app: &str, percent: u32) -> Result<(), DeviceError>;

    /// Mute one app in the system's own mixer.
    fn set_app_mute(&self, app: &str, muted: bool) -> Result<(), DeviceError>;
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

#[cfg(test)]
#[path = "service/tests/more.rs"]
mod more;
