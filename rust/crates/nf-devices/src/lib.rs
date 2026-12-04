//! Platform-neutral audio device and per-app audio plumbing.
//!
//! The desktop shell talks to [`service::DeviceService`], never to CoreAudio
//! directly. macOS has a real backend; Windows and Linux return a single
//! actionable Unsupported error so the UI can state the platform limitation
//! instead of silently pretending the control worked.

mod coalesce;
mod fake;
// Only the macOS backend sends MIDI; elsewhere the pure logic is test-only.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod midi_volume;
mod resolve;
mod service;
// Only the macOS backend drives USB controls; elsewhere the pure logic is test-only.
mod types;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod usb_volume;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::usb_probe_report;
#[cfg(not(target_os = "macos"))]
mod stub;

pub use coalesce::{CoalesceSink, Coalescer};
pub use fake::{sample_output, sample_process, sample_process_with_object, FakeBackend};
pub use resolve::{
    resolve_exclusion_objects, resolve_exclusions, ExclusionResolution, ExclusionState,
};
pub use service::{DeviceBackend, DeviceMonitor, DeviceService};
pub use types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    Platform, ProcessAudioCapability, Transport,
};

pub fn platform_backend() -> Box<dyn DeviceBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacOsBackend::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(stub::StubBackend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_service_reports_the_current_platform() {
        let service = DeviceService::default();
        assert_eq!(service.platform(), Platform::current());
    }

    #[test]
    fn process_capability_is_never_optimistic() {
        let service = DeviceService::default();
        let capability = service.backend().process_capability();
        // Per-app gain is only advertised when a real per-process pipeline is
        // wired; today no platform claims it.
        assert!(!capability.per_app_volume);
        assert!(!capability.per_app_mute);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_integration_lists_output_devices_or_skips_cleanly() {
        let service = DeviceService::default();
        match service.backend().list_devices() {
            Ok(devices) => {
                eprintln!(
                    "CoreAudio integration: {} devices, {} outputs",
                    devices.len(),
                    devices.iter().filter(|device| device.is_output()).count()
                );
                for device in devices.iter().filter(|device| device.is_output()) {
                    assert!(!device.uid.is_empty());
                    assert!(device.nominal_sample_rate >= 0.0);
                }
            }
            Err(error) => eprintln!("CoreAudio integration skipped: {error}"),
        }
    }
}
