//! The Windows live session: one output, one settings file, one held lock and
//! one state-file watcher. Platform-neutral; the Windows calls sit behind
//! [`Platform`] so the whole flow is tested on Linux.

use super::model::{classify, Inputs, LiveState, OutputInfo, SetupState};
use super::platform::{self, HeldLock, Platform};
use super::store::{read_state_file, settings_bytes, settings_stamp, OutputPaths};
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

/// How long sound may play without any effect report before `NotLoaded` shows,
/// and how long the effect may take to report new settings.
pub const ACTIVITY_GRACE: Duration = Duration::from_secs(2);
/// How often the session checks whether sound plays while the effect is silent.
const ACTIVITY_TICK: Duration = Duration::from_millis(250);

struct Core {
    active: bool,
    output: Option<OutputInfo>,
    setup: SetupState,
    /// The effect's last report. A crash can leave one behind, see [`Core::report`].
    effect: Option<EffectState>,
    /// When the effect last showed that it runs: a report about the settings
    /// file on disk, or one that changed while this session watched.
    seen_at: Option<Instant>,
    /// Whether a locked report still counts.
    current: bool,
    state_error: Option<String>,
    not_loaded: bool,
    activity_since: Option<Instant>,
    paths: Option<OutputPaths>,
}

impl Core {
    fn new() -> Self {
        Self {
            active: false,
            output: None,
            setup: SetupState::NoOutput,
            effect: None,
            seen_at: None,
            current: false,
            state_error: None,
            not_loaded: false,
            activity_since: None,
            paths: None,
        }
    }

    /// The effect's report, unless it says that sound is processed and nothing
    /// shows that the effect which wrote it still runs.
    fn report(&self) -> Option<&EffectState> {
        self.effect
            .as_ref()
            .filter(|effect| !effect.locked || self.current)
    }

    /// Decides whether the last report still counts. `changed` says that the
    /// effect just wrote it.
    fn confirm(&mut self, changed: bool, grace: Duration, now: Instant) {
        let Some(effect) = self.effect.as_ref().filter(|effect| effect.locked) else {
            self.seen_at = None;
            return;
        };
        let on_disk = self
            .paths
            .as_ref()
            .map(|paths| settings_stamp(&paths.settings));
        if changed || on_disk.as_ref() == Some(&effect.settings_stamp) {
            self.seen_at = Some(now);
        }
        self.current = self
            .seen_at
            .is_some_and(|seen| now.duration_since(seen) < grace);
        if !self.current {
            return;
        }
        self.not_loaded = false;
        self.activity_since = None;
        if let Some(output) = self.output.as_mut() {
            output.sample_rate_hz = effect.sample_rate.unwrap_or(output.sample_rate_hz);
            output.channels = effect.channels.map_or(output.channels, u32::from);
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
            effect: core.report(),
            state_error: core.state_error.as_deref(),
            writer_error: writer_error.as_deref(),
            not_loaded: core.not_loaded,
        })
    }

    fn notify_changed(&self) {
        (self.notify)();
    }
}

/// The default output and whether the effect is set up on it.
fn look(platform: &dyn Platform) -> Result<(Option<OutputInfo>, SetupState), String> {
    let Some(output) = platform.default_output()? else {
        return Ok((None, SetupState::NoOutput));
    };
    let setup = platform.setup_state(&output)?;
    Ok((Some(output), setup))
}

/// The state without a running session.
fn idle(output: Option<&OutputInfo>, setup: &SetupState) -> LiveState {
    classify(Inputs {
        active: false,
        output,
        setup,
        effect: None,
        state_error: None,
        writer_error: None,
        not_loaded: false,
    })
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
        let (output, setup) = look(platform)?;
        let Some(output) = output.as_ref().filter(|_| setup.is_set_up()) else {
            return Err(idle(output.as_ref(), &setup).message());
        };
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
        let (output, setup) = look(platform.as_ref())?;
        let Some(output) = output.as_ref().filter(|_| setup.is_set_up()) else {
            return Err(idle(output.as_ref(), &setup).message());
        };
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
                output: Some(output.clone()),
                setup,
                paths: Some(paths.clone()),
                ..Core::new()
            }),
            writer: writer_status,
            platform,
            notify,
            activity_grace,
        });
        reload_state(&shared, false);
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
        match look(platform) {
            Ok((output, setup)) => idle(output.as_ref(), &setup),
            Err(error) => LiveState::Fault {
                detail: format!("Could not check the output for correction: {error}."),
            },
        }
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
            let paths = self.shared.lock_core().paths.clone();
            let confirmed = match paths {
                None => true,
                Some(paths) => match read_state_file(&paths.state) {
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
    /// gets the settings and its lock; the old one is let go. When the output
    /// cannot be read, everything stays as it is and the caller tries again.
    pub(crate) fn refresh_output(&self, params: LiveParams) -> Result<(), String> {
        if self.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let platform = Arc::clone(&self.shared.platform);
        let (next, setup) = look(platform.as_ref())?;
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
                return Ok(());
            }
        }
        // A different output: let the old one go first, then arm the new one.
        {
            let mut core = self.shared.lock_core();
            stop_active(&mut core);
            core.output = next.clone();
            core.setup = setup.clone();
            core.paths = None;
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
                                    core.paths = Some(paths.clone());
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
        reload_state(&self.shared, false);
        self.shared.notify_changed();
        Ok(())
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
    core.paths = None;
    core.effect = None;
    core.state_error = None;
    core.not_loaded = false;
    core.activity_since = None;
}

/// Re-reads the current output's state file into the core, without notifying.
/// `watched` says that this session was already watching the file.
fn reload_state(shared: &Shared, watched: bool) {
    let Some(paths) = shared.lock_core().paths.clone() else {
        return;
    };
    let read = read_state_file(&paths.state);
    let mut core = shared.lock_core();
    match read {
        Ok(state) => {
            let changed = watched && core.effect != state;
            core.effect = state;
            core.confirm(changed, shared.activity_grace, Instant::now());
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
                            reload_state(&shared, true);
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
        core.report().cloned(),
        core.state_error.clone(),
        core.not_loaded,
    )
}

/// One activity check: sound playing with no effect lock for the grace
/// period becomes `NotLoaded`; silence clears it.
fn tick_activity(shared: &Shared, now: Instant) -> bool {
    let (check, reported, changed) = {
        let mut core = shared.lock_core();
        let check = core.active && core.setup.is_set_up() && core.output.is_some();
        let before = core.report().is_some_and(|effect| effect.locked);
        core.confirm(false, shared.activity_grace, now);
        let reported = core.report().is_some_and(|effect| effect.locked);
        (check, reported, before != reported)
    };
    if !check || reported || changed {
        return check && changed;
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
