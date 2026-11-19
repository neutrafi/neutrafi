//! Minimal live macOS system-audio backend.
//!
//! The Core Audio tap/aggregate/IOProc plumbing lives in a small Objective-C
//! shim (`live.m`) because CATapDescription is an Objective-C class. The
//! realtime DSP remains Rust: the shim calls `StereoProcessor::process` with
//! interleaved stereo scratch buffers. This is intentionally a first vertical
//! slice; the rest of the product plan moves this adapter to objc2.
//!
//! [`measurement`] is the exclusive room-measurement backend: device
//! enumeration, microphone permission, an aggregate-device duplex capture and
//! `nf-room` deconvolution. It is deliberately separate from the live tap.

pub mod measurement;

pub use measurement::{
    default_output_uid, level_check, level_check_with, list_input_devices, permission_status,
    request_permission, AnalysisSummary, CancelToken, CapturePlan, CaptureSink, InputDevice,
    LevelCheckConfig, LevelCheckResult, LiveTapHook, MeasureConfig, MeasureError, MeasureStage,
    MeasureWarning, MeasurementResult, MeasurementSession, PermissionStatus, SessionControl,
    SessionEvent, SessionOptions, SpectrumPoint, TakeResult, TransportType,
};
pub use nf_room::SweepSpec;

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};

static ACTIVE: AtomicBool = AtomicBool::new(false);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveInfo {
    pub sample_rate: f64,
    pub buffer_frames: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum MacAudioError {
    #[error("Core Audio: {0}")]
    CoreAudio(String),
    #[error("already running")]
    AlreadyRunning,
    #[error("not running")]
    NotRunning,
}

/// Realtime stereo processor. `process` is called on the Core Audio IOProc
/// thread; it must not allocate, lock, log, or panic.
pub trait StereoProcessor: Send {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        let _ = (sample_rate, max_frames);
    }
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize);
}

struct CallbackContext {
    processor: Box<dyn StereoProcessor>,
}

unsafe extern "C" {
    fn nf_live_probe(info: *mut LiveInfo, err: *mut c_char, err_len: usize) -> i32;
    fn nf_live_start(
        process: Option<unsafe extern "C" fn(*mut c_void, *const f32, *mut f32, u32)>,
        ctx: *mut c_void,
        info: *mut LiveInfo,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_live_stop();
    fn nf_live_is_running() -> bool;
}

pub struct MacAudioSession {
    context: Box<CallbackContext>,
    info: LiveInfo,
}

impl MacAudioSession {
    /// Probe the current default output format without starting the tap.
    ///
    /// The desktop shell uses this to compile the correction bank at the
    /// session's real sample rate before callbacks begin.
    pub fn probe() -> Result<LiveInfo, MacAudioError> {
        let mut info = LiveInfo::default();
        let mut err = [0_i8; 512];
        let status = unsafe { nf_live_probe(&mut info, err.as_mut_ptr(), err.len()) };
        if status == 0 {
            Ok(info)
        } else {
            Err(MacAudioError::CoreAudio(last_error(&err)))
        }
    }

    pub fn start(mut processor: Box<dyn StereoProcessor>) -> Result<Self, MacAudioError> {
        if ACTIVE.swap(true, Ordering::SeqCst) {
            return Err(MacAudioError::AlreadyRunning);
        }

        let mut info = LiveInfo::default();
        let mut err = [0_i8; 512];
        let probe = unsafe { nf_live_probe(&mut info, err.as_mut_ptr(), err.len()) };
        if probe != 0 {
            ACTIVE.store(false, Ordering::SeqCst);
            return Err(MacAudioError::CoreAudio(last_error(&err)));
        }
        if info.sample_rate <= 0.0 || info.buffer_frames == 0 {
            ACTIVE.store(false, Ordering::SeqCst);
            return Err(MacAudioError::CoreAudio(
                "invalid output format".to_string(),
            ));
        }

        processor.prepare(info.sample_rate, 8192);
        let mut context = Box::new(CallbackContext { processor });
        let ctx = (&mut *context) as *mut CallbackContext as *mut c_void;
        let mut actual = LiveInfo::default();
        let mut err = [0_i8; 512];
        let started = unsafe {
            nf_live_start(
                Some(callback),
                ctx,
                &mut actual,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if started != 0 {
            ACTIVE.store(false, Ordering::SeqCst);
            return Err(MacAudioError::CoreAudio(last_error(&err)));
        }
        if (actual.sample_rate - info.sample_rate).abs() > 0.5 {
            unsafe { nf_live_stop() };
            ACTIVE.store(false, Ordering::SeqCst);
            return Err(MacAudioError::CoreAudio(
                "aggregate rate changed".to_string(),
            ));
        }

        Ok(Self {
            context,
            info: actual,
        })
    }

    pub fn info(&self) -> LiveInfo {
        self.info
    }

    pub fn stop(&self) {
        unsafe { nf_live_stop() };
        ACTIVE.store(false, Ordering::SeqCst);
    }

    pub fn is_running(&self) -> bool {
        unsafe { nf_live_is_running() }
    }
}

impl Drop for MacAudioSession {
    fn drop(&mut self) {
        let _ = &self.context;
        self.stop();
    }
}

fn last_error(buffer: &[i8]) -> String {
    unsafe {
        CStr::from_ptr(buffer.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

unsafe extern "C" fn callback(ctx: *mut c_void, input: *const f32, output: *mut f32, frames: u32) {
    if ctx.is_null() || input.is_null() || output.is_null() || frames == 0 {
        return;
    }
    let context = &mut *(ctx as *mut CallbackContext);
    let count = frames as usize * 2;
    let input = std::slice::from_raw_parts(input, count);
    let output = std::slice::from_raw_parts_mut(output, count);
    context.processor.process(input, output, frames as usize);
}
