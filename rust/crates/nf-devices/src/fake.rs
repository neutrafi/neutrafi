//! In-memory backend used by unit tests and UI-less command tests.

use crate::coalesce::CoalesceSink;
use crate::service::{AppMixer, DeviceBackend, DeviceMonitor};
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    FrameRange, OutputFormat, Platform, ProcessAudioCapability, Transport,
};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FakeState {
    devices: Vec<AudioDevice>,
    default_output: Option<String>,
    processes: Vec<AudioProcess>,
    monitor_senders: Vec<(u64, Sender<DeviceEvent>)>,
    next_monitor_id: u64,
    formats: HashMap<String, OutputFormat>,
    /// Devices whose level nobody wrote yet, see `volume_known`.
    never_written: HashSet<String>,
}

/// The format a fake device reports until a test sets one: a 256-frame buffer
/// in 16–4096 frames, and 24-bit with 16 and 32 also offered. Writable.
fn default_format(device: &AudioDevice) -> OutputFormat {
    OutputFormat {
        channels: device.output_channels,
        buffer_frames: Some(256),
        buffer_frames_range: Some(FrameRange { min: 16, max: 4096 }),
        buffer_writable: true,
        bit_depth: Some(24),
        available_bit_depths: vec![16, 24, 32],
        bit_depth_writable: true,
        read_only_reason: None,
    }
}

/// Fully in-memory backend. It mirrors the semantics of the CoreAudio backend
/// closely enough to test the command and persistence layers.
#[derive(Clone)]
pub struct FakeBackend {
    state: Arc<Mutex<FakeState>>,
    capability: ProcessAudioCapability,
}

impl Default for FakeBackend {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState::default())),
            capability: ProcessAudioCapability::listing_only("fake backend"),
        }
    }
}

impl FakeBackend {
    pub fn with_devices(devices: Vec<AudioDevice>) -> Self {
        let default_output = devices
            .iter()
            .find(|device| device.is_output() && device.is_default_output)
            .map(|device| device.uid.clone());
        Self {
            state: Arc::new(Mutex::new(FakeState {
                devices,
                default_output,
                ..FakeState::default()
            })),
            capability: ProcessAudioCapability::listing_only("fake backend"),
        }
    }

    pub fn with_process_capability(mut self, capability: ProcessAudioCapability) -> Self {
        self.capability = capability;
        self
    }

    /// Replace the format one device reports, for tests that need a specific
    /// buffer range, bit depths or a read-only format.
    ///
    /// # Panics
    ///
    /// Panics if the fake's state lock was poisoned by an earlier panic.
    pub fn set_format(&self, uid: &str, format: OutputFormat) {
        self.state
            .lock()
            .expect("fake state")
            .formats
            .insert(uid.to_string(), format);
    }

    /// Make one device take levels without telling the one it has.
    ///
    /// # Panics
    ///
    /// Panics if the fake's state lock was poisoned by an earlier panic.
    pub fn hide_level(&self, uid: &str) {
        let mut state = self.state.lock().expect("fake state");
        state.never_written.insert(uid.to_string());
    }

    /// # Panics
    ///
    /// Panics if the fake's state lock was poisoned by an earlier panic.
    pub fn set_processes(&self, processes: Vec<AudioProcess>) {
        self.state.lock().expect("fake state").processes = processes;
    }

    /// # Panics
    ///
    /// Panics if the fake's state lock was poisoned by an earlier panic.
    pub fn add_device(&self, device: AudioDevice) {
        self.state.lock().expect("fake state").devices.push(device);
    }

    /// # Panics
    ///
    /// Panics if the fake's state lock was poisoned by an earlier panic.
    pub fn remove_device(&self, uid: &str) {
        let mut state = self.state.lock().expect("fake state");
        state.devices.retain(|device| device.uid != uid);
    }

    /// Push a device event to every live monitor. Used by tests.
    ///
    /// # Panics
    ///
    /// Panics if the fake's state lock was poisoned by an earlier panic.
    pub fn emit(&self, event: DeviceEvent) {
        let mut state = self.state.lock().expect("fake state");
        state
            .monitor_senders
            .retain(|(_, sender)| sender.send(event).is_ok());
    }

    fn with_state<T>(&self, f: impl FnOnce(&FakeState) -> T) -> T {
        let state = self.state.lock().expect("fake state");
        f(&state)
    }

    fn find(&self, uid: &str) -> Result<AudioDevice, DeviceError> {
        self.with_state(|state| {
            state
                .devices
                .iter()
                .find(|device| device.uid == uid)
                .cloned()
        })
        .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
    }

    fn update<F>(&self, uid: &str, f: F) -> Result<AudioDevice, DeviceError>
    where
        F: FnOnce(&mut AudioDevice) -> Result<(), DeviceError>,
    {
        let mut state = self.state.lock().expect("fake state");
        let device = state
            .devices
            .iter_mut()
            .find(|device| device.uid == uid)
            .ok_or_else(|| DeviceError::NotFound(uid.to_string()))?;
        f(device)?;
        Ok(device.clone())
    }

    fn store_format(&self, uid: &str, format: OutputFormat) {
        self.state
            .lock()
            .expect("fake state")
            .formats
            .insert(uid.to_string(), format);
    }

    fn update_app(&self, app: &str, f: impl Fn(&mut AudioProcess)) -> Result<(), DeviceError> {
        let mut state = self.state.lock().expect("fake state");
        let mut streams = state
            .processes
            .iter_mut()
            .filter(|process| process.bundle_id.eq_ignore_ascii_case(app))
            .peekable();
        if streams.peek().is_none() {
            return Err(DeviceError::AppNotFound(app.to_string()));
        }
        streams.for_each(f);
        Ok(())
    }
}

impl DeviceBackend for FakeBackend {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        Ok(self.with_state(|state| state.devices.clone()))
    }

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        Ok(self.with_state(|state| state.default_output.clone()))
    }

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        let device = self.find(uid)?;
        if !device.is_output() {
            return Err(DeviceError::Unsupported(format!(
                "`{uid}` has no output channels"
            )));
        }
        let mut state = self.state.lock().expect("fake state");
        for entry in &mut state.devices {
            entry.is_default_output = entry.uid == uid;
        }
        state.default_output = Some(uid.to_string());
        Ok(())
    }

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        Ok(self.find(uid)?.volume)
    }

    fn volume_known(&self, uid: &str, _volume: &DeviceVolume) -> bool {
        self.with_state(|state| !state.never_written.contains(uid))
    }

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        if !(0.0..=1.0).contains(&level) || !level.is_finite() {
            return Err(DeviceError::Invalid(format!(
                "volume must be between 0 and 1, got {level}"
            )));
        }
        self.state
            .lock()
            .expect("fake state")
            .never_written
            .remove(uid);
        self.update(uid, |device| match device.volume.as_mut() {
            Some(volume) if volume.writable => {
                volume.level = level;
                Ok(())
            }
            Some(_) => Err(DeviceError::Unsupported(format!(
                "`{uid}` reports volume read-only"
            ))),
            None => Err(DeviceError::Unsupported(format!(
                "`{uid}` exposes no volume control"
            ))),
        })?
        .volume
        .ok_or_else(|| DeviceError::Unsupported(format!("`{uid}` exposes no volume control")))
    }

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        Ok(self.find(uid)?.mute)
    }

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError> {
        self.update(uid, |device| match device.mute.as_mut() {
            Some(mute) if mute.writable => {
                mute.muted = muted;
                Ok(())
            }
            Some(_) => Err(DeviceError::Unsupported(format!(
                "`{uid}` reports mute read-only"
            ))),
            None => Err(DeviceError::Unsupported(format!(
                "`{uid}` exposes no mute control"
            ))),
        })?
        .mute
        .ok_or_else(|| DeviceError::Unsupported(format!("`{uid}` exposes no mute control")))
    }

    fn output_format(&self, uid: &str) -> Result<OutputFormat, DeviceError> {
        let device = self.find(uid)?;
        Ok(self
            .with_state(|state| state.formats.get(uid).cloned())
            .unwrap_or_else(|| default_format(&device)))
    }

    fn set_buffer_frames(&self, uid: &str, frames: u32) -> Result<OutputFormat, DeviceError> {
        let mut format = self.output_format(uid)?;
        if !format.buffer_writable {
            return Err(DeviceError::Unsupported(format!(
                "`{uid}` reports its buffer size read-only"
            )));
        }
        if let Some(range) = format.buffer_frames_range {
            if !(range.min..=range.max).contains(&frames) {
                return Err(DeviceError::Invalid(format!(
                    "buffer size must be {}–{} frames, got {frames}",
                    range.min, range.max
                )));
            }
        }
        format.buffer_frames = Some(frames);
        self.store_format(uid, format.clone());
        Ok(format)
    }

    fn set_bit_depth(&self, uid: &str, bits: u32) -> Result<OutputFormat, DeviceError> {
        let mut format = self.output_format(uid)?;
        if !format.bit_depth_writable {
            return Err(DeviceError::Unsupported(format!(
                "`{uid}` reports its bit depth read-only"
            )));
        }
        if !format.available_bit_depths.contains(&bits) {
            return Err(DeviceError::Unsupported(format!(
                "`{uid}` does not offer {bits}-bit"
            )));
        }
        format.bit_depth = Some(bits);
        self.store_format(uid, format.clone());
        Ok(format)
    }

    fn set_sample_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(DeviceError::Invalid(format!(
                "sample rate must be positive, got {rate}"
            )));
        }
        let device = self.find(uid)?;
        let supported = device
            .available_sample_rates
            .iter()
            .any(|candidate| (candidate - rate).abs() < 0.5);
        if !device.available_sample_rates.is_empty() && !supported {
            return Err(DeviceError::Unsupported(format!(
                "`{uid}` does not offer {rate} Hz"
            )));
        }
        self.update(uid, |device| {
            device.nominal_sample_rate = rate;
            Ok(())
        })
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        Ok(self.with_state(|state| state.processes.clone()))
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        self.capability.clone()
    }

    fn app_mixer(&self) -> Option<&dyn AppMixer> {
        self.capability
            .system_mixer
            .then_some(self as &dyn AppMixer)
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        let (sender, receiver) = mpsc::channel();
        let id = {
            let mut state = self.state.lock().expect("fake state");
            let id = state.next_monitor_id;
            state.next_monitor_id += 1;
            state.monitor_senders.push((id, sender));
            id
        };
        let state = Arc::clone(&self.state);
        Ok(DeviceMonitor::new(receiver, move || {
            if let Ok(mut state) = state.lock() {
                state.monitor_senders.retain(|(entry, _)| *entry != id);
            }
        }))
    }
}

impl AppMixer for FakeBackend {
    fn set_app_level(&self, app: &str, percent: u32) -> Result<(), DeviceError> {
        self.update_app(app, |process| process.level = Some(percent))
    }

    fn set_app_mute(&self, app: &str, muted: bool) -> Result<(), DeviceError> {
        self.update_app(app, |process| process.muted = Some(muted))
    }
}

impl CoalesceSink for FakeBackend {
    fn write(&self, key: &str, value: f32) -> Result<(), DeviceError> {
        self.set_volume(key, value).map(|_| ())
    }
}

/// A concrete stereo USB output useful as a test fixture.
pub fn sample_output(uid: &str, name: &str) -> AudioDevice {
    AudioDevice {
        uid: uid.to_string(),
        name: name.to_string(),
        kind: DeviceKind::Output,
        transport: Transport::Usb,
        output_channels: 2,
        input_channels: 0,
        nominal_sample_rate: 48_000.0,
        available_sample_rates: vec![44_100.0, 48_000.0, 96_000.0],
        sample_rate_reason: None,
        is_default_output: false,
        is_default_input: false,
        alive: true,
        volume: Some(DeviceVolume {
            level: 0.5,
            writable: true,
            path: "hardware".to_string(),
        }),
        mute: Some(DeviceMute {
            muted: false,
            writable: true,
        }),
    }
}

pub fn sample_process(bundle_id: &str, name: &str, pid: i32) -> AudioProcess {
    sample_process_with_object(bundle_id, name, pid, 0)
}

/// A process fixture that carries the HAL process object ID a real tap would
/// exclude.
pub fn sample_process_with_object(
    bundle_id: &str,
    name: &str,
    pid: i32,
    object_id: u32,
) -> AudioProcess {
    AudioProcess {
        pid,
        bundle_id: bundle_id.to_string(),
        name: name.to_string(),
        running_output: true,
        running_input: false,
        object_id,
        level: None,
        muted: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_backend_tracks_default_and_levels() {
        let backend =
            FakeBackend::with_devices(vec![sample_output("a", "A"), sample_output("b", "B")]);
        backend.set_default_output("b").expect("default");
        assert_eq!(backend.default_output_uid().unwrap().as_deref(), Some("b"));
        let device = backend.list_devices().unwrap();
        assert!(!device[0].is_default_output);
        assert!(device[1].is_default_output);

        let volume = backend.set_volume("a", 0.25).unwrap();
        assert!((volume.level - 0.25).abs() < f32::EPSILON);
        assert!(backend.set_volume("a", 2.0).is_err());
    }

    #[test]
    fn fake_monitor_receives_events_and_stops() {
        let backend = FakeBackend::default();
        let monitor = backend.monitor().expect("monitor");
        backend.emit(DeviceEvent::DefaultOutput);
        backend.emit(DeviceEvent::Volume);
        assert_eq!(
            monitor
                .receiver
                .recv_timeout(std::time::Duration::from_secs(1)),
            Ok(DeviceEvent::DefaultOutput)
        );
        assert_eq!(
            monitor
                .receiver
                .recv_timeout(std::time::Duration::from_secs(1)),
            Ok(DeviceEvent::Volume)
        );
        drop(monitor);
        assert!(backend.with_state(|state| state.monitor_senders.is_empty()));
    }

    #[test]
    fn app_level_reaches_every_stream_of_that_app_only() {
        let backend = FakeBackend::default();
        backend.set_processes(vec![
            sample_process("player", "Player", 1),
            sample_process("player", "Player", 2),
            sample_process("browser", "Browser", 3),
        ]);
        backend.set_app_level("Player", 40).unwrap();
        backend.set_app_mute("player", true).unwrap();
        let levels: Vec<_> = backend
            .list_audio_processes()
            .unwrap()
            .into_iter()
            .map(|process| (process.level, process.muted))
            .collect();
        let changed = (Some(40), Some(true));
        assert_eq!(levels, vec![changed, changed, (None, None)]);
        let error = backend.set_app_level("closed", 40).unwrap_err();
        assert_eq!(error.to_string(), "app `closed` is not playing");
        assert_eq!(error.code(), "apps.not_found");
    }

    #[test]
    fn app_mixer_exists_only_with_a_system_mixer() {
        assert!(FakeBackend::default().app_mixer().is_none());
        let taps =
            FakeBackend::default().with_process_capability(ProcessAudioCapability::per_app("taps"));
        assert!(taps.app_mixer().is_none());
        let mixer = FakeBackend::default()
            .with_process_capability(ProcessAudioCapability::system_mixer(150, "mixer"));
        assert!(mixer.app_mixer().is_some());
    }

    #[test]
    fn read_only_devices_report_not_supported() {
        let mut device = sample_output("ro", "Read only");
        device.volume = Some(DeviceVolume {
            level: 0.4,
            writable: false,
            path: "hardware".to_string(),
        });
        let backend = FakeBackend::with_devices(vec![device]);
        let error = backend.set_volume("ro", 0.2).unwrap_err();
        assert!(error.is_unsupported());
        assert!(error.to_string().contains("read-only"));
    }
}

#[cfg(test)]
#[path = "fake/tests/more.rs"]
mod more;

#[cfg(test)]
#[path = "fake/tests/format.rs"]
mod format;
