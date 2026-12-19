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
//! Per-application level, mute and auto-ducking ([`set_app_controls`]): each
//! app with its own level gets a private stereo tap in the same aggregate and
//! is excluded from the main tap; the callback sums every app pair into the
//! DSP input at that app's live gain ([`app_mix`]). Levels, mute and ducking
//! are live atomic publications; only a change to the set of tapped apps
//! rebuilds. A rejected app-tap layout falls back to exclusions only, then to
//! an unfiltered tap.
//!
//! [`measurement`] is the exclusive room-measurement backend: device
//! enumeration, microphone permission, an aggregate-device duplex capture and
//! `nf-room` deconvolution. It is deliberately separate from the live tap.

#![cfg(target_os = "macos")]

pub mod app_mix;
mod app_taps;
mod audio_callback;
mod dropouts;
mod group;
pub mod measurement;
mod tap;

pub use app_mix::MAX_APP_TAPS;
pub use app_taps::{AppControls, AppLevel};
pub use audio_callback::in_audio_callback;
pub use dropouts::{snapshot as dropout_snapshot, DropoutCounts};
pub use group::{group_playing, GroupDestination, GroupError, GroupSession};
pub use measurement::{
    default_output_uid, level_check, level_check_with, list_input_devices, output_channel_count,
    permission_status, play_noise_burst, play_sweep, request_permission, start_live_input,
    AnalysisSummary, CancelToken, CapturePlan, CaptureSink, InputDevice, LevelCheckConfig,
    LevelCheckResult, LiveInput, LiveInputConfig, LiveInputSink, LiveTapHook, MeasureConfig,
    MeasureError, MeasureStage, MeasureWarning, MeasurementResult, MeasurementSession,
    NoiseBurstConfig, OutputRoute, PermissionStatus, PlaybackBackend, PlaybackOptions,
    PlaybackPlan, SessionControl, SessionEvent, SessionOptions, SpectrumPoint, SweepPlaybackConfig,
    SweepPlaybackResult, TakeResult, TransportType, DEFAULT_PLAYBACK_LEVEL_DBFS,
    DEFAULT_PLAYBACK_PRE_ROLL_S,
};
pub use nf_room::SweepSpec;
pub use tap::{TapDescriptionSpec, MAX_EXCLUDED_PROCESSES};

use app_mix::{pass_main_only, AppMixShared, AppMixer, AudioBufferList, InputStream};
use app_taps::TapPlan;
use audio_callback::AudioCallbackGuard;

use std::collections::BTreeSet;
use std::ffi::{c_char, c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// True while the running session wanted app taps but runs without them.
static APP_TAPS_DEGRADED: AtomicBool = AtomicBool::new(false);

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
    #[error("an output group is playing; stop it in Outputs before starting system audio")]
    GroupPlaying,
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
    mixer: AppMixer,
    /// Set when a callback panicked. Audio then passes through uncorrected
    /// until the session is rebuilt.
    faulted: AtomicBool,
}

/// Runs one audio callback body behind a panic guard. Returns false when the
/// engine is faulted or the body panicked; the caller then passes audio
/// through. The normal path is one relaxed load and a call: no allocation.
fn run_guarded(faulted: &AtomicBool, body: impl FnOnce()) -> bool {
    if faulted.load(Ordering::Relaxed) {
        return false;
    }
    let finished = catch_unwind(AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        body()
    }))
    .is_ok();
    if !finished {
        dropouts::note_panic();
        faulted.store(true, Ordering::Relaxed);
    }
    finished
}

/// Uncorrected pass-through: copy the input, or silence when there is none.
fn pass_through(input: Option<&[f32]>, output: &mut [f32]) {
    match input {
        Some(input) => output.copy_from_slice(input),
        None => output.fill(0.0),
    }
}

/// Test-only panic injection, so the guard is exercised without a production
/// hook. Compiled out of every other build.
#[cfg(test)]
mod fail_point {
    use std::cell::Cell;

    thread_local! {
        static ARMED: Cell<bool> = const { Cell::new(false) };
    }

    /// Make the next audio callback on this thread panic.
    pub(crate) fn arm() {
        ARMED.with(|armed| armed.set(true));
    }

    /// Panic once if armed.
    pub(crate) fn hit() {
        if ARMED.with(|armed| armed.replace(false)) {
            panic!("injected callback panic");
        }
    }
}

#[cfg(test)]
mod callback_tests;

#[cfg(test)]
mod test_alloc;

type LayoutFn = unsafe extern "C" fn(*const InputStream, u32, u32, u32, f64) -> i32;
type MixFn = unsafe extern "C" fn(*mut c_void, *const AudioBufferList, *mut f32, u32) -> u32;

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
    fn nf_live_set_app_taps(
        objects: *const u32,
        lengths: *const u32,
        count: u32,
        layout: Option<LayoutFn>,
        mix: Option<MixFn>,
    );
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

/// Replace the per-app levels and ducking settings. Gains, mute and ducking
/// reach a running session immediately; a change to the set of apps that
/// want their own tap wakes the session to rebuild.
pub fn set_app_controls(controls: AppControls) {
    if app_taps::store_controls(controls) {
        wake_watcher();
    }
}

/// Peaks per tapped app since the last call; empty when no app taps run.
/// Control side only: the IOProc publishes peaks with atomics.
pub fn take_app_peaks() -> Vec<(String, f32)> {
    app_taps::take_peaks()
}

/// True while the live session wanted per-app taps but the HAL rejected them,
/// so those apps play through the main tap without their level or mute.
pub fn app_taps_degraded() -> bool {
    APP_TAPS_DEGRADED.load(Ordering::Relaxed)
}

fn note_applied(wanted: &TapPlan, applied: &TapPlan) {
    APP_TAPS_DEGRADED.store(applied.apps != wanted.apps, Ordering::Relaxed);
}

/// True when this macOS build can exclude processes from the tap.
pub fn exclusions_supported() -> bool {
    // SAFETY: the shim takes no pointers and returns a bool from an `@available` check
    // (macOS 14.4), so there is no precondition.
    unsafe { nf_live_exclusions_supported() }
}

/// Build (but do not create) the tap description for a set of process objects.
///
/// This is the integration-test probe: it exercises the real
/// `CATapDescription` initializer without asking for TCC and without starting
/// an IOProc.
pub fn probe_tap_description(process_objects: &[u32]) -> Result<(), MacAudioError> {
    let mut err = [0_i8; 512];
    // SAFETY: the shim copies `process_objects` into its own array, reading `len` entries
    // while it builds the description. `err` is a 512-byte local that the shim NUL-terminates.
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
        // SAFETY: `items` holds `capacity` records and the shim writes at most `capacity` of them,
        // with `count` set on every path. A count above `capacity` makes the loop retry with a
        // bigger buffer. `err` is a 512-byte local.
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

/// Resolve the exclusions and the apps that want their own tap.
fn current_plan(excluded: &[String]) -> Result<TapPlan, MacAudioError> {
    let processes: Vec<(String, u32)> = list_processes()?
        .into_iter()
        .map(|process| (c_string(&process.bundle_id), process.object_id))
        .collect();
    Ok(app_taps::plan_taps(
        excluded,
        &app_taps::wanted_bundles(),
        &processes,
    ))
}

/// Process objects for the excluded bundles, for group playback's tap.
fn resolve_bundles(bundles: &[String]) -> Result<Vec<u32>, MacAudioError> {
    let processes = list_processes()?
        .into_iter()
        .map(|process| (c_string(&process.bundle_id), process.object_id));
    Ok(nf_devices::resolve_exclusion_objects(bundles, processes).objects)
}

/// Hand the plan's app taps to the shim for the next pipeline.
fn stage(plan: &TapPlan) {
    app_taps::set_tapped(plan.bundles());
    let objects: Vec<u32> = plan
        .apps
        .iter()
        .flat_map(|(_, ids)| ids.iter().copied())
        .collect();
    let lengths: Vec<u32> = plan.apps.iter().map(|(_, ids)| ids.len() as u32).collect();
    // SAFETY: `objects` and `lengths` are live Vecs for the call. The shim copies them into its
    // own arrays and checks `count` against its app-tap limit. `objects.len()` is the sum of
    // `lengths` by construction in this function, and the layout and mix callbacks are 'static fns.
    unsafe {
        nf_live_set_app_taps(
            objects.as_ptr(),
            lengths.as_ptr(),
            lengths.len() as u32,
            Some(app_taps::publish_layout),
            Some(mix_callback),
        )
    };
}

fn c_string(value: &[c_char]) -> String {
    // SAFETY: `value` is the fixed `bundle_id` array of a record the shim zeroed and filled with
    // strlcpy, so a NUL terminates the string inside the array.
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
        // SAFETY: `info` is a local LiveInfo with the same repr(C) layout as the shim's record, and
        // the shim writes it only on success. `err` is a 512-byte local.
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
    /// running are excluded as soon as they appear. Apps with their own level
    /// get their own tap the same way.
    pub fn start_with_exclusions(
        mut processor: Box<dyn StereoProcessor>,
        bundles: Vec<String>,
    ) -> Result<Self, MacAudioError> {
        if ACTIVE.swap(true, Ordering::SeqCst) {
            // Group playback shares this flag: one engine owns the tap at a time.
            return Err(if group_playing() {
                MacAudioError::GroupPlaying
            } else {
                MacAudioError::AlreadyRunning
            });
        }

        let mut info = LiveInfo::default();
        let mut err = [0_i8; 512];
        // SAFETY: as in `probe`: `info` is a local with the shim's layout, written only on success,
        // and `err` is a 512-byte local.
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
        let plan = if supported {
            match current_plan(&bundles) {
                Ok(plan) => plan,
                Err(error) => {
                    // A process-list failure must not stop playback. The
                    // capability flag keeps the UI honest about exclusions.
                    tracing::warn!("live tap: could not resolve exclusions: {error}");
                    TapPlan::default()
                }
            }
        } else {
            TapPlan::default()
        };

        processor.prepare(info.sample_rate, 8192);
        let mut context = Box::new(CallbackContext {
            processor,
            mixer: AppMixer::new(),
            faulted: AtomicBool::new(false),
        });
        let ctx = (&mut *context as *mut CallbackContext).cast::<c_void>();
        let mut actual = LiveInfo::default();
        let mut err = [0_i8; 512];
        let mut applied = None;
        // A description or app-tap layout the HAL rejects must not cost the
        // user all system audio: drop the app taps, then the exclusions, and
        // let the watcher retry.
        for candidate in plan.fallbacks() {
            stage(&candidate);
            let objects = candidate.main_exclusions();
            err = [0_i8; 512];
            // SAFETY: `objects` is the candidate's exclusion list and lives for the call. `ctx`
            // points into `context`, which the session owns: it is dropped only after nf_live_stop
            // has run, or after a failed start, which the shim cleans up itself. `actual` and `err`
            // are locals.
            let started = unsafe {
                nf_live_start_excluding(
                    objects.as_ptr(),
                    objects.len() as u32,
                    Some(callback),
                    ctx,
                    &mut actual,
                    err.as_mut_ptr(),
                    err.len(),
                )
            };
            if started == 0 {
                applied = Some(candidate);
                break;
            }
            tracing::warn!(
                "live tap: could not start with {} exclusions and {} app taps ({}); retrying with less",
                candidate.excluded.len(),
                candidate.apps.len(),
                last_error(&err)
            );
        }
        let Some(applied) = applied else {
            stage(&TapPlan::default());
            ACTIVE.store(false, Ordering::SeqCst);
            return Err(MacAudioError::CoreAudio(last_error(&err)));
        };
        note_applied(&plan, &applied);
        if (actual.sample_rate - info.sample_rate).abs() > 0.5 {
            // SAFETY: nf_live_stop takes no pointers and tears the IOProc down before it returns.
            // Only after that does this function drop `context`, which the IOProc used.
            unsafe { nf_live_stop() };
            stage(&TapPlan::default());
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
            // SAFETY: `listener_ctx` is the Box leaked just above. It is never freed, so the HAL
            // callback keeps a valid pointer even after stop. `listener_err` is a 512-byte local,
            // and `process_list_changed` matches the shim's callback type.
            let listener = unsafe {
                nf_live_process_listener_start(
                    Some(process_list_changed),
                    listener_ctx.cast::<c_void>(),
                    listener_err.as_mut_ptr(),
                    listener_err.len(),
                )
            };
            if listener != 0 {
                tracing::warn!(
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
        // SAFETY: the shim takes no pointers. Removing the listener stops new calls, and the
        // context it held is the leaked sender, which is never freed, so a call already in flight
        // is safe.
        unsafe { nf_live_process_listener_stop() };
        {
            // Wait for an in-flight rebuild before tearing the pipeline down.
            let _guard = lock(&self.rebuild_lock);
            // SAFETY: nf_live_stop takes no pointers. The watcher was joined above and rebuild_lock
            // is held, so no rebuild runs at the same time. The IOProc stops here before `context`
            // drops.
            unsafe { nf_live_stop() };
        }
        stage(&TapPlan::default());
        note_applied(&TapPlan::default(), &TapPlan::default());
        set_watcher_wake(None);
        ACTIVE.store(false, Ordering::SeqCst);
    }

    pub fn is_running(&self) -> bool {
        // SAFETY: the shim takes no pointers and only reads its own running flag. The answer can be
        // stale by the time it is used, so callers must not rely on it for memory safety.
        unsafe { nf_live_is_running() }
    }

    /// True once a callback panicked. Audio has passed through uncorrected
    /// since then; start a new session to correct again.
    pub fn faulted(&self) -> bool {
        self.context.faulted.load(Ordering::Relaxed)
    }
}

impl Drop for MacAudioSession {
    fn drop(&mut self) {
        let _ = &self.context;
        self.stop();
    }
}

fn last_error(buffer: &[i8]) -> String {
    // SAFETY: `buffer` is a 512-byte local error array that the shim writes with snprintf, so it
    // always ends in a NUL. A zeroed array reads as an empty string.
    unsafe {
        CStr::from_ptr(buffer.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

/// Realtime: correct `input` into `output`. A panic or an earlier fault passes
/// `input` through unchanged. Panics never leave this function.
unsafe extern "C" fn callback(ctx: *mut c_void, input: *const f32, output: *mut f32, frames: u32) {
    if ctx.is_null() || output.is_null() || frames == 0 {
        return;
    }
    // SAFETY: the context and `frames * 2` samples of each buffer are valid for
    // this callback, as the HAL guarantees; a null `input` is handled below.
    unsafe {
        let context = &mut *ctx.cast::<CallbackContext>();
        let count = frames as usize * 2;
        let input = (!input.is_null()).then(|| std::slice::from_raw_parts(input, count));
        let output = std::slice::from_raw_parts_mut(output, count);
        let finished = run_guarded(&context.faulted, || {
            #[cfg(test)]
            fail_point::hit();
            if let Some(input) = input {
                context.processor.process(input, output, frames as usize);
            }
        });
        if !finished {
            pass_through(input, output);
        }
    }
}

/// Realtime: sum the main tap and every app pair into `mixed`. After a fault,
/// only the main tap is copied, so the next stage still gets audio.
unsafe extern "C" fn mix_callback(
    ctx: *mut c_void,
    input: *const AudioBufferList,
    mixed: *mut f32,
    max_frames: u32,
) -> u32 {
    if ctx.is_null() || input.is_null() || mixed.is_null() || max_frames == 0 {
        return 0;
    }
    // SAFETY: the context, the input list and `max_frames * 2` samples of
    // `mixed` are valid for this callback, as the HAL guarantees.
    unsafe {
        let context = &mut *ctx.cast::<CallbackContext>();
        let mixed = std::slice::from_raw_parts_mut(mixed, max_frames as usize * 2);
        mix_block(context, &app_taps::SHARED, input, mixed)
    }
}

/// The mix callback's body, with the shared layout passed in so tests can
/// use their own.
///
/// # Safety
/// `input` must be the IOProc's valid input `AudioBufferList`.
unsafe fn mix_block(
    context: &mut CallbackContext,
    shared: &AppMixShared,
    input: *const AudioBufferList,
    mixed: &mut [f32],
) -> u32 {
    let mut frames = 0;
    let finished = run_guarded(&context.faulted, || {
        #[cfg(test)]
        fail_point::hit();
        // SAFETY: the caller guarantees `input` is the IOProc's valid list.
        frames = unsafe { context.mixer.mix_list(shared, input, mixed) };
    });
    if finished {
        frames as u32
    } else {
        // SAFETY: as above.
        unsafe { pass_main_only(shared, input, mixed) as u32 }
    }
}

unsafe extern "C" fn process_list_changed(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // A panic must not unwind into Core Audio. Dropping the wake-up is safe:
    // the watcher also wakes on its own timer.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        // SAFETY: `ctx` is the `Sender` leaked by `Box::into_raw` when the
        // listener started; that allocation is never freed, so the pointer stays valid.
        let sender = unsafe { &*ctx.cast::<Sender<()>>() };
        let _ = sender.send(());
    }));
}

fn spawn_watcher(
    receiver: mpsc::Receiver<()>,
    stop: Arc<AtomicBool>,
    rebuild_lock: Arc<Mutex<()>>,
    info: Arc<Mutex<LiveInfo>>,
    initial: TapPlan,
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

                let plan = match current_plan(&excluded_bundles()) {
                    Ok(plan) => plan,
                    Err(error) => {
                        tracing::warn!("live tap: could not re-resolve exclusions: {error}");
                        continue;
                    }
                };
                if plan == last {
                    continue;
                }

                let _guard = lock(&rebuild_lock);
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                for candidate in plan.fallbacks() {
                    stage(&candidate);
                    let objects = candidate.main_exclusions();
                    let mut actual = LiveInfo::default();
                    let mut err = [0_i8; 512];
                    // SAFETY: `objects` is alive for the call and `actual` and `err` are locals
                    // with the lengths passed. The watcher holds rebuild_lock, so no stop or other
                    // rebuild runs at the same time. With no IOProc running, the shim returns an
                    // error instead of touching state.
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
                        last = candidate;
                        break;
                    } else if code == 1 {
                        // The tap restarted unfiltered and without app taps,
                        // so audio keeps flowing. Try a smaller plan; if none
                        // applies, the next process/list change retries.
                        *lock(&info) = actual;
                        stage(&TapPlan::default());
                        last = TapPlan::default();
                        tracing::warn!("live tap: rebuild fell back to an unfiltered tap");
                    } else {
                        stage(&TapPlan::default());
                        tracing::warn!("live tap: exclusion rebuild failed: {}", last_error(&err));
                        break;
                    }
                }
                note_applied(&plan, &last);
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
