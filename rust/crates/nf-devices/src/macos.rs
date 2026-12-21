// macOS Core Audio backend.
//
// The Objective-C shim owns the Core Foundation objects and property calls;
// this file only converts its plain-C records into the crate model.

use crate::service::{DeviceBackend, DeviceMonitor};
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    OutputFormat, Platform, ProcessAudioCapability, Transport,
};
use std::ffi::{c_char, c_void, CStr};
use std::sync::mpsc;

mod format;
mod midi;
mod usb;
pub use usb::probe_report as usb_probe_report;

const UID_MAX: usize = 256;
const NAME_MAX: usize = 256;
const PATH_MAX: usize = 32;
const RATE_MAX: usize = 32;

#[repr(C)]
#[derive(Clone, Copy)]
struct FfiDeviceInfo {
    uid: [c_char; UID_MAX],
    name: [c_char; NAME_MAX],
    transport: u32,
    output_channels: u32,
    input_channels: u32,
    nominal_sample_rate: f64,
    sample_rates: [f64; RATE_MAX],
    sample_rate_count: u32,
    is_default_output: u8,
    is_default_input: u8,
    alive: u8,
    has_volume: u8,
    volume_settable: u8,
    volume: f32,
    volume_path: [c_char; PATH_MAX],
    has_mute: u8,
    mute_settable: u8,
    muted: u8,
}

impl Default for FfiDeviceInfo {
    fn default() -> Self {
        Self {
            uid: [0; UID_MAX],
            name: [0; NAME_MAX],
            transport: 255,
            output_channels: 0,
            input_channels: 0,
            nominal_sample_rate: 0.0,
            sample_rates: [0.0; RATE_MAX],
            sample_rate_count: 0,
            is_default_output: 0,
            is_default_input: 0,
            alive: 0,
            has_volume: 0,
            volume_settable: 0,
            volume: 0.0,
            volume_path: [0; PATH_MAX],
            has_mute: 0,
            mute_settable: 0,
            muted: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FfiProcessInfo {
    pid: i32,
    bundle_id: [c_char; NAME_MAX],
    name: [c_char; NAME_MAX],
    running_output: u8,
    running_input: u8,
    object_id: u32,
}

impl Default for FfiProcessInfo {
    fn default() -> Self {
        Self {
            pid: 0,
            bundle_id: [0; NAME_MAX],
            name: [0; NAME_MAX],
            running_output: 0,
            running_input: 0,
            object_id: 0,
        }
    }
}

unsafe extern "C" {
    fn nf_devices_list(
        out: *mut FfiDeviceInfo,
        capacity: u32,
        count: *mut u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_default_output_uid(
        out: *mut c_char,
        out_len: usize,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_set_default_output(uid: *const c_char, err: *mut c_char, err_len: usize) -> i32;
    fn nf_devices_get_volume(
        uid: *const c_char,
        out_level: *mut f32,
        out_present: *mut u8,
        out_settable: *mut u8,
        out_path: *mut c_char,
        path_len: usize,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_set_volume(
        uid: *const c_char,
        level: f32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_get_mute(
        uid: *const c_char,
        out_muted: *mut u8,
        out_present: *mut u8,
        out_settable: *mut u8,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_set_mute(uid: *const c_char, muted: u8, err: *mut c_char, err_len: usize) -> i32;
    fn nf_devices_set_sample_rate(
        uid: *const c_char,
        rate: f64,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_process_listing_supported() -> bool;
    fn nf_devices_exclusion_supported() -> bool;
    fn nf_devices_list_processes(
        out: *mut FfiProcessInfo,
        capacity: u32,
        count: *mut u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_monitor_start(
        callback: Option<unsafe extern "C" fn(u32, *mut c_void)>,
        context: *mut c_void,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_monitor_stop();
}

fn c_string(value: &[c_char]) -> String {
    // SAFETY: `value` is a fixed `c_char` array that every writer fills with strlcpy
    // or leaves zeroed, so a NUL ends the string inside the array. The text is copied
    // into an owned String before the array is used again.
    unsafe {
        CStr::from_ptr(value.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

fn last_error(buffer: &[c_char]) -> String {
    let text = c_string(buffer);
    if text.is_empty() {
        "Core Audio returned an error".to_string()
    } else {
        text
    }
}

fn mapped_error(code: i32, message: String, uid: Option<&str>) -> DeviceError {
    match code {
        2 => DeviceError::platform_unsupported(message),
        3 => DeviceError::NotFound(uid.unwrap_or_default().to_string()),
        4 => DeviceError::Unsupported(message),
        5 => DeviceError::Invalid(message),
        _ => DeviceError::CoreAudio(message),
    }
}

impl FfiDeviceInfo {
    fn into_device(self) -> AudioDevice {
        let available_sample_rates =
            self.sample_rates[..self.sample_rate_count.min(RATE_MAX as u32) as usize].to_vec();
        let volume = if self.has_volume != 0 {
            Some(DeviceVolume {
                level: self.volume.clamp(0.0, 1.0),
                writable: self.volume_settable != 0,
                path: c_string(&self.volume_path),
            })
        } else {
            None
        };
        let mute = if self.has_mute != 0 {
            Some(DeviceMute {
                muted: self.muted != 0,
                writable: self.mute_settable != 0,
            })
        } else {
            None
        };
        let output_channels = self.output_channels;
        let input_channels = self.input_channels;
        AudioDevice {
            uid: c_string(&self.uid),
            name: c_string(&self.name),
            kind: if output_channels > 0 {
                DeviceKind::Output
            } else {
                DeviceKind::Input
            },
            transport: Transport::from_code(self.transport),
            output_channels,
            input_channels,
            nominal_sample_rate: self.nominal_sample_rate,
            available_sample_rates,
            sample_rate_reason: None,
            is_default_output: self.is_default_output != 0,
            is_default_input: self.is_default_input != 0,
            alive: self.alive != 0,
            volume,
            mute,
        }
    }
}

/// Real CoreAudio backend.
#[derive(Clone, Copy, Debug, Default)]
pub struct MacOsBackend;

impl MacOsBackend {
    pub fn new() -> Self {
        Self
    }

    /// Core Audio devices, with USB hardware levels filled in where the HAL
    /// reports no writable master. A USB read failure keeps the HAL view.
    fn list_devices_inner(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        let mut devices = self.hal_devices()?;
        for device in devices.iter_mut().filter(|device| {
            device.is_output()
                && device.transport == Transport::Usb
                && !device.volume.as_ref().is_some_and(|volume| volume.writable)
        }) {
            if let Ok(Some(volume)) = usb::volume(device) {
                device.volume = Some(volume);
            } else if let Ok(Some(volume)) = midi::known_volume(device) {
                // MIDI step: only for devices in midi_volume::DEVICES; sends nothing.
                device.volume = Some(volume);
            }
        }
        Ok(devices)
    }

    /// The USB output with this UID, if any. Used only after the HAL has no
    /// writable master for it.
    fn usb_output(&self, uid: &str) -> Result<Option<AudioDevice>, DeviceError> {
        Ok(self.hal_devices()?.into_iter().find(|device| {
            device.uid == uid && device.is_output() && device.transport == Transport::Usb
        }))
    }

    fn hal_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        let value = std::ffi::CString::new(uid)
            .map_err(|_| DeviceError::Invalid("device UID contains a NUL".to_string()))?;
        let mut level = 0.0_f32;
        let mut present = 0_u8;
        let mut settable = 0_u8;
        let mut path = [0_i8; PATH_MAX];
        let mut err = [0_i8; 512];
        // SAFETY: `value` is a NUL-terminated CString that lives past the call. The out
        // pointers are locals, and `path` and `err` are local arrays passed with their
        // lengths. The shim writes the outputs only on success and keeps strings NUL-terminated.
        let code = unsafe {
            nf_devices_get_volume(
                value.as_ptr(),
                &mut level,
                &mut present,
                &mut settable,
                path.as_mut_ptr(),
                path.len(),
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if code != 0 {
            return Err(mapped_error(code, last_error(&err), Some(uid)));
        }
        if present == 0 {
            return Ok(None);
        }
        Ok(Some(DeviceVolume {
            level: level.clamp(0.0, 1.0),
            writable: settable != 0,
            path: c_string(&path),
        }))
    }

    fn hal_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        let mut capacity = 32_u32;
        loop {
            let mut items = vec![FfiDeviceInfo::default(); capacity as usize];
            let mut count = 0_u32;
            let mut err = [0_i8; 512];
            // SAFETY: `items` holds `capacity` records and the shim writes at most `capacity` of
            // them. `count` is written on every path; above `capacity` the loop retries with a
            // bigger buffer. `err` is a local array passed with its length.
            let code = unsafe {
                nf_devices_list(
                    items.as_mut_ptr(),
                    capacity,
                    &mut count,
                    err.as_mut_ptr(),
                    err.len(),
                )
            };
            if code != 0 {
                return Err(mapped_error(code, last_error(&err), None));
            }
            if count > capacity {
                capacity = count.saturating_add(8);
                continue;
            }
            items.truncate(count as usize);
            return Ok(items.into_iter().map(FfiDeviceInfo::into_device).collect());
        }
    }
}

impl DeviceBackend for MacOsBackend {
    fn platform(&self) -> Platform {
        Platform::Mac
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        self.list_devices_inner()
    }

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        let mut out = [0_i8; UID_MAX];
        let mut err = [0_i8; 512];
        // SAFETY: `out` is a UID_MAX-byte array passed with its length, so the shim's
        // strlcpy cannot write past it. `err` is a local array passed with its length.
        let code = unsafe {
            nf_devices_default_output_uid(out.as_mut_ptr(), out.len(), err.as_mut_ptr(), err.len())
        };
        if code != 0 {
            return Err(mapped_error(code, last_error(&err), None));
        }
        let uid = c_string(&out);
        Ok(if uid.is_empty() { None } else { Some(uid) })
    }

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        let value = std::ffi::CString::new(uid)
            .map_err(|_| DeviceError::Invalid("device UID contains a NUL".to_string()))?;
        let mut err = [0_i8; 512];
        // SAFETY: `value` is a NUL-terminated CString that lives past the call. The shim only
        // reads the UID, and `err` is a local array passed with its length.
        let code =
            unsafe { nf_devices_set_default_output(value.as_ptr(), err.as_mut_ptr(), err.len()) };
        if code != 0 {
            return Err(mapped_error(code, last_error(&err), Some(uid)));
        }
        Ok(())
    }

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        let hal = self.hal_volume(uid)?;
        if hal.as_ref().is_some_and(|volume| volume.writable) {
            return Ok(hal);
        }
        let Some(device) = self.usb_output(uid)? else {
            return Ok(hal);
        };
        if let Some(volume) = usb::volume(&device)? {
            return Ok(Some(volume));
        }
        // MIDI step: only for devices in midi_volume::DEVICES.
        Ok(midi::volume(&device)?.or(hal))
    }

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        let hal = self.hal_volume(uid)?;
        if !hal.as_ref().is_some_and(|volume| volume.writable) {
            if let Some(device) = self.usb_output(uid)? {
                if let Some(observed) = usb::set_volume(&device, level)? {
                    return Ok(DeviceVolume {
                        level: observed,
                        writable: true,
                        path: "usb".to_string(),
                    });
                }
                // MIDI step: only for devices in midi_volume::DEVICES.
                if let Some(volume) = midi::set_volume(&device, level)? {
                    return Ok(volume);
                }
            }
        }
        let value = std::ffi::CString::new(uid)
            .map_err(|_| DeviceError::Invalid("device UID contains a NUL".to_string()))?;
        let mut err = [0_i8; 512];
        // SAFETY: `value` is a NUL-terminated CString that lives past the call. The shim rejects
        // a level outside 0..=1 (NaN included) before any property write. `err` is passed with
        // its length.
        let code =
            unsafe { nf_devices_set_volume(value.as_ptr(), level, err.as_mut_ptr(), err.len()) };
        if code != 0 {
            return Err(mapped_error(code, last_error(&err), Some(uid)));
        }
        self.get_volume(uid)?
            .ok_or_else(|| DeviceError::Unsupported(format!("`{uid}` exposes no volume control")))
    }

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        let value = std::ffi::CString::new(uid)
            .map_err(|_| DeviceError::Invalid("device UID contains a NUL".to_string()))?;
        let mut muted = 0_u8;
        let mut present = 0_u8;
        let mut settable = 0_u8;
        let mut err = [0_i8; 512];
        // SAFETY: `value` is a NUL-terminated CString that lives past the call. The three output
        // bytes are locals the shim writes only on success. `err` is passed with its length.
        let code = unsafe {
            nf_devices_get_mute(
                value.as_ptr(),
                &mut muted,
                &mut present,
                &mut settable,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if code != 0 {
            return Err(mapped_error(code, last_error(&err), Some(uid)));
        }
        if present == 0 {
            return Ok(None);
        }
        Ok(Some(DeviceMute {
            muted: muted != 0,
            writable: settable != 0,
        }))
    }

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError> {
        let value = std::ffi::CString::new(uid)
            .map_err(|_| DeviceError::Invalid("device UID contains a NUL".to_string()))?;
        let mut err = [0_i8; 512];
        // SAFETY: `value` is a NUL-terminated CString that lives past the call. `muted` is a
        // 0 or 1 byte from a bool. `err` is passed with its length.
        let code = unsafe {
            nf_devices_set_mute(value.as_ptr(), u8::from(muted), err.as_mut_ptr(), err.len())
        };
        if code != 0 {
            return Err(mapped_error(code, last_error(&err), Some(uid)));
        }
        self.get_mute(uid)?
            .ok_or_else(|| DeviceError::Unsupported(format!("`{uid}` exposes no mute control")))
    }

    fn set_sample_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError> {
        let value = std::ffi::CString::new(uid)
            .map_err(|_| DeviceError::Invalid("device UID contains a NUL".to_string()))?;
        let mut err = [0_i8; 512];
        // SAFETY: `value` is a NUL-terminated CString that lives past the call. The shim rejects
        // a rate that is not positive. `err` is passed with its length.
        let code = unsafe {
            nf_devices_set_sample_rate(value.as_ptr(), rate, err.as_mut_ptr(), err.len())
        };
        if code != 0 {
            return Err(mapped_error(code, last_error(&err), Some(uid)));
        }
        self.list_devices_inner()?
            .into_iter()
            .find(|device| device.uid == uid)
            .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
    }

    fn output_format(&self, uid: &str) -> Result<OutputFormat, DeviceError> {
        format::read(uid)
    }

    fn set_buffer_frames(&self, uid: &str, frames: u32) -> Result<OutputFormat, DeviceError> {
        format::set_buffer_frames(uid, frames)?;
        format::read(uid)
    }

    fn set_bit_depth(&self, uid: &str, bits: u32) -> Result<OutputFormat, DeviceError> {
        format::set_bit_depth(uid, bits)?;
        format::read(uid)
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        let mut capacity = 64_u32;
        loop {
            let mut items = vec![FfiProcessInfo::default(); capacity as usize];
            let mut count = 0_u32;
            let mut err = [0_i8; 512];
            // SAFETY: `items` holds `capacity` records and the shim writes at most `capacity` of
            // them. `count` is written on every path; above `capacity` the loop retries with a
            // bigger buffer. `err` is a local array passed with its length.
            let code = unsafe {
                nf_devices_list_processes(
                    items.as_mut_ptr(),
                    capacity,
                    &mut count,
                    err.as_mut_ptr(),
                    err.len(),
                )
            };
            if code != 0 {
                return Err(mapped_error(code, last_error(&err), None));
            }
            if count > capacity {
                capacity = count.saturating_add(8);
                continue;
            }
            items.truncate(count as usize);
            return Ok(items
                .into_iter()
                .map(|item| AudioProcess {
                    pid: item.pid,
                    bundle_id: c_string(&item.bundle_id),
                    name: c_string(&item.name),
                    running_output: item.running_output != 0,
                    running_input: item.running_input != 0,
                    object_id: item.object_id,
                    level: None,
                    muted: None,
                })
                .filter(|process| !process.bundle_id.is_empty())
                .collect());
        }
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        // SAFETY: the shim takes no pointers and returns a bool from an `@available` version
        // check, so the call has no precondition.
        if unsafe { nf_devices_process_listing_supported() } {
            // SAFETY: as above: no pointers, and a version check with no precondition.
            if unsafe { nf_devices_exclusion_supported() } {
                // Per-app taps and exclusions share the macOS 14.4 floor.
                ProcessAudioCapability::per_app(
                    "Each app with its own level gets a private process tap. Levels, mute and auto-ducking apply while system audio runs through Neutrafi.",
                )
            } else {
                ProcessAudioCapability::listing_only(
                    "Process audio objects are listed read-only. Per-app levels, mute, auto-ducking and exclusions need macOS 14.4 or newer.",
                )
            }
        } else {
            ProcessAudioCapability::unsupported(
                "Per-app levels, mute and auto-ducking need macOS 14.4 or newer.",
            )
        }
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        struct MonitorContext {
            sender: mpsc::Sender<DeviceEvent>,
        }

        unsafe extern "C" fn callback(kind: u32, context: *mut c_void) {
            if context.is_null() {
                return;
            }
            let event = match kind {
                1 => DeviceEvent::DefaultOutput,
                2 => DeviceEvent::DefaultInput,
                3 => DeviceEvent::Volume,
                _ => DeviceEvent::Devices,
            };
            // SAFETY: `context` is the live `MonitorContext` leaked by `monitor`.
            let context = unsafe { &*(context as *const MonitorContext) };
            let _ = context.sender.send(event);
        }

        let (sender, receiver) = mpsc::channel();
        let context = Box::into_raw(Box::new(MonitorContext { sender }));
        let context_addr = context as usize;
        let mut err = [0_i8; 512];
        // SAFETY: `context` is the pointer from Box::into_raw above. It stays valid for the rest
        // of the process: the stop closure and the failure path below both leak it, never free
        // it, so a HAL callback still in flight can read it. The shim holds it only while the
        // monitor is registered. `callback` is a plain extern "C" fn. `err` is
        // passed with its length.
        let code = unsafe {
            nf_devices_monitor_start(
                Some(callback),
                context.cast::<c_void>(),
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if code != 0 {
            // SAFETY: `context` is the pointer from Box::into_raw above, and this is its only
            // owner. The shim may have added a HAL listener before it failed, and a callback
            // already in flight can still read the context, so it is leaked, not freed, as in the
            // stop closure below.
            let _ = unsafe { Box::leak(Box::from_raw(context)) };
            return Err(mapped_error(code, last_error(&err), None));
        }
        Ok(DeviceMonitor::new(receiver, move || {
            // SAFETY: DeviceMonitor runs this closure at most once (it is FnOnce), so the context
            // is leaked exactly once. nf_devices_monitor_stop removes the HAL listeners first.
            unsafe {
                nf_devices_monitor_stop();
                // A listener callback may already be in flight on a HAL
                // thread. Leaking the small context is safer than a use-after
                // free; the monitor is started once per process.
                let _ = Box::leak(Box::from_raw(context_addr as *mut MonitorContext));
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_structs_have_stable_plain_c_layout() {
        assert_eq!(std::mem::offset_of!(FfiProcessInfo, bundle_id), 4);
        assert_eq!(std::mem::offset_of!(FfiProcessInfo, name), 4 + NAME_MAX);
        assert_eq!(
            std::mem::offset_of!(FfiProcessInfo, running_output),
            4 + NAME_MAX * 2
        );
        assert_eq!(
            std::mem::offset_of!(FfiProcessInfo, object_id),
            4 + NAME_MAX * 2 + 4
        );
        assert!(std::mem::size_of::<FfiDeviceInfo>() > 0);
    }

    #[test]
    fn macos_backend_lists_devices_without_touching_the_default() {
        let backend = MacOsBackend::new();
        match backend.list_devices() {
            Ok(devices) => {
                eprintln!("CoreAudio reported {} devices", devices.len());
                assert!(devices.iter().all(|device| !device.name.is_empty()));
            }
            Err(error) => {
                // CI and headless sessions may expose no HAL at all. The test
                // must not fail the workspace for a missing audio server.
                eprintln!("skipping device list: {error}");
            }
        }
    }

    fn wait_for_volume_event(receiver: &mpsc::Receiver<DeviceEvent>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match receiver.recv_timeout(left) {
                Ok(DeviceEvent::Volume) => return,
                Ok(_) => {}
                Err(error) => panic!("no volume event from the Core Audio monitor: {error}"),
            }
        }
        panic!("no volume event from the Core Audio monitor");
    }

    #[test]
    #[ignore = "needs the real macOS audio device and changes its mute briefly"]
    fn monitor_reports_volume_changes_from_outside() {
        let backend = MacOsBackend::new();
        let monitor = backend.monitor().expect("monitor");
        let uid = backend
            .default_output_uid()
            .expect("default output")
            .expect("a default output");
        let original = backend
            .get_mute(&uid)
            .expect("read mute")
            .expect("a mute control");
        if !original.writable {
            panic!("the default output mute is not writable");
        }
        backend
            .set_mute(&uid, !original.muted)
            .expect("toggle mute");
        wait_for_volume_event(&monitor.receiver);
        backend
            .set_mute(&uid, original.muted)
            .expect("restore mute");
        wait_for_volume_event(&monitor.receiver);
    }
}
