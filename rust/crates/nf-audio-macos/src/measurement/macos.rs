//! Core Audio and AVFoundation bindings for the measurement session.
//!
//! Everything device-specific lives here. The rest of the measurement module is
//! platform-neutral and hardware-free so it can be unit tested.

use super::{
    CapturePlan, CaptureSink, InputDevice, MeasureError, MeasurementBackend, PermissionStatus,
    TransportType,
};
use crate::audio_callback::AudioCallbackGuard;
use crate::check_sweep::CHECK;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::Arc;
use std::time::{Duration, Instant};

const UID_MAX: usize = 256;
const NAME_MAX: usize = 256;
const RATE_MAX: usize = 16;
/// Extra time, past the sweep's length, that a measurement may take. Core Audio
/// only stops calling back when a device goes away; it reports nothing.
const FINISH_MARGIN: Duration = Duration::from_secs(5);

#[repr(C)]
#[derive(Clone, Copy)]
struct FfiDeviceInfo {
    uid: [c_char; UID_MAX],
    name: [c_char; NAME_MAX],
    input_channels: u32,
    output_channels: u32,
    transport: u32,
    nominal_sample_rate: f64,
    sample_rates: [f64; RATE_MAX],
    sample_rate_count: u32,
    is_default_input: bool,
}

impl Default for FfiDeviceInfo {
    fn default() -> Self {
        Self {
            uid: [0; UID_MAX],
            name: [0; NAME_MAX],
            input_channels: 0,
            output_channels: 0,
            transport: 255,
            nominal_sample_rate: 0.0,
            sample_rates: [0.0; RATE_MAX],
            sample_rate_count: 0,
            is_default_input: false,
        }
    }
}

#[repr(C)]
struct FfiRequest {
    output_uid: *const c_char,
    input_uid: *const c_char,
    output_channel: u32,
    route_channels: *const u16,
    route_count: u32,
    input_channel: u32,
    loopback_channel: i32,
    sample_rate: f64,
    playback: *const f32,
    total_frames: u32,
    record_channels: u32,
}

unsafe extern "C" {
    fn nf_measure_list_inputs(
        out: *mut FfiDeviceInfo,
        capacity: u32,
        count: *mut u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_measure_default_output_uid(
        out: *mut c_char,
        out_len: usize,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_measure_output_channels(
        uid: *const c_char,
        count: *mut u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_measure_permission_status() -> i32;
    fn nf_measure_request_permission(timeout_ms: i32) -> i32;
    fn nf_measure_start(
        request: *const FfiRequest,
        sink: Option<unsafe extern "C" fn(*mut c_void, *const f32, u32)>,
        sink_ctx: *mut c_void,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_measure_stop();
    fn nf_measure_is_running() -> bool;
    fn nf_measure_overran() -> bool;
}

fn last_error(buffer: &[c_char]) -> String {
    // SAFETY: `buffer` is a local error array that the shim fills with snprintf, so it ends in a
    // NUL. A zeroed array reads as an empty string.
    unsafe {
        CStr::from_ptr(buffer.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

fn c_string(value: &[c_char]) -> String {
    // SAFETY: `value` is a fixed `c_char` array. Each writer copies into the whole array with
    // CFStringGetCString or leaves it zeroed, so a NUL lies inside the array.
    unsafe {
        CStr::from_ptr(value.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

fn transport_from_code(code: u32) -> TransportType {
    match code {
        0 => TransportType::BuiltIn,
        1 => TransportType::Usb,
        2 => TransportType::Bluetooth,
        3 => TransportType::Virtual,
        4 => TransportType::Aggregate,
        5 => TransportType::Hdmi,
        6 => TransportType::DisplayPort,
        7 => TransportType::AirPlay,
        8 => TransportType::Thunderbolt,
        9 => TransportType::FireWire,
        10 => TransportType::Pci,
        _ => TransportType::Unknown,
    }
}

fn permission_from_code(code: i32) -> PermissionStatus {
    match code {
        0 => PermissionStatus::NotDetermined,
        1 => PermissionStatus::Restricted,
        2 => PermissionStatus::Denied,
        3 => PermissionStatus::Authorized,
        _ => PermissionStatus::Unknown,
    }
}

fn input_devices(items: Vec<FfiDeviceInfo>) -> Vec<InputDevice> {
    items
        .into_iter()
        .map(|item| InputDevice {
            uid: c_string(&item.uid),
            name: c_string(&item.name),
            input_channels: item.input_channels,
            output_channels: item.output_channels,
            transport: transport_from_code(item.transport),
            nominal_sample_rate: item.nominal_sample_rate,
            available_sample_rates: item.sample_rates
                [..item.sample_rate_count.min(RATE_MAX as u32) as usize]
                .to_vec(),
            is_default: item.is_default_input,
        })
        .filter(|device| !nf_devices::is_own_device(&device.uid))
        .collect()
}

/// Enumerate every Core Audio device that exposes input channels, except the
/// aggregates Neutrafi makes for itself.
pub fn list_input_devices() -> Result<Vec<InputDevice>, MeasureError> {
    let mut capacity = 16_u32;
    loop {
        let mut items = vec![FfiDeviceInfo::default(); capacity as usize];
        let mut count = 0_u32;
        let mut err = [0_i8; 512];
        // SAFETY: `items` holds `capacity` records and the shim writes at most `capacity` of them.
        // `count` is written on every path; above `capacity` the loop retries with a bigger buffer.
        // `err` is a local array passed with its length.
        let code = unsafe {
            nf_measure_list_inputs(
                items.as_mut_ptr(),
                capacity,
                &mut count,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if code != 0 {
            return Err(MeasureError::CoreAudio(last_error(&err)));
        }
        if count <= capacity {
            items.truncate(count as usize);
            return Ok(input_devices(items));
        }
        capacity = count.saturating_add(8);
    }
}

/// UID of the current default output device.
pub fn default_output_uid() -> Result<String, MeasureError> {
    let mut out = [0_i8; UID_MAX];
    let mut err = [0_i8; 512];
    // SAFETY: `out` is a UID_MAX-byte array passed with its length, and the shim copies within
    // that length. `err` is a local array passed with its length.
    let code = unsafe {
        nf_measure_default_output_uid(out.as_mut_ptr(), out.len(), err.as_mut_ptr(), err.len())
    };
    if code != 0 {
        return Err(MeasureError::CoreAudio(last_error(&err)));
    }
    Ok(c_string(&out))
}

pub fn output_channel_count(uid: &str) -> Result<u32, MeasureError> {
    let uid = CString::new(uid)
        .map_err(|_| MeasureError::InvalidConfig("output UID contains a NUL".into()))?;
    let mut count = 0;
    let mut err = [0_i8; 512];
    // SAFETY: `uid` is a NUL-terminated CString that lives past the call. `count` is a local the
    // shim writes only on success. `err` is a local array passed with its length.
    let code = unsafe {
        nf_measure_output_channels(uid.as_ptr(), &mut count, err.as_mut_ptr(), err.len())
    };
    if code != 0 {
        return Err(MeasureError::CoreAudio(last_error(&err)));
    }
    Ok(count)
}

/// Current microphone TCC status.
pub fn permission_status() -> PermissionStatus {
    // SAFETY: the shim takes no pointers and only reads the microphone authorization status.
    permission_from_code(unsafe { nf_measure_permission_status() })
}

/// Ask macOS for microphone access, blocking up to `timeout`.
pub fn request_permission(timeout: Duration) -> PermissionStatus {
    let timeout_ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: the shim takes no pointers. It waits for macOS's answer for at most `timeout_ms`,
    // which is clamped to i32::MAX above.
    permission_from_code(unsafe { nf_measure_request_permission(timeout_ms) })
}

/// Real Core Audio duplex backend.
pub struct MacMeasurementBackend {
    output_uid: CString,
    input_uid: CString,
    playback: Vec<f32>,
    total_frames: u32,
    duration: Duration,
    sink: Option<Arc<CaptureSink>>,
    running: bool,
}

impl MacMeasurementBackend {
    pub fn new() -> Self {
        Self {
            output_uid: CString::new("").expect("empty CString"),
            input_uid: CString::new("").expect("empty CString"),
            playback: Vec::new(),
            total_frames: 0,
            duration: Duration::ZERO,
            sink: None,
            running: false,
        }
    }
}

impl Default for MacMeasurementBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MeasurementBackend for MacMeasurementBackend {
    fn start(&mut self, plan: &CapturePlan, sink: Arc<CaptureSink>) -> Result<(), MeasureError> {
        self.stop();
        self.output_uid = CString::new(plan.output_uid.as_str())
            .map_err(|_| MeasureError::InvalidConfig("output UID contains a NUL".to_string()))?;
        self.input_uid = CString::new(plan.input_uid.as_str())
            .map_err(|_| MeasureError::InvalidConfig("input UID contains a NUL".to_string()))?;
        self.playback = plan.playback.clone();
        self.total_frames = plan.total_frames as u32;
        self.duration =
            Duration::from_secs_f64(plan.total_frames as f64 / f64::from(plan.sample_rate));
        let loopback = plan
            .loopback_channel
            .map(|channel| channel as i32)
            .unwrap_or(-1);
        let request = FfiRequest {
            output_uid: self.output_uid.as_ptr(),
            input_uid: self.input_uid.as_ptr(),
            output_channel: plan.output_channel,
            route_channels: plan.output_route.channels().as_ptr(),
            route_count: plan.output_route.channels().len() as u32,
            input_channel: plan.input_channel,
            loopback_channel: loopback,
            sample_rate: f64::from(plan.sample_rate),
            playback: self.playback.as_ptr(),
            total_frames: self.total_frames,
            record_channels: plan.record_channels as u32,
        };
        let context = Arc::as_ptr(&sink) as *mut c_void;
        let mut err = [0_i8; 512];
        // SAFETY: `self.playback` is replaced or dropped only after `stop`, which clears the check.
        unsafe { CHECK.offer(&self.playback, plan.output_route.channels()) };
        // SAFETY: `request` is a local whose pointers stay valid for the call. The shim keeps
        // `playback` and the sink context after it returns; `self.playback` is replaced only after
        // stop, and `self.sink` holds the Arc until stop. `route_channels` is read only during the
        // call. `err` is a local array passed with its length.
        let code = unsafe {
            nf_measure_start(
                &request,
                Some(capture_sink_callback),
                context,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if code != 0 {
            self.stop();
            return Err(MeasureError::CoreAudio(last_error(&err)));
        }
        self.sink = Some(sink);
        self.running = true;
        Ok(())
    }

    fn wait(
        &mut self,
        cancel: &super::CancelToken,
        monitor: &mut dyn FnMut(&CaptureSink),
    ) -> Result<(), MeasureError> {
        let Some(sink) = self.sink.clone() else {
            return Err(MeasureError::Backend(
                "measurement backend was not started".to_string(),
            ));
        };
        let deadline = Instant::now() + self.duration + FINISH_MARGIN;
        let mut last_monitor = Instant::now() - Duration::from_secs(1);
        loop {
            if cancel.is_cancelled() {
                self.stop();
                return Err(MeasureError::Cancelled);
            }
            if last_monitor.elapsed() >= Duration::from_millis(25) {
                monitor(&sink);
                last_monitor = Instant::now();
            }
            if sink.frames() >= self.total_frames as usize {
                self.stop();
                return Ok(());
            }
            // SAFETY: the shim takes no pointers and reads an atomic overrun flag.
            if unsafe { nf_measure_overran() } {
                self.stop();
                return Err(MeasureError::RingOverflow);
            }
            // SAFETY: the shim takes no pointers and reads an atomic running flag.
            if !unsafe { nf_measure_is_running() } {
                self.stop();
                return Err(MeasureError::Backend(
                    "Core Audio stopped the measurement capture".to_string(),
                ));
            }
            if Instant::now() > deadline {
                self.stop();
                return Err(MeasureError::Backend(
                    "the measurement did not finish in time; check that the microphone and the output are still connected".to_string(),
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn stop(&mut self) {
        CHECK.clear_after(|| {
            if self.running {
                // SAFETY: nf_measure_stop takes no pointers. It runs only while `running` is set,
                // and `self.sink` and `self.playback` are dropped only after it returns.
                unsafe { nf_measure_stop() };
                self.running = false;
            }
        });
        self.sink = None;
    }
}

impl Drop for MacMeasurementBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

unsafe extern "C" fn capture_sink_callback(ctx: *mut c_void, frames: *const f32, count: u32) {
    if ctx.is_null() || frames.is_null() || count == 0 {
        return;
    }
    // A panic must not unwind into Objective-C. Dropping this block is safe.
    let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        // SAFETY: `ctx` is an `Arc<CaptureSink>` pointer held alive by the backend
        // and the session for the whole capture, and `frames` holds `count` frames.
        let (sink, samples) = unsafe {
            let sink = &*(ctx as *const CaptureSink);
            let channels = sink.channels();
            (
                sink,
                std::slice::from_raw_parts(frames, count as usize * channels),
            )
        };
        sink.push_interleaved(samples);
    }))
    .is_ok();
    if !finished {
        crate::dropouts::note_panic();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        /// `ranges` are `AudioValueRange`s: the lowest and the highest rate.
        fn nf_measure_add_rates(ranges: *const [f64; 2], count: u32, info: *mut FfiDeviceInfo);
    }

    #[test]
    fn a_range_that_does_not_fit_adds_no_rate_past_the_list() {
        let mut info = FfiDeviceInfo::default();
        // 15 rates, then a range with two new ends: only one more fits.
        let mut ranges: Vec<[f64; 2]> = (0..15).map(|n| [8_000.0 + f64::from(n); 2]).collect();
        ranges.push([44_100.0, 48_000.0]);
        // SAFETY: `ranges` is live for its length and `info` has the layout of the shim's record.
        unsafe { nf_measure_add_rates(ranges.as_ptr(), ranges.len() as u32, &mut info) };
        assert_eq!(info.sample_rate_count as usize, RATE_MAX);
        assert_eq!(info.sample_rates[14..], [8_014.0, 44_100.0]);
    }

    #[test]
    fn our_own_aggregate_devices_are_not_offered_as_inputs() {
        let named = |uid: &str| {
            let mut info = FfiDeviceInfo::default();
            for (to, from) in info.uid.iter_mut().zip(uid.bytes()) {
                *to = from as c_char;
            }
            info
        };
        let listed = input_devices(vec![
            named("com.neutrafi.live.21C4B11F"),
            named("BuiltInMicrophoneDevice"),
        ]);
        let uids: Vec<&str> = listed.iter().map(|device| device.uid.as_str()).collect();
        assert_eq!(uids, ["BuiltInMicrophoneDevice"]);
        // The engine names its devices in Objective-C; the filter knows them by this prefix.
        for source in [
            include_str!("../live.m"),
            include_str!("../group.m"),
            include_str!("../measurement.m"),
        ] {
            let own = format!("@\"{}", nf_devices::OWN_DEVICE_UID_PREFIX);
            assert!(source.contains(&own), "an aggregate UID without our prefix");
        }
    }
}
