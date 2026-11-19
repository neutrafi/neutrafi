//! Minimal live macOS system-audio backend.
//!
//! The Core Audio tap/aggregate/IOProc plumbing lives in a small Objective-C
//! shim (`live.m`) because CATapDescription is an Objective-C class. The
//! realtime DSP remains Rust: the shim calls `StereoProcessor::process` with
//! interleaved stereo scratch buffers. This is intentionally a first vertical
//! slice; the rest of the product plan moves this adapter to objc2.
//!
//! The live tap can exclude a list of applications from capture. Exclusions
//! are persisted by bundle ID; the session resolves them to HAL process object
//! IDs at start and re-resolves them whenever the process list changes (apps
//! launching or quitting) or the saved list is updated. The tap is rebuilt on
//! change, which leaves a short silent gap (tens of milliseconds); if the new
//! description is rejected the engine falls back to an unfiltered tap so
//! processing never stays down.
//!
//! [`measurement`] is the exclusive room-measurement backend: device
//! enumeration, microphone permission, an aggregate-device duplex capture and
//! `nf-room` deconvolution. It is deliberately separate from the live tap.

pub mod measurement;
mod tap;

pub use measurement::{
    default_output_uid, level_check, level_check_with, list_input_devices, output_channel_count,
    permission_status, play_sweep, request_permission, AnalysisSummary, CancelToken, CapturePlan,
    CaptureSink, InputDevice, LevelCheckConfig, LevelCheckResult, LiveTapHook, MeasureConfig,
    MeasureError, MeasureStage, MeasureWarning, MeasurementResult, MeasurementSession, OutputRoute,
    PermissionStatus, PlaybackBackend, PlaybackOptions, PlaybackPlan, SessionControl, SessionEvent,
    SessionOptions, SpectrumPoint, SweepPlaybackConfig, SweepPlaybackResult, TakeResult,
    TransportType, DEFAULT_PLAYBACK_LEVEL_DBFS, DEFAULT_PLAYBACK_PRE_ROLL_S,
};
pub use nf_room::SweepSpec;
pub use tap::{TapDescriptionSpec, MAX_EXCLUDED_PROCESSES};

use std::collections::BTreeSet;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Bundle IDs the live tap should leave out of capture. Updated by the app
/// commands; the running session wakes and rebuilds when this changes.
static EXCLUSIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WATCHER_WAKE: Mutex<Option<Sender<()>>> = Mutex::new(None);

const LIVE_BUNDLE_MAX: usize = 256;
const WATCHER_DEBOUNCE: Duration = Duration::from_millis(120);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveInfo {
    pub sample_rate: f64,
    pub buffer_frames: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FfiLiveProcess {
    object_id: u32,
    pid: i32,
    bundle_id: [c_char; LIVE_BUNDLE_MAX],
}

impl Default for FfiLiveProcess {
    fn default() -> Self {
        Self {
            object_id: 0,
            pid: 0,
            bundle_id: [0; LIVE_BUNDLE_MAX],
        }
    }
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
    fn nf_live_start_excluding(
        objects: *const u32,
        count: u32,
        process: Option<unsafe extern "C" fn(*mut c_void, *const f32, *mut f32, u32)>,
        ctx: *mut c_void,
        info: *mut LiveInfo,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_live_rebuild(
        objects: *const u32,
        count: u32,
        info: *mut LiveInfo,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_live_stop();
    fn nf_live_is_running() -> bool;
    fn nf_live_exclusions_supported() -> bool;
    fn nf_live_tap_description_probe(
        objects: *const u32,
        count: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_live_list_processes(
        out: *mut FfiLiveProcess,
        capacity: u32,
        count: *mut u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_live_process_listener_start(
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        ctx: *mut c_void,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_live_process_listener_stop();
}

/// Snapshot of the saved exclusion list, normalised and sorted.
pub fn excluded_bundles() -> Vec<String> {
    lock(&EXCLUSIONS).clone()
}

/// Replace the saved exclusion list and wake a running session.
pub fn set_excluded_bundles<I>(bundles: I)
where
    I: IntoIterator<Item = String>,
{
    let next: Vec<String> = bundles
        .into_iter()
        .map(|bundle| bundle.trim().to_lowercase())
        .filter(|bundle| !bundle.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let changed = {
        let mut stored = lock(&EXCLUSIONS);
        let changed = *stored != next;
        *stored = next;
        changed
    };
    if changed {
        wake_watcher();
    }
}

/// True when this macOS build can exclude processes from the tap.
pub fn exclusions_supported() -> bool {
    unsafe { nf_live_exclusions_supported() }
}

/// Build (but do not create) the tap description for a set of process objects.
///
/// This is the integration-test probe: it exercises the real
/// `CATapDescription` initializer without asking for TCC and without starting
/// an IOProc.
pub fn probe_tap_description(process_objects: &[u32]) -> Result<(), MacAudioError> {
    let mut err = [0_i8; 512];
    let code = unsafe {
        nf_live_tap_description_probe(
            process_objects.as_ptr(),
            process_objects.len() as u32,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if code == 0 {
        Ok(())
    } else {
        Err(MacAudioError::CoreAudio(last_error(&err)))
    }
}

fn wake_watcher() {
    if let Some(sender) = lock(&WATCHER_WAKE).as_ref() {
        let _ = sender.send(());
    }
}

fn set_watcher_wake(sender: Option<Sender<()>>) {
    *lock(&WATCHER_WAKE) = sender;
}

fn list_processes() -> Result<Vec<FfiLiveProcess>, MacAudioError> {
    let mut capacity = 64_u32;
    loop {
        let mut items = vec![FfiLiveProcess::default(); capacity as usize];
        let mut count = 0_u32;
        let mut err = [0_i8; 512];
        let code = unsafe {
            nf_live_list_processes(
                items.as_mut_ptr(),
                capacity,
                &mut count,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if code != 0 {
            return Err(MacAudioError::CoreAudio(last_error(&err)));
        }
        if count > capacity {
            capacity = count.saturating_add(8);
            continue;
        }
        items.truncate(count as usize);
        return Ok(items);
    }
}

fn resolve_bundles(bundles: &[String]) -> Result<Vec<u32>, MacAudioError> {
    let processes = list_processes()?
        .into_iter()
        .map(|process| (c_string(&process.bundle_id), process.object_id));
    Ok(nf_devices::resolve_exclusion_objects(bundles, processes).objects)
}

fn c_string(value: &[c_char]) -> String {
    unsafe {
        CStr::from_ptr(value.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

pub struct MacAudioSession {
    context: Box<CallbackContext>,
    info: Arc<Mutex<LiveInfo>>,
    stop_flag: Arc<AtomicBool>,
    watcher: Mutex<Option<JoinHandle<()>>>,
    rebuild_lock: Arc<Mutex<()>>,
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

    /// Start with the current saved exclusion list.
    pub fn start(processor: Box<dyn StereoProcessor>) -> Result<Self, MacAudioError> {
        Self::start_with_exclusions(processor, excluded_bundles())
    }

    /// Start and exclude the given bundle IDs from capture. The list is
    /// resolved to live process objects immediately; apps that are not
    /// running are excluded as soon as they appear.
    pub fn start_with_exclusions(
        mut processor: Box<dyn StereoProcessor>,
        bundles: Vec<String>,
    ) -> Result<Self, MacAudioError> {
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

        let supported = exclusions_supported();
        let initial = if supported {
            match resolve_bundles(&bundles) {
                Ok(objects) => objects,
                Err(error) => {
                    // A process-list failure must not stop playback. The
                    // capability flag keeps the UI honest about exclusions.
                    eprintln!("live tap: could not resolve exclusions: {error}");
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };

        processor.prepare(info.sample_rate, 8192);
        let mut context = Box::new(CallbackContext { processor });
        let ctx = (&mut *context) as *mut CallbackContext as *mut c_void;
        let mut actual = LiveInfo::default();
        let mut err = [0_i8; 512];
        let mut applied = initial;
        let mut started = unsafe {
            nf_live_start_excluding(
                applied.as_ptr(),
                applied.len() as u32,
                Some(callback),
                ctx,
                &mut actual,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if started != 0 && !applied.is_empty() {
            // An exclusion description the HAL rejects must not cost the user
            // all system audio. Start unfiltered and let the watcher retry.
            eprintln!(
                "live tap: could not apply exclusions ({}); starting unfiltered",
                last_error(&err)
            );
            err = [0_i8; 512];
            started = unsafe {
                nf_live_start_excluding(
                    std::ptr::null(),
                    0,
                    Some(callback),
                    ctx,
                    &mut actual,
                    err.as_mut_ptr(),
                    err.len(),
                )
            };
            if started == 0 {
                applied = Vec::new();
            }
        }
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

        let info = Arc::new(Mutex::new(actual));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let rebuild_lock = Arc::new(Mutex::new(()));

        let watcher = if supported {
            let (sender, receiver) = mpsc::channel();
            set_watcher_wake(Some(sender.clone()));
            // Reconcile once: a settings change may have raced the start.
            let _ = sender.send(());
            let listener_ctx = Box::into_raw(Box::new(sender));
            let mut listener_err = [0_i8; 512];
            let listener = unsafe {
                nf_live_process_listener_start(
                    Some(process_list_changed),
                    listener_ctx as *mut c_void,
                    listener_err.as_mut_ptr(),
                    listener_err.len(),
                )
            };
            if listener != 0 {
                eprintln!(
                    "live tap: process-list listener unavailable: {}",
                    last_error(&listener_err)
                );
            }
            Some(spawn_watcher(
                receiver,
                Arc::clone(&stop_flag),
                Arc::clone(&rebuild_lock),
                Arc::clone(&info),
                applied,
            ))
        } else {
            set_watcher_wake(None);
            None
        };

        Ok(Self {
            context,
            info,
            stop_flag,
            watcher: Mutex::new(watcher),
            rebuild_lock,
        })
    }

    pub fn info(&self) -> LiveInfo {
        *lock(&self.info)
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        wake_watcher();
        if let Some(handle) = lock(&self.watcher).take() {
            let _ = handle.join();
        }
        unsafe { nf_live_process_listener_stop() };
        {
            // Wait for an in-flight rebuild before tearing the pipeline down.
            let _guard = lock(&self.rebuild_lock);
            unsafe { nf_live_stop() };
        }
        set_watcher_wake(None);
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

unsafe extern "C" fn process_list_changed(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let sender = &*(ctx as *const Sender<()>);
    let _ = sender.send(());
}

fn spawn_watcher(
    receiver: mpsc::Receiver<()>,
    stop: Arc<AtomicBool>,
    rebuild_lock: Arc<Mutex<()>>,
    info: Arc<Mutex<LiveInfo>>,
    initial: Vec<u32>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("nf-tap-exclusions".to_string())
        .spawn(move || {
            let mut last = initial;
            loop {
                match receiver.recv_timeout(Duration::from_millis(500)) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                // Launching a DAW creates several process objects in a burst.
                thread::sleep(WATCHER_DEBOUNCE);
                while receiver.try_recv().is_ok() {}
                if stop.load(Ordering::SeqCst) {
                    break;
                }

                let bundles = excluded_bundles();
                let objects = match resolve_bundles(&bundles) {
                    Ok(objects) => objects,
                    Err(error) => {
                        eprintln!("live tap: could not re-resolve exclusions: {error}");
                        continue;
                    }
                };
                if objects == last {
                    continue;
                }

                let _guard = lock(&rebuild_lock);
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let mut actual = LiveInfo::default();
                let mut err = [0_i8; 512];
                let code = unsafe {
                    nf_live_rebuild(
                        objects.as_ptr(),
                        objects.len() as u32,
                        &mut actual,
                        err.as_mut_ptr(),
                        err.len(),
                    )
                };
                if code == 0 {
                    *lock(&info) = actual;
                    last = objects;
                } else if code == 1 {
                    // The tap restarted without the exclusion list so audio
                    // keeps flowing. Do not record the set as applied; the
                    // next process/list change retries it.
                    *lock(&info) = actual;
                    last = Vec::new();
                    eprintln!("live tap: rebuild fell back to an unfiltered tap");
                } else {
                    eprintln!("live tap: exclusion rebuild failed: {}", last_error(&err));
                }
            }
        })
        .expect("spawn tap exclusion watcher")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_list_is_normalised_and_sorted() {
        set_excluded_bundles(vec![
            "  COM.Cockos.REAPER ".to_string(),
            String::new(),
            "com.ableton.live".to_string(),
            "com.cockos.reaper".to_string(),
        ]);
        assert_eq!(
            excluded_bundles(),
            vec!["com.ableton.live", "com.cockos.reaper"]
        );
        set_excluded_bundles(Vec::<String>::new());
        assert!(excluded_bundles().is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn tap_description_accepts_excluded_process_objects_without_starting_a_tap() {
        if !exclusions_supported() {
            eprintln!("skipping: process taps need macOS 14.4");
            return;
        }
        probe_tap_description(&[1, 2, 3]).expect("tap description probe");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn process_listing_and_exclusion_capability_agree() {
        assert_eq!(
            exclusions_supported(),
            nf_devices::platform_backend()
                .process_capability()
                .exclusions
        );
    }
}
