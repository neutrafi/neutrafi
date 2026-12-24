//! The Windows live session. It plays on every output that has the effect, see
//! [`Outputs`], and reports the state of the default one. Platform-neutral; the
//! Windows calls sit behind [`Platform`] so the whole flow is tested on Linux.

use super::model::{classify, Inputs, LiveState, OutputInfo, SetupState};
use super::outputs::{Armed, Outputs};
use super::platform::{self, Platform};
use super::store::{read_state_file, settings_stamp, state_dir, written_process, OutputPaths};
use super::writer::{Notify, Sound, WriterStatus};
use nf_audio_windows::state::{EffectState, CORRECTED_RATES};
use notify::{Event, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long sound may play without any effect report before `NotLoaded` shows,
/// and how long the effect may take to report new settings.
pub const ACTIVITY_GRACE: Duration = Duration::from_secs(2);
/// How often the session checks whether sound plays while the effect is silent.
const ACTIVITY_TICK: Duration = Duration::from_millis(250);

/// The default output, as the app shows it.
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
    /// Whether the last read of the report failed.
    unreadable: bool,
    /// See [`Inputs::not_loaded`].
    not_loaded: Option<bool>,
    activity_since: Option<Instant>,
    paths: Option<OutputPaths>,
    writer: Arc<Mutex<WriterStatus>>,
    /// Bumped when the effect reports new clipped blocks; the tray watches it.
    clips: Arc<AtomicU32>,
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
            unreadable: false,
            not_loaded: None,
            activity_since: None,
            paths: None,
            writer: Arc::default(),
            clips: Arc::default(),
        }
    }

    /// What is known about the default output before its effect reports anything.
    /// `error` says why its effect does not play what the app wants.
    fn about(
        output: Option<OutputInfo>,
        setup: SetupState,
        armed: Option<&Armed>,
        error: Option<String>,
    ) -> Self {
        Self {
            active: setup.is_set_up(),
            output,
            setup,
            paths: armed.map(|armed| armed.paths.clone()),
            writer: armed.map_or_else(Arc::default, |armed| Arc::clone(&armed.status)),
            state_error: error,
            ..Self::new()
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
        self.not_loaded = None;
        self.activity_since = None;
        if let Some(output) = self.output.as_mut() {
            output.sample_rate_hz = effect.sample_rate.unwrap_or(output.sample_rate_hz);
            output.channels = effect.channels.map_or(output.channels, u32::from);
        }
    }
}

struct Shared {
    core: Mutex<Core>,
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

    fn state(&self) -> LiveState {
        let core = self.lock_core();
        let writer_error = core
            .writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .error();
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
        not_loaded: None,
    })
}

/// The outputs a session would play on, or why it cannot start. It also starts
/// for one that is not the default output: some app may play there.
fn startable(
    platform: &dyn Platform,
    output: Option<&OutputInfo>,
    setup: &SetupState,
) -> Result<Vec<String>, String> {
    let set_up = platform.set_up_outputs()?;
    if output.is_none() || (set_up.is_empty() && !setup.is_set_up()) {
        return Err(idle(output, setup).message());
    }
    Ok(set_up)
}

/// A running Windows live session. Dropping it releases the locks and stops
/// the writer and watcher.
pub struct WindowsLiveSession {
    shared: Arc<Shared>,
    outputs: Mutex<Outputs>,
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
        startable(platform, output.as_ref(), &setup)?;
        // A rate the effect passes through still starts: the session then says so.
        let sample_rate = output
            .map(|output| output.sample_rate_hz)
            .filter(|rate| CORRECTED_RATES.contains(rate))
            .unwrap_or(48_000);
        Ok(LiveInfo {
            sample_rate: f64::from(sample_rate),
            buffer_frames: 0,
            state: LiveState::Stopped,
        })
    }

    /// Starts the session with the system platform.
    pub(crate) fn start(sound: Sound, notify: Notify) -> Result<Self, String> {
        Self::start_on(platform::system_arc(), sound, notify, ACTIVITY_GRACE)
    }

    pub(crate) fn start_on(
        platform: Arc<dyn Platform>,
        sound: Sound,
        notify: Notify,
        activity_grace: Duration,
    ) -> Result<Self, String> {
        let (output, setup) = look(platform.as_ref())?;
        let set_up = startable(platform.as_ref(), output.as_ref(), &setup)?;
        let default = output.as_ref().filter(|_| setup.is_set_up());
        let default = default.map(|output| output.id.as_str());
        let mut outputs = Outputs::new(sound, Arc::clone(&notify));
        outputs.follow(platform.as_ref(), default, &set_up)?;
        let armed = default.and_then(|output| outputs.get(output));
        if let Some(error) = armed.and_then(|armed| armed.first_error.clone()) {
            return Err(error);
        }
        let core = Core::about(output.clone(), setup, armed, None);
        let state_dir = state_dir(&platform.data_dir()?);
        let shared = Arc::new(Shared {
            core: Mutex::new(core),
            platform,
            notify,
            activity_grace,
        });
        reload_state(&shared, false);
        let watcher = StateWatcher::start(state_dir, Arc::clone(&shared))?;
        Ok(Self {
            shared,
            outputs: Mutex::new(outputs),
            watcher: Mutex::new(Some(watcher)),
            stopped: AtomicBool::new(false),
        })
    }

    /// Counts the clips that the effect reports in `counter`.
    pub(crate) fn count_clips(self, counter: Arc<AtomicU32>) -> Self {
        self.shared.lock_core().clips = counter;
        self
    }

    /// The idle state to show before a session starts.
    pub(crate) fn idle_state() -> LiveState {
        Self::idle_state_on(platform::system())
    }

    pub(crate) fn idle_state_on(platform: &dyn Platform) -> LiveState {
        match look(platform) {
            Ok((output, setup)) => idle(output.as_ref(), &setup),
            Err(error) => LiveState::Fault {
                detail: format!("Could not check this output: {error}."),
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

    /// Waits until every settings file asks its effect to pass sound through and
    /// each effect that plays confirms it, up to `timeout`. Returns whether that
    /// came true. Used to suspend processing for a measurement, which may play on
    /// any output, without polling the state into the app's model.
    #[must_use]
    pub fn wait_passing(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let outputs = self
            .outputs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .paths();
        // An effect that loads later starts from the file, so that must be written.
        let asked = |paths: &OutputPaths| written_process(&paths.settings) == Some(false);
        let confirmed = |paths: &OutputPaths| {
            read_state_file(&paths.state)
                .is_ok_and(|state| state.is_none_or(|state| !(state.locked && state.processing)))
        };
        while !outputs
            .iter()
            .all(|(_, paths)| asked(paths) && confirmed(paths))
        {
            if Instant::now() >= deadline {
                // A crash can leave a report behind, so it counts only where an app plays.
                let platform = self.shared.platform.as_ref();
                return outputs.iter().all(|(output, paths)| {
                    asked(paths) && (confirmed(paths) || !platform.audio_activity(output))
                });
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        true
    }

    /// Checks the outputs again after a device event: each that has the effect
    /// now gets its settings and its lock, and each that lost it is let go. When
    /// they cannot be read, everything stays as it is and the caller tries again.
    ///
    /// `plays` is told the default output before any settings are written, so the
    /// sound it asks for is the one of the output that plays.
    pub(crate) fn refresh_output(&self, plays: impl FnOnce(&str)) -> Result<(), String> {
        if self.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let platform = self.shared.platform.as_ref();
        let (next, setup) = look(platform)?;
        let set_up = platform.set_up_outputs()?;
        if let Some(output) = &next {
            plays(&output.id);
        }
        let default = next.as_ref().filter(|_| setup.is_set_up());
        let default = default.map(|output| output.id.as_str());
        let mut outputs = self
            .outputs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let followed = outputs.follow(platform, default, &set_up);
        let armed = default.and_then(|output| outputs.get(output));
        let mut next = Core::about(next.clone(), setup, armed, followed.err());

        let mut core = self.shared.lock_core();
        let same = core.output.as_ref().map(|o| &o.id) == next.output.as_ref().map(|o| &o.id)
            && core.active == next.active
            && core.paths == next.paths;
        if same {
            if core.output == next.output && core.setup == next.setup {
                return Ok(());
            }
            core.output = next.output;
            core.setup = next.setup;
            drop(core);
        } else {
            // What was known is about another output, or a setup that came or went.
            next.clips = Arc::clone(&core.clips);
            *core = next;
            drop(core);
            reload_state(&self.shared, false);
        }
        self.shared.notify_changed();
        Ok(())
    }

    /// Stops the session: releases the locks, stops the writer and watcher.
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
        self.outputs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        *self.shared.lock_core() = Core::new();
    }
}

impl Drop for WindowsLiveSession {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Re-reads the current output's state file into the core, without notifying.
/// `watched` says that this session was already watching the file.
fn reload_state(shared: &Shared, watched: bool) {
    let Some(paths) = shared.lock_core().paths.clone() else {
        return;
    };
    let read = shared.platform.read_state(&paths.state);
    let mut core = shared.lock_core();
    if core.paths.as_ref() != Some(&paths) {
        // The default output changed meanwhile, and its own file is read next.
        return;
    }
    match read {
        Ok(state) => {
            let changed = watched && core.effect != state;
            let clips = |state: &Option<EffectState>| state.as_ref().map_or(0, |state| state.clips);
            // The effect counts from 0 again each time it loads.
            let (before, now) = (clips(&core.effect), clips(&state));
            if watched && now != before && now != 0 {
                core.clips.fetch_add(1, Ordering::Relaxed);
            }
            core.effect = state;
            core.confirm(changed, shared.activity_grace, Instant::now());
            core.state_error = None;
            core.unreadable = false;
        }
        Err(error) => {
            // Another program, such as a virus scanner, can hold the file for a moment. It is
            // read again on the next tick, and only a second failure is shown. The last report
            // stays: a report that comes back is not a new one, and its clips are not new.
            if std::mem::replace(&mut core.unreadable, true) {
                let text = format!("Windows could not read the effect state: {error}.");
                core.state_error = Some(text);
            }
        }
    }
}

/// Watches `state\` with `notify` and reads the file when it changes. It reads it on
/// each tick too: no event comes when a program that held the file lets it go, or
/// when the watch could not start. The tick also checks audio activity for the
/// two-second "effect not loaded" case.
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
        let first_read = wake.clone();
        let join = thread::Builder::new()
            .name("neutrafi-windows-state".to_string())
            .spawn(move || {
                let mut watcher = notify::recommended_watcher(move |result: Result<Event, _>| {
                    // On Linux each read of the file is an event too, and would cause the next read.
                    if result.is_ok_and(|event| !event.kind.is_access()) {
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
                // A state written before the watch began sends no event.
                let _ = first_read.send(());
                let _ = ready_tx.send(());
                loop {
                    let waited = receiver.recv_timeout(ACTIVITY_TICK);
                    if waited == Err(mpsc::RecvTimeoutError::Disconnected)
                        || stop_thread.load(Ordering::Acquire)
                    {
                        break;
                    }
                    let previous = changed_snapshot(&shared);
                    reload_state(&shared, true);
                    let mut changed = previous != changed_snapshot(&shared);
                    if waited.is_err() {
                        changed |= tick_activity(&shared, Instant::now());
                    }
                    if changed {
                        shared.notify_changed();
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

fn changed_snapshot(shared: &Shared) -> (Option<EffectState>, Option<String>, Option<bool>) {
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
    let (output, reported, changed) = {
        let mut core = shared.lock_core();
        let follows = core.active && core.setup.is_set_up();
        let output = core.output.as_ref().filter(|_| follows);
        let output = output.map(|output| output.id.clone());
        let before = core.report().is_some_and(|effect| effect.locked);
        core.confirm(false, shared.activity_grace, now);
        let reported = core.report().is_some_and(|effect| effect.locked);
        (output, reported, before != reported)
    };
    let Some(id) = output else {
        return false;
    };
    if reported || changed {
        return changed;
    }
    let playing = shared.platform.audio_activity(&id);
    let enhancements_off = playing && shared.platform.enhancements_off(&id);
    let mut core = shared.lock_core();
    if !playing {
        let changed = core.activity_since.is_some() || core.not_loaded.is_some();
        core.activity_since = None;
        core.not_loaded = None;
        return changed;
    }
    let since = *core.activity_since.get_or_insert(now);
    if now.duration_since(since) < shared.activity_grace {
        return false;
    }
    let before = core.not_loaded.replace(enhancements_off);
    if before.is_some() {
        // Windows sends no device event for the switch.
        return before != Some(enhancements_off);
    }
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
