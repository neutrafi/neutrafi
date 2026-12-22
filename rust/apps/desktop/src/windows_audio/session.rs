//! The Windows live session: one output, one settings file, one held lock and
//! one state-file watcher. Platform-neutral; the Windows calls sit behind
//! [`Platform`] so the whole flow is tested on Linux.

use super::model::{classify, Inputs, LiveState, OutputInfo, SetupState};
use super::platform::{self, HeldLock, Platform};
use super::store::{read_state_file, settings_bytes, OutputPaths};
use super::writer::{self, Notify, WriterStatus};
use nf_audio_windows::state::{EffectState, CORRECTED_RATES};
use nf_live::LiveParams;
use notify::{Event, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long sound may play without any effect report before `NotLoaded` shows.
pub const ACTIVITY_GRACE: Duration = Duration::from_secs(2);
/// How often the session checks whether sound plays while the effect is silent.
const ACTIVITY_TICK: Duration = Duration::from_millis(250);

struct Core {
    active: bool,
    output: Option<OutputInfo>,
    setup: SetupState,
    effect: Option<EffectState>,
    state_error: Option<String>,
    not_loaded: bool,
    activity_since: Option<Instant>,
    state_path: Option<PathBuf>,
}

impl Core {
    fn new() -> Self {
        Self {
            active: false,
            output: None,
            setup: SetupState::NoOutput,
            effect: None,
            state_error: None,
            not_loaded: false,
            activity_since: None,
            state_path: None,
        }
    }
}

struct Shared {
    core: Mutex<Core>,
    writer: Arc<Mutex<WriterStatus>>,
    platform: Arc<dyn Platform>,
    notify: Notify,
    activity_grace: Duration,
}

impl Shared {
    fn lock_core(&self) -> MutexGuard<'_, Core> {
        self.core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn writer_error(&self) -> Option<String> {
        self.writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .error()
    }

    fn state(&self) -> LiveState {
        let core = self.lock_core();
        let writer_error = self.writer_error();
        classify(Inputs {
            active: core.active,
            output: core.output.as_ref(),
            setup: &core.setup,
            effect: core.effect.as_ref(),
            state_error: core.state_error.as_deref(),
            writer_error: writer_error.as_deref(),
            not_loaded: core.not_loaded,
        })
    }

    fn notify_changed(&self) {
        (self.notify)();
    }
}

/// A running Windows live session. Dropping it releases the lock and stops
/// the writer and watcher.
pub struct WindowsLiveSession {
    shared: Arc<Shared>,
    lock: Mutex<Option<Box<dyn HeldLock>>>,
    watcher: Mutex<Option<StateWatcher>>,
    stopped: AtomicBool,
}

/// The status the UI and CLI read from a running or idle session.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveInfo {
    pub sample_rate: f64,
    pub buffer_frames: u32,
    pub state: LiveState,
}

impl WindowsLiveSession {
    /// Reads what a session would use without changing anything.
    pub fn probe() -> Result<LiveInfo, String> {
        Self::probe_on(platform::system())
    }

    pub(crate) fn probe_on(platform: &dyn Platform) -> Result<LiveInfo, String> {
        let Some(output) = platform.default_output()? else {
            return Err(LiveState::NoOutput.message());
        };
        let setup = platform.setup_state(&output)?;
        let state = classify(Inputs {
            active: false,
            output: Some(&output),
            setup: &setup,
            effect: None,
            state_error: None,
            writer_error: None,
            not_loaded: false,
        });
        if !setup.is_set_up() {
            return Err(state.message());
        }
        // A rate the effect passes through still starts: the session then says so.
        let sample_rate = if CORRECTED_RATES.contains(&output.sample_rate_hz) {
            output.sample_rate_hz
        } else {
            48_000
        };
        Ok(LiveInfo {
            sample_rate: f64::from(sample_rate),
            buffer_frames: 0,
            state: LiveState::Stopped,
        })
    }

    /// Starts the session with the system platform and the current settings.
    pub(crate) fn start(params: LiveParams, notify: Notify) -> Result<Self, String> {
        Self::start_on(platform::system_arc(), params, notify, ACTIVITY_GRACE)
    }

    pub(crate) fn start_on(
        platform: Arc<dyn Platform>,
        params: LiveParams,
        notify: Notify,
        activity_grace: Duration,
    ) -> Result<Self, String> {
        let data_dir = platform.data_dir()?;
        let Some(output) = platform.default_output()? else {
            return Err(LiveState::NoOutput.message());
        };
        let setup = platform.setup_state(&output)?;
        if !setup.is_set_up() {
            let state = classify(Inputs {
                active: false,
                output: Some(&output),
                setup: &setup,
                effect: None,
                state_error: None,
                writer_error: None,
                not_loaded: false,
            });
            return Err(state.message());
        }
        let paths = OutputPaths::new(&data_dir, &output.id)?;
        let bytes = settings_bytes(&params)?;
        platform.write_file(&paths.settings, &bytes)?;
        let lock = platform::acquire_lock(platform.as_ref(), &paths.lock)
            .map_err(|error| format!("Could not start live correction: {}", error.message()))?;
        let writer_status = Arc::new(Mutex::new(WriterStatus::default()));
        writer::start(
            paths.clone(),
            params,
            Some(bytes),
            Arc::clone(&writer_status),
            Arc::clone(&notify),
        );
        let shared = Arc::new(Shared {
            core: Mutex::new(Core {
                active: true,
                output: Some(output),
                setup,
                state_path: Some(paths.state.clone()),
                ..Core::new()
            }),
            writer: writer_status,
            platform,
            notify,
            activity_grace,
        });
        reload_state(&shared);
        let state_dir = paths
            .state_dir()
            .ok_or_else(|| "the effect state path has no folder".to_string())?
            .to_path_buf();
        let watcher = match StateWatcher::start(state_dir, Arc::clone(&shared)) {
            Ok(watcher) => watcher,
            Err(error) => {
                writer::stop();
                drop(lock);
                return Err(error);
            }
        };
        Ok(Self {
            shared,
            lock: Mutex::new(Some(lock)),
            watcher: Mutex::new(Some(watcher)),
            stopped: AtomicBool::new(false),
        })
    }

    /// The idle state to show before a session starts.
    pub(crate) fn idle_state() -> LiveState {
        Self::idle_state_on(platform::system())
    }

    pub(crate) fn idle_state_on(platform: &dyn Platform) -> LiveState {
        let Some(output) = platform.default_output().ok().flatten() else {
            return LiveState::NoOutput;
        };
        let setup = platform
            .setup_state(&output)
            .unwrap_or(SetupState::NoOutput);
        classify(Inputs {
            active: false,
            output: Some(&output),
            setup: &setup,
            effect: None,
            state_error: None,
            writer_error: None,
            not_loaded: false,
        })
    }

    pub fn info(&self) -> LiveInfo {
        let state = self.shared.state();
        let (sample_rate, buffer_frames) = match &state {
            LiveState::Live {
                sample_rate,
                block_frames,
                ..
            } => (f64::from(*sample_rate), *block_frames),
            _ => {
                let core = self.shared.lock_core();
                let rate = core
                    .output
                    .as_ref()
                    .map_or(0.0, |output| f64::from(output.sample_rate_hz));
                (rate, 0)
            }
        };
        LiveInfo {
            sample_rate,
            buffer_frames,
            state,
        }
    }

    pub fn is_running(&self) -> bool {
        self.shared.state().is_running()
    }

    pub fn faulted(&self) -> bool {
        self.shared.state().is_faulted()
    }

    /// Waits until the effect's state file confirms `processing` (or that it
    /// is not locked), up to `timeout`. Used to suspend processing for a
    /// measurement without polling the state into the app's model.
    pub fn wait_processing(&self, processing: bool, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            let path = self.shared.lock_core().state_path.clone();
            let confirmed = match path {
                None => true,
                Some(path) => match read_state_file(&path) {
                    Ok(Some(state)) => state.locked && state.processing == processing,
                    Ok(None) | Err(_) => !processing,
                },
            };
            if confirmed || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Re-checks the default output after a device event: a changed output
    /// gets the settings and its lock; the old one is let go.
    pub(crate) fn refresh_output(&self, params: LiveParams) {
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        let platform = Arc::clone(&self.shared.platform);
        let next = platform.default_output().unwrap_or_default();
        let setup = match &next {
            Some(output) => platform.setup_state(output).unwrap_or(SetupState::NoOutput),
            None => SetupState::NoOutput,
        };
        let (current_id, was_active) = {
            let core = self.shared.lock_core();
            (core.output.as_ref().map(|o| o.id.clone()), core.active)
        };
        let next_id = next.as_ref().map(|o| o.id.clone());
        if current_id == next_id {
            if setup.is_set_up() && !was_active {
                // Setup finished for this output: arm it below.
            } else {
                let mut core = self.shared.lock_core();
                let changed = core.output != next || core.setup != setup;
                if !setup.is_set_up() && core.active {
                    stop_active(&mut core);
                    drop(core);
                    writer::stop();
                    self.lock
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .take();
                } else {
                    core.output = next;
                    core.setup = setup;
                }
                if changed {
                    self.shared.notify_changed();
                }
                return;
            }
        }
        // A different output: let the old one go first, then arm the new one.
        {
            let mut core = self.shared.lock_core();
            stop_active(&mut core);
            core.output = next.clone();
            core.setup = setup.clone();
            core.state_path = None;
            core.effect = None;
            core.state_error = None;
        }
        writer::stop();
        self.lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();

        if let (Some(output), true) = (next, setup.is_set_up()) {
            if let Ok(data_dir) = platform.data_dir() {
                if let Ok(paths) = OutputPaths::new(&data_dir, &output.id) {
                    match settings_bytes(&params) {
                        Ok(bytes) => {
                            let written = match platform.write_file(&paths.settings, &bytes) {
                                Ok(()) => Some(bytes),
                                Err(_) => {
                                    // The writer thread retries and reports the error.
                                    None
                                }
                            };
                            writer::start(
                                paths.clone(),
                                params,
                                written,
                                Arc::clone(&self.shared.writer),
                                Arc::clone(&self.shared.notify),
                            );
                            let lock = platform::acquire_lock(platform.as_ref(), &paths.lock);
                            match lock {
                                Ok(lock) => {
                                    *self
                                        .lock
                                        .lock()
                                        .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                                        Some(lock);
                                    let mut core = self.shared.lock_core();
                                    core.active = true;
                                    core.state_path = Some(paths.state.clone());
                                    core.effect = None;
                                    core.state_error = None;
                                    core.not_loaded = false;
                                    core.activity_since = None;
                                }
                                Err(error) => {
                                    writer::stop();
                                    let mut core = self.shared.lock_core();
                                    core.effect = None;
                                    core.state_error = Some(format!(
                                        "Could not start live correction: {}.",
                                        error.message()
                                    ));
                                    core.active = true;
                                    core.setup = SetupState::SetUp;
                                }
                            }
                        }
                        Err(error) => {
                            let mut core = self.shared.lock_core();
                            core.active = true;
                            core.state_error =
                                Some(format!("Could not write the correction settings: {error}."));
                        }
                    }
                }
            }
        }
        reload_state(&self.shared);
        self.shared.notify_changed();
    }

    /// Stops the session: releases the lock, stops the writer and watcher.
    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(watcher) = self
            .watcher
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            watcher.stop();
        }
        writer::stop();
        self.lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        let mut core = self.shared.lock_core();
        stop_active(&mut core);
        core.output = None;
        core.setup = SetupState::NoOutput;
    }
}

impl Drop for WindowsLiveSession {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn stop_active(core: &mut Core) {
    core.active = false;
    core.state_path = None;
    core.effect = None;
    core.state_error = None;
    core.not_loaded = false;
    core.activity_since = None;
}

/// Re-reads the current output's state file into the core, without notifying.
fn reload_state(shared: &Shared) {
    let path = shared.lock_core().state_path.clone();
    let Some(path) = path else {
        return;
    };
    let read = read_state_file(&path);
    let mut core = shared.lock_core();
    match read {
        Ok(state) => {
            if let Some(effect) = &state {
                if effect.locked {
                    core.not_loaded = false;
                    core.activity_since = None;
                    if let Some(output) = core.output.as_mut() {
                        output.sample_rate_hz = effect.sample_rate.unwrap_or(output.sample_rate_hz);
                        output.channels = effect.channels.map_or(output.channels, u32::from);
                    }
                }
            }
            core.effect = state;
            core.state_error = None;
        }
        Err(error) => {
            core.effect = None;
            core.state_error = Some(format!("Windows could not read the effect state: {error}."));
        }
    }
}

/// Watches `state\` with `notify`, reads the file when it changes, and checks
/// audio activity for the two-second "effect not loaded" case.
struct StateWatcher {
    stop: Arc<AtomicBool>,
    wake: Sender<()>,
    join: Option<JoinHandle<()>>,
}

impl StateWatcher {
    fn start(state_dir: PathBuf, shared: Arc<Shared>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (wake, receiver) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<()>();
        let wake_thread = wake.clone();
        let stop_thread = Arc::clone(&stop);
        let event_tx = wake.clone();
        let join = thread::Builder::new()
            .name("neutrafi-windows-state".to_string())
            .spawn(move || {
                let mut watcher = notify::recommended_watcher(move |result: Result<Event, _>| {
                    if result.is_ok() {
                        let _ = event_tx.send(());
                    }
                })
                .ok();
                if let Some(watcher) = watcher.as_mut() {
                    if let Err(error) = watcher.watch(&state_dir, RecursiveMode::NonRecursive) {
                        tracing::warn!("Could not watch the Windows effect state folder: {error}");
                    }
                }
                // Keep the watcher alive for the whole thread.
                let _keep = watcher;
                let _ = ready_tx.send(());
                loop {
                    if stop_thread.load(Ordering::Acquire) {
                        break;
                    }
                    match receiver.recv_timeout(ACTIVITY_TICK) {
                        Ok(()) => {
                            if stop_thread.load(Ordering::Acquire) {
                                break;
                            }
                            let previous = changed_snapshot(&shared);
                            reload_state(&shared);
                            let after = changed_snapshot(&shared);
                            if previous != after {
                                shared.notify_changed();
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if tick_activity(&shared, Instant::now()) {
                                shared.notify_changed();
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|error| format!("Could not start the effect state watcher: {error}"))?;
        let _ = ready_rx.recv_timeout(Duration::from_secs(1));
        Ok(Self {
            stop,
            wake: wake_thread,
            join: Some(join),
        })
    }

    fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.wake.send(());
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn changed_snapshot(shared: &Shared) -> (Option<EffectState>, Option<String>, bool) {
    let core = shared.lock_core();
    (
        core.effect.clone(),
        core.state_error.clone(),
        core.not_loaded,
    )
}

/// One activity check: sound playing with no effect lock for the grace
/// period becomes `NotLoaded`; silence clears it.
fn tick_activity(shared: &Shared, now: Instant) -> bool {
    let (check, reported) = {
        let core = shared.lock_core();
        let check = core.active && core.setup.is_set_up() && core.output.is_some();
        let reported = core.effect.as_ref().is_some_and(|effect| effect.locked);
        (check, reported)
    };
    if !check {
        return false;
    }
    if reported {
        let mut core = shared.lock_core();
        let changed = core.not_loaded || core.activity_since.is_some();
        core.not_loaded = false;
        core.activity_since = None;
        return changed;
    }
    let playing = shared.platform.audio_activity();
    let mut core = shared.lock_core();
    if !playing {
        let changed = core.activity_since.is_some() || core.not_loaded;
        core.activity_since = None;
        core.not_loaded = false;
        return changed;
    }
    let since = *core.activity_since.get_or_insert(now);
    if core.not_loaded || now.duration_since(since) < shared.activity_grace {
        return false;
    }
    core.not_loaded = true;
    drop(core);
    // Windows sends no device event for a new format, which can be why the effect is silent.
    if let Ok(Some(output)) = shared.platform.default_output() {
        let mut core = shared.lock_core();
        if core.output.as_ref().is_some_and(|now| now.id == output.id) {
            core.output = Some(output);
        }
    }
    true
}
