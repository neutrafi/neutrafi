//! Service and monitor defaults: a backend without a system mixer, the default
//! app-activity list, and the monitor's stop hook running exactly once.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

/// A backend that implements only what it must, so the trait defaults show.
struct Bare;

impl DeviceBackend for Bare {
    fn platform(&self) -> Platform {
        Platform::Linux
    }
    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        Ok(Vec::new())
    }
    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        Ok(None)
    }
    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        Err(DeviceError::NotFound(uid.to_string()))
    }
    fn get_volume(&self, _uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        Ok(None)
    }
    fn set_volume(&self, uid: &str, _level: f32) -> Result<DeviceVolume, DeviceError> {
        Err(DeviceError::Unsupported(format!("`{uid}` is read only")))
    }
    fn get_mute(&self, _uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        Ok(None)
    }
    fn set_mute(&self, uid: &str, _muted: bool) -> Result<DeviceMute, DeviceError> {
        Err(DeviceError::Unsupported(format!("`{uid}` is read only")))
    }
    fn set_sample_rate(&self, uid: &str, _rate: f64) -> Result<AudioDevice, DeviceError> {
        Err(DeviceError::Unsupported(format!("`{uid}` is read only")))
    }
    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        Ok(Vec::new())
    }
    fn process_capability(&self) -> ProcessAudioCapability {
        ProcessAudioCapability::unsupported("bare stub")
    }
    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        Ok(DeviceMonitor::passive(mpsc::channel().1))
    }
}

/// A mixer that only sets levels and mute, so `app_activity` stays default.
struct SilentMixer;

impl AppMixer for SilentMixer {
    fn set_app_level(&self, _app: &str, _percent: u32) -> Result<(), DeviceError> {
        Ok(())
    }
    fn set_app_mute(&self, _app: &str, _muted: bool) -> Result<(), DeviceError> {
        Ok(())
    }
}

#[test]
fn a_backend_that_does_not_override_app_mixer_has_none() {
    let service = DeviceService::new(Box::new(Bare));
    assert!(service.backend().app_mixer().is_none());
    assert_eq!(service.platform(), Platform::Linux);
}

#[test]
fn app_activity_defaults_to_an_empty_list() {
    assert!(matches!(SilentMixer.app_activity(), Ok(list) if list.is_empty()));
}

#[test]
fn passive_monitor_delivers_events_and_drops_quietly() {
    let (sender, receiver) = mpsc::channel();
    let monitor = DeviceMonitor::passive(receiver);
    sender.send(DeviceEvent::DefaultInput).unwrap();
    assert_eq!(monitor.receiver.try_recv(), Ok(DeviceEvent::DefaultInput));
    drop(monitor);
    assert!(sender.send(DeviceEvent::Devices).is_err());
}

#[test]
fn monitor_runs_its_stop_hook_exactly_once_on_drop() {
    let stops = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&stops);
    let (_sender, receiver) = mpsc::channel();
    let monitor = DeviceMonitor::new(receiver, move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(stops.load(Ordering::SeqCst), 0);
    drop(monitor);
    assert_eq!(stops.load(Ordering::SeqCst), 1);
}

#[test]
fn default_format_reports_only_the_channel_count() {
    let mut device = crate::sample_output("out", "Out");
    device.output_channels = 6;
    struct Listed(AudioDevice);
    impl DeviceBackend for Listed {
        fn platform(&self) -> Platform {
            Platform::Linux
        }
        fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
            Ok(vec![self.0.clone()])
        }
        fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
            Ok(None)
        }
        fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
            Err(DeviceError::NotFound(uid.to_string()))
        }
        fn get_volume(&self, _uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
            Ok(None)
        }
        fn set_volume(&self, uid: &str, _level: f32) -> Result<DeviceVolume, DeviceError> {
            Err(DeviceError::NotFound(uid.to_string()))
        }
        fn get_mute(&self, _uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
            Ok(None)
        }
        fn set_mute(&self, uid: &str, _muted: bool) -> Result<DeviceMute, DeviceError> {
            Err(DeviceError::NotFound(uid.to_string()))
        }
        fn set_sample_rate(&self, uid: &str, _rate: f64) -> Result<AudioDevice, DeviceError> {
            Err(DeviceError::NotFound(uid.to_string()))
        }
        fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
            Ok(Vec::new())
        }
        fn process_capability(&self) -> ProcessAudioCapability {
            ProcessAudioCapability::unsupported("stub")
        }
        fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
            Ok(DeviceMonitor::passive(mpsc::channel().1))
        }
    }
    let backend = Listed(device);
    let format = backend.output_format("out").unwrap();
    assert_eq!(format, OutputFormat::unreported(6));
    assert!(backend.output_format("gone").unwrap_err().code() == "devices.not_found");
    let error = backend.set_buffer_frames("out", 256).unwrap_err();
    assert!(error.is_unsupported());
    assert!(backend
        .set_bit_depth("out", 24)
        .unwrap_err()
        .is_unsupported());
}
