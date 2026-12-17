//! Output fallback, priority order and return rules.
//!
//! The pure [`decide`] function chooses one action from device observations,
//! preferences and session state. The device watcher and user-choice paths feed
//! it, and [`Driver`] performs the side effects through the normal output path.

use crate::config::{FallbackPolicy, OutputsConfig, PriorityOutput};
use crate::device_commands::service;
use nf_devices::{DeviceEvent, DeviceService, Transport};
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Tauri event carrying one plain-text output fallback notice.
pub const OUTPUT_NOTICE_EVENT: &str = "output://notice";
const FOLLOW_BACK_LIMIT: usize = 3;
const FOLLOW_BACK_WINDOW: Duration = Duration::from_secs(10);
const FOLLOW_BACK_STOPPED: &str =
    "The system keeps changing outputs. Neutrafi stopped switching back until you choose an output.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputInfo {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub muted: bool,
    pub mute_writable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Switch {
        target_id: String,
        target_name: String,
        unmute: Option<String>,
        notice: String,
    },
    Mute {
        target_id: String,
        target_name: String,
        notice: String,
    },
    Unmute {
        target_id: String,
    },
    ForgetMute {
        target_id: String,
    },
    Notice {
        message: String,
    },
}

pub struct DecisionInput<'a> {
    pub before: &'a [OutputInfo],
    pub after: &'a [OutputInfo],
    pub current_before: Option<&'a str>,
    pub current_after: Option<&'a str>,
    pub previous: Option<&'a str>,
    pub lost: Option<&'a str>,
    pub preferences: &'a OutputsConfig,
    pub survey_active: bool,
    pub user_chose_since: bool,
    pub neutrafi_muted: Option<&'a str>,
}

fn priority_match<'a>(
    entry: &PriorityOutput,
    connected: &'a [OutputInfo],
) -> Option<&'a OutputInfo> {
    if let Some(id) = entry.id.as_deref() {
        if let Some(found) = connected.iter().find(|output| output.id == id) {
            return Some(found);
        }
    }
    let name = entry.name.to_lowercase();
    let matches: Vec<_> = connected
        .iter()
        .filter(|output| output.name.to_lowercase() == name)
        .collect();
    if matches.len() == 1 {
        Some(matches[0])
    } else {
        None
    }
}

fn priority_first<'a>(
    priority: &[PriorityOutput],
    connected: &'a [OutputInfo],
) -> Option<&'a OutputInfo> {
    priority
        .iter()
        .find_map(|entry| priority_match(entry, connected))
}

fn priority_rank(priority: &[PriorityOutput], connected: &[OutputInfo], current: &str) -> usize {
    priority
        .iter()
        .position(|entry| {
            priority_match(entry, connected).is_some_and(|output| output.id == current)
        })
        .unwrap_or(usize::MAX)
}

/// The one pure decision. `None` means nothing changes on the output side
/// (for example the system fallback, a returned output with return switched
/// off, a measurement, or a user's own choice).
pub fn decide(input: &DecisionInput<'_>) -> Option<Action> {
    if input.survey_active {
        return None;
    }
    let before_output = |id: &str| input.before.iter().find(|output| output.id == id);
    let after_output = |id: &str| input.after.iter().find(|output| output.id == id);
    let lost_just_now = input.lost.is_some_and(|id| {
        input.current_before == Some(id)
            && before_output(id).is_some()
            && after_output(id).is_none()
    });
    let lost_returned = input
        .lost
        .is_some_and(|id| before_output(id).is_none() && after_output(id).is_some());

    if input.user_chose_since {
        if let Some(owned) = input.neutrafi_muted {
            if let Some(output) = after_output(owned) {
                if output.muted && output.mute_writable {
                    return Some(Action::Unmute {
                        target_id: owned.to_string(),
                    });
                }
                if !output.muted {
                    return Some(Action::ForgetMute {
                        target_id: owned.to_string(),
                    });
                }
            }
            return Some(Action::ForgetMute {
                target_id: owned.to_string(),
            });
        }
        return None;
    }

    if !input.preferences.follow_system_output {
        if let Some(chosen) = input.previous {
            if let Some(output) = after_output(chosen) {
                let returned = input.lost == Some(chosen) && before_output(chosen).is_none();
                if returned {
                    if input.preferences.return_when_reappears {
                        return Some(Action::Switch {
                            target_id: chosen.to_string(),
                            target_name: output.name.clone(),
                            unmute: None,
                            notice: format!(
                                "{} is back. Now playing through {}.",
                                output.name, output.name
                            ),
                        });
                    }
                    return forget_unmuted(input);
                }
                if input.current_after != Some(chosen) {
                    return Some(Action::Switch {
                        target_id: chosen.to_string(),
                        target_name: output.name.clone(),
                        unmute: None,
                        notice: format!(
                            "The system changed the output. Now playing through {}.",
                            output.name
                        ),
                    });
                }
                return forget_unmuted(input);
            }
        }
    }

    if lost_just_now {
        let lost_id = input.lost?;
        let lost_name = before_output(lost_id)
            .map(|output| output.name.clone())
            .unwrap_or_else(|| lost_id.to_string());
        let current = input.current_after.and_then(after_output);
        let stays = |verb: &str| {
            if let Some(target) = current {
                format!(
                    "{lost_name} disconnected. No {verb} is connected; playback stays on {}.",
                    target.name
                )
            } else {
                format!("{lost_name} disconnected. No output is connected.")
            }
        };
        match input.preferences.fallback {
            FallbackPolicy::System => {
                let message = if let Some(target) = current {
                    format!(
                        "{lost_name} disconnected. Now playing through {}.",
                        target.name
                    )
                } else {
                    format!("{lost_name} disconnected. No output is connected.")
                };
                return Some(Action::Notice { message });
            }
            FallbackPolicy::Priority => {
                if let Some(target) = priority_first(&input.preferences.priority, input.after) {
                    return Some(Action::Switch {
                        target_id: target.id.clone(),
                        target_name: target.name.clone(),
                        unmute: None,
                        notice: format!(
                            "{lost_name} disconnected. Now playing through {}.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Notice {
                    message: stays("priority output"),
                });
            }
            FallbackPolicy::Builtin => {
                if let Some(target) = input.after.iter().find(|output| output.builtin) {
                    return Some(Action::Switch {
                        target_id: target.id.clone(),
                        target_name: target.name.clone(),
                        unmute: None,
                        notice: format!(
                            "{lost_name} disconnected. Now playing through {}.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Notice {
                    message: stays("built-in output"),
                });
            }
            FallbackPolicy::Previous => {
                if let Some(target) = input.previous.and_then(after_output) {
                    return Some(Action::Switch {
                        target_id: target.id.clone(),
                        target_name: target.name.clone(),
                        unmute: None,
                        notice: format!(
                            "{lost_name} disconnected. Now playing through {}.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Notice {
                    message: stays("previous output"),
                });
            }
            FallbackPolicy::Silence => {
                let Some(target) = current else {
                    return Some(Action::Notice {
                        message: format!("{lost_name} disconnected. No output is connected."),
                    });
                };
                if target.muted {
                    return Some(Action::Notice {
                        message: format!(
                            "{lost_name} disconnected. {} is already muted.",
                            target.name
                        ),
                    });
                }
                if !target.mute_writable {
                    return Some(Action::Notice {
                        message: format!(
                            "{lost_name} disconnected. Silence cannot mute {} because it has no writable mute control.",
                            target.name
                        ),
                    });
                }
                return Some(Action::Mute {
                    target_id: target.id.clone(),
                    target_name: target.name.clone(),
                    notice: format!("{lost_name} disconnected. Muted {}.", target.name),
                });
            }
        }
    }

    if lost_returned {
        let lost_id = input.lost?;
        let output = after_output(lost_id)?;
        if input.preferences.return_when_reappears {
            let unmute = input.neutrafi_muted.and_then(|id| {
                after_output(id)
                    .filter(|owned| owned.muted)
                    .map(|_| id.to_string())
            });
            return Some(Action::Switch {
                target_id: lost_id.to_string(),
                target_name: output.name.clone(),
                unmute,
                notice: format!(
                    "{} is back. Now playing through {}.",
                    output.name, output.name
                ),
            });
        }
        return forget_unmuted(input);
    }

    if input.preferences.return_when_reappears
        && matches!(input.preferences.fallback, FallbackPolicy::Priority)
    {
        let rank = input
            .current_after
            .map(|id| priority_rank(&input.preferences.priority, input.after, id))
            .unwrap_or(usize::MAX);
        // The system jumped to a listed output that was just connected, such as
        // a monitor that woke up. Go back when the one in use ranks higher.
        let jumped_from = input.current_before.filter(|id| {
            rank != usize::MAX
                && input.current_before != input.current_after
                && after_output(id).is_some()
        });
        for (index, entry) in input.preferences.priority.iter().enumerate() {
            if index >= rank {
                break;
            }
            let Some(output) = priority_match(entry, input.after) else {
                continue;
            };
            if input.current_after == Some(output.id.as_str()) {
                continue;
            }
            if jumped_from == Some(output.id.as_str()) {
                return Some(Action::Switch {
                    target_id: output.id.clone(),
                    target_name: output.name.clone(),
                    unmute: None,
                    notice: format!("Playback stays on {}.", output.name),
                });
            }
            if before_output(&output.id).is_some() {
                continue;
            }
            return Some(Action::Switch {
                target_id: output.id.clone(),
                target_name: output.name.clone(),
                unmute: None,
                notice: format!(
                    "{} connected. Now playing through {}.",
                    output.name, output.name
                ),
            });
        }
    }

    forget_unmuted(input)
}

fn forget_unmuted(input: &DecisionInput<'_>) -> Option<Action> {
    let owned = input.neutrafi_muted?;
    let output = input.after.iter().find(|output| output.id == owned)?;
    (!output.muted).then(|| Action::ForgetMute {
        target_id: owned.to_string(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Observation {
    outputs: Vec<OutputInfo>,
    current: Option<String>,
}

impl Observation {
    fn output(&self, id: &str) -> Option<&OutputInfo> {
        self.outputs.iter().find(|output| output.id == id)
    }
}

fn observe(service: &DeviceService) -> Option<Observation> {
    let backend = service.backend();
    let devices = backend.list_devices().ok()?;
    let outputs: Vec<OutputInfo> = devices
        .iter()
        .filter(|device| device.is_output() && device.alive)
        .map(|device| OutputInfo {
            id: device.uid.clone(),
            name: device.name.clone(),
            builtin: device.transport == Transport::BuiltIn,
            muted: device.mute.as_ref().is_some_and(|mute| mute.muted),
            mute_writable: device.mute.as_ref().is_some_and(|mute| mute.writable),
        })
        .collect();
    let current = backend
        .default_output_uid()
        .ok()
        .flatten()
        .filter(|id| outputs.iter().any(|output| &output.id == id))
        .or_else(|| outputs.first().map(|output| output.id.clone()));
    Some(Observation { outputs, current })
}

#[derive(Default)]
pub struct WatcherState {
    baseline: Option<Observation>,
    previous: Option<String>,
    pending_lost: Option<String>,
    muted_by_us: Option<String>,
    follow_system_output: Option<bool>,
    follow_switch_backs: Vec<Instant>,
    follow_suspended: bool,
}

impl WatcherState {
    fn reset_follow_guard(&mut self) {
        self.follow_switch_backs.clear();
        self.follow_suspended = false;
    }

    fn note_user_choice(&mut self, fresh: Option<Observation>, follow_system: bool) {
        self.reset_follow_guard();
        self.follow_system_output = Some(follow_system);
        let old_current = self
            .baseline
            .as_ref()
            .and_then(|baseline| baseline.current.clone());
        if let Some(fresh) = fresh {
            if follow_system {
                if fresh.current != old_current {
                    if let Some(old) = old_current {
                        self.previous = Some(old);
                    }
                }
            } else {
                self.previous = fresh.current.clone();
            }
            self.baseline = Some(fresh);
        }
    }
}

/// A change between two outputs that were there all along is the user's own
/// choice in the system settings. A jump to a newly connected output is not:
/// the system does that by itself.
fn infer_user_chose(before: &Observation, after: &Observation) -> bool {
    let known = |current: &Option<String>| {
        current
            .as_deref()
            .is_some_and(|id| before.output(id).is_some() && after.output(id).is_some())
    };
    before.current != after.current && known(&before.current) && known(&after.current)
}

pub trait Driver {
    /// Switch through the output-set path. Returns whether the active Profile changed.
    fn switch_output(&mut self, service: &DeviceService, target: &str) -> Result<bool, String>;
    fn changed(&mut self, output: bool, profile: bool, volume: bool);
    fn notice(&mut self, message: &str);
}

fn release_mute(
    state: &mut WatcherState,
    service: &DeviceService,
    id: &str,
    volume_changed: &mut bool,
) {
    if state.muted_by_us.as_deref() != Some(id) {
        return;
    }
    match service.backend().get_mute(id) {
        Ok(Some(mute)) if mute.muted => {
            if !mute.writable {
                state.muted_by_us = None;
            } else if service.backend().set_mute(id, false).is_ok() {
                *volume_changed = true;
                state.muted_by_us = None;
            }
        }
        Ok(Some(_)) | Ok(None) => state.muted_by_us = None,
        Err(_) => {}
    }
}

/// Feed one stable observation through [`decide`] and apply its action.
/// Returns true when a measurement deferred the decision; the caller should
/// feed it again when the measurement ends.
pub fn reconcile_state(
    state: &mut WatcherState,
    service: &DeviceService,
    preferences: &OutputsConfig,
    survey_active: bool,
    driver: &mut dyn Driver,
) -> bool {
    let Some(before) = state.baseline.clone() else {
        state.baseline = observe(service);
        return false;
    };
    let Some(after) = observe(service) else {
        return false;
    };
    if state.follow_system_output != Some(preferences.follow_system_output) {
        state.follow_system_output = Some(preferences.follow_system_output);
        state.reset_follow_guard();
        if !preferences.follow_system_output {
            state.previous = after.current.clone().or_else(|| before.current.clone());
            state.pending_lost = None;
        }
    }
    let user_chose_since = preferences.follow_system_output && infer_user_chose(&before, &after);
    let newly_lost = before
        .current
        .as_deref()
        .filter(|id| {
            before.outputs.iter().any(|output| output.id == *id)
                && !after.outputs.iter().any(|output| output.id == *id)
        })
        .map(str::to_string);
    let lost = newly_lost.clone().or_else(|| state.pending_lost.clone());
    let input = DecisionInput {
        before: &before.outputs,
        after: &after.outputs,
        current_before: before.current.as_deref(),
        current_after: after.current.as_deref(),
        previous: state.previous.as_deref(),
        lost: lost.as_deref(),
        preferences,
        survey_active,
        user_chose_since,
        neutrafi_muted: state.muted_by_us.as_deref(),
    };
    let action = decide(&input);
    let changed = before != after || state.pending_lost.is_some();
    if survey_active {
        return changed;
    }

    let switch_back = !preferences.follow_system_output
        && matches!(
            &action,
            Some(Action::Switch { target_id, .. })
                if state.previous.as_deref() == Some(target_id.as_str())
        );
    let mut switch_back_at = None;
    let mut execute_action = true;
    if switch_back {
        let now = Instant::now();
        state
            .follow_switch_backs
            .retain(|at| now.duration_since(*at) < FOLLOW_BACK_WINDOW);
        if state.follow_suspended {
            execute_action = false;
        } else if state.follow_switch_backs.len() >= FOLLOW_BACK_LIMIT {
            state.follow_suspended = true;
            driver.notice(FOLLOW_BACK_STOPPED);
            execute_action = false;
        } else {
            switch_back_at = Some(now);
        }
    }
    let action = if execute_action { action } else { None };

    let mut output_changed = false;
    let mut profile_changed = false;
    let mut volume_changed = false;
    match action {
        None => {}
        Some(Action::Switch {
            target_id,
            target_name,
            unmute,
            notice,
        }) => {
            if let Some(id) = unmute {
                release_mute(state, service, &id, &mut volume_changed);
            }
            match driver.switch_output(service, &target_id) {
                Ok(changed) => {
                    if let Some(at) = switch_back_at {
                        state.follow_switch_backs.push(at);
                    }
                    // Moved up the list: the lost output must not pull it down.
                    if newly_lost.is_none() && before.output(&target_id).is_none() {
                        state.pending_lost = None;
                    }
                    profile_changed = changed;
                    output_changed = true;
                    driver.notice(&notice);
                }
                Err(error) => driver.notice(&format!("Could not switch to {target_name}: {error}")),
            }
        }
        Some(Action::Mute {
            target_id,
            target_name,
            notice,
        }) => {
            let ready = service
                .backend()
                .get_mute(&target_id)
                .ok()
                .flatten()
                .is_some_and(|mute| mute.writable && !mute.muted);
            if ready {
                match service.backend().set_mute(&target_id, true) {
                    Ok(_) => {
                        state.muted_by_us = Some(target_id);
                        output_changed = true;
                        volume_changed = true;
                        driver.notice(&notice);
                    }
                    Err(error) => driver.notice(&format!("Could not mute {target_name}: {error}")),
                }
            }
        }
        Some(Action::Unmute { target_id }) => {
            release_mute(state, service, &target_id, &mut volume_changed);
            output_changed = volume_changed;
        }
        Some(Action::ForgetMute { target_id }) => {
            if state.muted_by_us.as_deref() == Some(target_id.as_str()) {
                state.muted_by_us = None;
            }
        }
        Some(Action::Notice { message }) => driver.notice(&message),
    }

    let fresh = observe(service).unwrap_or(after);
    if user_chose_since {
        state.pending_lost = None;
    } else if let Some(newly) = newly_lost {
        state.pending_lost = Some(newly);
    } else if let Some(pending) = state.pending_lost.clone() {
        if !fresh.outputs.iter().any(|output| output.id == pending) {
            // Still missing.
        } else {
            state.pending_lost = None;
        }
    }
    if let Some(owned) = state.muted_by_us.clone() {
        if fresh.output(&owned).is_some_and(|output| !output.muted) {
            state.muted_by_us = None;
        }
    }
    let old_current = before.current.clone();
    if preferences.follow_system_output && fresh.current != old_current {
        if let Some(old) = old_current {
            state.previous = Some(old);
        }
    }
    state.baseline = Some(fresh);
    driver.changed(output_changed, profile_changed, volume_changed);
    false
}

static STATE: OnceLock<Mutex<WatcherState>> = OnceLock::new();

fn state() -> MutexGuard<'static, WatcherState> {
    STATE
        .get_or_init(|| Mutex::new(WatcherState::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn initialize(service: &DeviceService) {
    let mut state = state();
    if state.baseline.is_none() {
        state.baseline = observe(service);
    }
}

pub fn reconcile_stable(app: &AppHandle) -> bool {
    let service = service();
    let preferences = crate::config::manager(app).config().outputs;
    let survey_active =
        crate::remote_commands::survey_active() || crate::measure_commands::measuring();
    let mut state = state();
    let mut driver = AppDriver { app: app.clone() };
    reconcile_state(
        &mut state,
        service,
        &preferences,
        survey_active,
        &mut driver,
    )
}

struct AppDriver {
    app: AppHandle,
}

impl Driver for AppDriver {
    fn switch_output(&mut self, _service: &DeviceService, target: &str) -> Result<bool, String> {
        let store = self.app.state::<crate::profile_store::ProfileStore>();
        let profiles = store.inner().clone();
        let before = profiles.list().ok().and_then(|list| list.active_id);
        let result =
            tauri::async_runtime::block_on(crate::device_commands::select_output_automatic(
                self.app.clone(),
                profiles.clone(),
                target.to_string(),
            ));
        result.map_err(|error| error.message)?;
        let after = profiles.list().ok().and_then(|list| list.active_id);
        Ok(before != after)
    }

    fn changed(&mut self, output: bool, profile: bool, volume: bool) {
        if profile {
            let _ = self.app.emit(crate::tray::PROFILE_EVENT, ());
        }
        if output || profile || volume {
            let _ = self.app.emit(crate::device_commands::DEVICE_EVENT, ());
            // The phone mirrors the desktop's output list and active output.
            crate::remote_commands::publish_state();
        }
        if volume {
            crate::volume_control::emit_current(&self.app, None);
        }
        if output || profile || volume {
            crate::tray::refresh(&self.app);
        }
    }

    fn notice(&mut self, message: &str) {
        let _ = self.app.emit(OUTPUT_NOTICE_EVENT, message.to_string());
    }
}

/// Remember the current output when Follow system output turns off, or clear
/// the switch-back guard on any change of the preference.
pub fn follow_system_changed(enabled: bool) {
    let service = service();
    let mut state = state();
    state.follow_system_output = Some(enabled);
    state.reset_follow_guard();
    if !enabled {
        state.pending_lost = None;
    }
    if let Some(fresh) = observe(service) {
        if !enabled {
            state.previous = fresh.current.clone();
        }
        state.baseline = Some(fresh);
    }
}

/// Record an explicit user output choice: end a pending return and release a
/// silence mute Neutrafi owns, then resynchronise the watcher baseline.
pub fn user_chose(app: &AppHandle) {
    let service = service();
    let follow_system = crate::config::manager(app)
        .config()
        .outputs
        .follow_system_output;
    let mut volume_changed = false;
    {
        let mut state = state();
        state.pending_lost = None;
        if let Some(owned) = state.muted_by_us.clone() {
            release_mute(&mut state, service, &owned, &mut volume_changed);
        }
        state.note_user_choice(observe(service), follow_system);
    }
    let _ = app.emit(crate::device_commands::DEVICE_EVENT, ());
    if volume_changed {
        crate::volume_control::emit_current(app, None);
    }
    crate::tray::refresh(app);
    // A user output choice is mirrored to connected phones with the same
    // path as picking an output in the Outputs page.
    crate::remote_commands::publish_state();
}

/// A user message from system or UI unmute: forget a Neutrafi mute.
pub fn note_user_unmute(device_id: &str) {
    // The watcher holds the state lock while it emits its own volume change;
    // never block or deadlock that thread. A later device event catches up.
    let Some(lock) = STATE.get() else {
        return;
    };
    let Ok(mut state) = lock.try_lock() else {
        return;
    };
    if state.muted_by_us.as_deref() == Some(device_id) {
        state.muted_by_us = None;
    }
}

/// Quit: undo a silence mute that Neutrafi itself applied.
pub fn unmute_on_exit(app: &AppHandle) {
    let service = service();
    let mut volume_changed = false;
    {
        let mut state = state();
        if let Some(owned) = state.muted_by_us.clone() {
            release_mute(&mut state, service, &owned, &mut volume_changed);
        }
    }
    if volume_changed {
        crate::volume_control::emit_current(app, None);
    }
}

/// How long the device list must stay quiet before acting. Silence exists so
/// that the speakers do not play out loud, so it cannot wait as long.
pub fn stable_window(app: &AppHandle) -> Duration {
    match crate::config::manager(app).config().outputs.fallback {
        FallbackPolicy::Silence => Duration::from_millis(150),
        _ => Duration::from_secs(1),
    }
}

pub fn survey_running() -> bool {
    crate::remote_commands::survey_active() || crate::measure_commands::measuring()
}

/// Watch device events: coalesce bursts for immediate UI refresh, act only
/// after the list stayed quiet for `stable_window`, and poll slowly while a
/// measurement defers the decision.
pub fn watch_loop(
    receiver: &Receiver<DeviceEvent>,
    stable_window: impl Fn() -> Duration,
    mut on_event: impl FnMut(DeviceEvent),
    mut reconcile: impl FnMut() -> bool,
    mut survey_active: impl FnMut() -> bool,
    mut should_stop: impl FnMut() -> bool,
) {
    let mut deferred = false;
    loop {
        if should_stop() {
            return;
        }
        let first = if deferred {
            match receiver.recv_timeout(Duration::from_millis(250)) {
                Ok(event) => Some(event),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !survey_active() {
                        deferred = reconcile();
                    }
                    None
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match receiver.recv() {
                Ok(event) => Some(event),
                Err(_) => return,
            }
        };
        let Some(first) = first else {
            continue;
        };
        let mut latest = first;
        drain_quiet(receiver, &mut latest);
        on_event(latest);
        let mut last_event = Instant::now();
        loop {
            if should_stop() {
                return;
            }
            let remaining = stable_window().saturating_sub(last_event.elapsed());
            if remaining.is_zero() {
                break;
            }
            match receiver.recv_timeout(remaining) {
                Ok(event) => {
                    latest = event;
                    drain_quiet(receiver, &mut latest);
                    on_event(latest);
                    last_event = Instant::now();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        deferred = reconcile();
    }
}

fn drain_quiet(receiver: &Receiver<DeviceEvent>, latest: &mut DeviceEvent) {
    while let Ok(next) = receiver.recv_timeout(Duration::from_millis(120)) {
        *latest = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FallbackPolicy, OutputsConfig, PriorityOutput};
    use nf_devices::{sample_output, DeviceBackend, DeviceEvent, DeviceService, FakeBackend};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    fn output(id: &str, name: &str) -> OutputInfo {
        OutputInfo {
            id: id.to_string(),
            name: name.to_string(),
            builtin: false,
            muted: false,
            mute_writable: true,
        }
    }

    fn builtin(id: &str, name: &str) -> OutputInfo {
        OutputInfo {
            builtin: true,
            ..output(id, name)
        }
    }

    fn prefs(fallback: FallbackPolicy) -> OutputsConfig {
        OutputsConfig {
            fallback,
            ..OutputsConfig::default()
        }
    }

    fn priority(entries: &[(&str, Option<&str>)]) -> Vec<PriorityOutput> {
        entries
            .iter()
            .map(|(name, id)| PriorityOutput {
                name: (*name).to_string(),
                id: id.map(str::to_string),
            })
            .collect()
    }

    fn input<'a>(
        before: &'a [OutputInfo],
        after: &'a [OutputInfo],
        current_before: Option<&'a str>,
        current_after: Option<&'a str>,
        preferences: &'a OutputsConfig,
    ) -> DecisionInput<'a> {
        DecisionInput {
            before,
            after,
            current_before,
            current_after,
            previous: None,
            lost: current_before.filter(|current| {
                before.iter().any(|o| o.id == *current) && !after.iter().any(|o| o.id == *current)
            }),
            preferences,
            survey_active: false,
            user_chose_since: false,
            neutrafi_muted: None,
        }
    }

    #[test]
    fn vanish_table_covers_every_policy() {
        let a = output("a", "Desk Speakers");
        let b = output("b", "Desk B");
        let c = builtin("c", "Built-in Output");
        let before = [a.clone(), b.clone(), c.clone()];
        let after_bc = [b.clone(), c.clone()];

        let mut system = prefs(FallbackPolicy::System);
        let action =
            decide(&input(&before, &after_bc, Some("a"), Some("b"), &system)).expect("notice");
        assert!(
            matches!(action, Action::Notice { ref message } if message.contains("Now playing through Desk B."))
        );

        system.fallback = FallbackPolicy::Priority;
        system.priority = priority(&[("Desk B", None), ("Built-in Output", Some("c"))]);
        let action = decide(&input(&before, &after_bc, Some("a"), Some("b"), &system))
            .expect("priority switch");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

        let builtin_pref = prefs(FallbackPolicy::Builtin);
        let action = decide(&input(
            &before,
            &after_bc,
            Some("a"),
            Some("b"),
            &builtin_pref,
        ))
        .expect("builtin switch");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "c"));

        let mut previous_pref = prefs(FallbackPolicy::Previous);
        let mut previous_input = input(&before, &after_bc, Some("a"), Some("c"), &previous_pref);
        previous_input.previous = Some("b");
        let action = decide(&previous_input).expect("previous switch");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

        // Previous output that vanished too leaves system choice alone.
        let after_c = [c.clone()];
        previous_pref.fallback = FallbackPolicy::Previous;
        let mut both_gone = input(&before, &after_c, Some("a"), Some("c"), &previous_pref);
        both_gone.previous = Some("b");
        both_gone.lost = Some("a");
        let action = decide(&both_gone).expect("system stays");
        assert!(!matches!(action, Action::Switch { .. }));

        let silence = prefs(FallbackPolicy::Silence);
        let action = decide(&input(&before, &after_bc, Some("a"), Some("b"), &silence))
            .expect("silence mute");
        assert!(matches!(action, Action::Mute { ref target_id, .. } if target_id == "b"));
    }

    #[test]
    fn none_connected_leaves_the_system_choice_and_never_switches() {
        let a = output("a", "Desk Speakers");
        let before = [a.clone()];
        let after: [OutputInfo; 0] = [];
        for fallback in [
            FallbackPolicy::System,
            FallbackPolicy::Priority,
            FallbackPolicy::Builtin,
            FallbackPolicy::Previous,
            FallbackPolicy::Silence,
        ] {
            let mut preferences = prefs(fallback);
            preferences.priority = priority(&[("Gone", Some("gone"))]);
            let action = decide(&input(&before, &after, Some("a"), None, &preferences));
            assert!(
                !matches!(
                    action,
                    Some(Action::Switch { .. }) | Some(Action::Mute { .. })
                ),
                "{fallback:?} must not switch or mute with no output"
            );
        }
    }

    #[test]
    fn priority_skips_disconnected_entries_and_two_lost_outputs() {
        let a = output("a", "Desk Speakers");
        let b = output("b", "Desk B");
        let c = output("c", "Desk C");
        let before = [a.clone(), b.clone(), c.clone()];
        let after = [c.clone()];
        let mut preferences = prefs(FallbackPolicy::Priority);
        preferences.priority = priority(&[
            ("Desk A", Some("a")),
            ("Desk B", Some("b")),
            ("Desk C", Some("c")),
        ]);
        let action =
            decide(&input(&before, &after, Some("a"), Some("c"), &preferences)).expect("switch");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "c"));
    }

    #[test]
    fn flicker_under_one_second_does_nothing() {
        // A vanished and returned before the stable observation: before == after.
        let a = output("a", "Desk Speakers");
        let b = output("b", "Desk B");
        let before = [a.clone(), b.clone()];
        let after = before.clone();
        let preferences = prefs(FallbackPolicy::Priority);
        assert_eq!(
            decide(&input(&before, &after, Some("a"), Some("a"), &preferences)),
            None
        );
    }

    #[test]
    fn return_when_reappears_on_and_off() {
        let a = output("a", "Desk Speakers");
        let b = output("b", "Desk B");
        let before = [b.clone()];
        let after = [a.clone(), b.clone()];
        let mut preferences = prefs(FallbackPolicy::Builtin);
        preferences.return_when_reappears = true;
        let mut case = input(&before, &after, Some("b"), Some("b"), &preferences);
        case.lost = Some("a");
        let action = decide(&case).expect("return switch");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "a"));

        preferences.return_when_reappears = false;
        let mut off = input(&before, &after, Some("b"), Some("b"), &preferences);
        off.lost = Some("a");
        assert_eq!(
            decide(&off),
            None,
            "appearing output changes nothing when off"
        );

        preferences.fallback = FallbackPolicy::Priority;
        preferences.priority = priority(&[("Desk Speakers", Some("a"))]);
        preferences.return_when_reappears = true;
        let mut on = input(&before, &after, Some("b"), Some("b"), &preferences);
        on.lost = Some("a");
        let action = decide(&on).expect("return on priority");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "a"));
    }

    #[test]
    fn user_choice_ends_a_pending_return_and_releases_silence() {
        let a = output("a", "Desk Speakers");
        let b = output("b", "Desk B");
        let c = output("c", "Desk C");
        let before = [b.clone(), c.clone()];
        let after = [a.clone(), b.clone(), c.clone()];
        let mut preferences = prefs(FallbackPolicy::Builtin);
        preferences.return_when_reappears = true;
        let mut case = input(&before, &after, Some("c"), Some("c"), &preferences);
        case.lost = Some("a");
        case.user_chose_since = true;
        assert_eq!(decide(&case), None);

        let mut mutable_b = b.clone();
        mutable_b.muted = true;
        let after_with_mute = [a.clone(), mutable_b, c.clone()];
        let mut case = input(
            &before,
            &after_with_mute,
            Some("c"),
            Some("c"),
            &preferences,
        );
        case.lost = Some("a");
        case.user_chose_since = true;
        case.neutrafi_muted = Some("b");
        let action = decide(&case).expect("unmute");
        assert_eq!(
            action,
            Action::Unmute {
                target_id: "b".to_string()
            }
        );
    }

    #[test]
    fn survey_active_defers_every_change() {
        let a = output("a", "Desk Speakers");
        let before = [a.clone()];
        let after = [output("b", "Desk B")];
        let mut preferences = prefs(FallbackPolicy::Priority);
        preferences.priority = priority(&[("Desk B", None)]);
        let mut case = input(&before, &after, Some("a"), Some("b"), &preferences);
        case.survey_active = true;
        assert_eq!(decide(&case), None);
        let silence = prefs(FallbackPolicy::Silence);
        let mut muted = input(&before, &after, Some("a"), Some("b"), &silence);
        muted.survey_active = true;
        assert_eq!(decide(&muted), None);
    }

    #[test]
    fn name_match_uses_id_first_then_unique_exact_name_case_insensitive() {
        let a = output("id-a", "Desk Speakers");
        let duplicate1 = output("dup-1", "Studio");
        let duplicate2 = output("dup-2", "Studio");
        let after = [duplicate1.clone(), duplicate2.clone(), a.clone()];
        let before = [output("lost", "Lost")];

        let mut preferences = prefs(FallbackPolicy::Priority);
        // Without id, exact name works case-insensitively.
        preferences.priority = priority(&[("desk speakers", None)]);
        let mut matching = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
        matching.lost = Some("lost");
        let action = decide(&matching).expect("name match");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "id-a"));

        // Duplicate names are ambiguous without an id.
        preferences.priority = priority(&[("Studio", None)]);
        let mut duplicate = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
        duplicate.lost = Some("lost");
        assert!(!matches!(decide(&duplicate), Some(Action::Switch { .. })));

        // Id wins even when another output has the same name.
        preferences.priority = priority(&[("Studio", Some("dup-2"))]);
        let mut by_id = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
        by_id.lost = Some("lost");
        let action = decide(&by_id).expect("id match");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "dup-2"));

        // A stale id falls back to a unique exact name.
        preferences.priority = priority(&[("Desk Speakers", Some("stale"))]);
        let mut stale = input(&before, &after, Some("lost"), Some("dup-1"), &preferences);
        stale.lost = Some("lost");
        let action = decide(&stale).expect("name fallback");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "id-a"));
    }

    #[test]
    fn priority_higher_new_output_switches_only_when_return_is_on() {
        let a = output("a", "Desk A");
        let b = output("b", "Desk B");
        let before = [a.clone()];
        let after = [a.clone(), b.clone()];
        let mut preferences = prefs(FallbackPolicy::Priority);
        preferences.priority = priority(&[("Desk B", None), ("Desk A", None)]);
        preferences.return_when_reappears = true;
        let action =
            decide(&input(&before, &after, Some("a"), Some("a"), &preferences)).expect("promote");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

        // A lower output appearing does not move.
        let low = output("low", "Desk Low");
        let after_low = [a.clone(), b.clone(), low.clone()];
        preferences.priority = priority(&[("Desk A", None), ("Desk Low", None)]);
        assert_eq!(
            decide(&input(
                &before,
                &after_low,
                Some("a"),
                Some("a"),
                &preferences
            )),
            None
        );

        // Current not listed: listed newly connected stands higher.
        preferences.priority = priority(&[("Desk B", None)]);
        let action = decide(&input(&before, &after, Some("a"), Some("a"), &preferences))
            .expect("unlisted current");
        assert!(matches!(action, Action::Switch { ref target_id, .. } if target_id == "b"));

        preferences.return_when_reappears = false;
        assert_eq!(
            decide(&input(&before, &after, Some("a"), Some("a"), &preferences)),
            None
        );
    }

    #[test]
    fn silence_mute_rules() {
        let a = output("a", "Desk Speakers");
        let before = [a.clone()];

        // Writable, unmuted output: mute and remember ownership.
        let mut b = output("b", "Desk B");
        let after = [b.clone()];
        let preferences = prefs(FallbackPolicy::Silence);
        let action =
            decide(&input(&before, &after, Some("a"), Some("b"), &preferences)).expect("mute");
        assert!(matches!(action, Action::Mute { ref target_id, .. } if target_id == "b"));

        // Already muted: never claim ownership or unmute it later.
        b.muted = true;
        let after_muted = [b.clone()];
        let action = decide(&input(
            &before,
            &after_muted,
            Some("a"),
            Some("b"),
            &preferences,
        ))
        .expect("notice");
        assert!(matches!(action, Action::Notice { .. }));

        // No writable mute: notice only, no Mute action.
        b.muted = false;
        b.mute_writable = false;
        let after_locked = [b.clone()];
        let action = decide(&input(
            &before,
            &after_locked,
            Some("a"),
            Some("b"),
            &preferences,
        ))
        .expect("notice");
        assert!(
            matches!(action, Action::Notice { ref message } if message.contains("no writable mute"))
        );

        // User unmuted Neutrafi's mute themselves: forget it.
        let mut owned = output("b", "Desk B");
        owned.muted = false;
        let before_owned = [owned.clone(), output("c", "Desk C")];
        let after_owned = [owned, output("c", "Desk C")];
        let mut case = input(
            &before_owned,
            &after_owned,
            Some("c"),
            Some("c"),
            &preferences,
        );
        case.neutrafi_muted = Some("b");
        let action = decide(&case).expect("forget");
        assert_eq!(
            action,
            Action::ForgetMute {
                target_id: "b".to_string()
            }
        );

        // Lost output returns with return on: switch back and unmute fallback.
        let lost = output("a", "Desk Speakers");
        let mut fallback_muted = output("b", "Desk B");
        fallback_muted.muted = true;
        let before_return = [fallback_muted];
        let after_return = [lost, before_return[0].clone()];
        let mut preferences = prefs(FallbackPolicy::Silence);
        preferences.return_when_reappears = true;
        let mut case = input(
            &before_return,
            &after_return,
            Some("b"),
            Some("b"),
            &preferences,
        );
        case.lost = Some("a");
        case.neutrafi_muted = Some("b");
        let action = decide(&case).expect("switch and unmute");
        assert!(matches!(
            action,
            Action::Switch { ref target_id, ref unmute, .. }
                if target_id == "a" && unmute.as_deref() == Some("b")
        ));

        // Already muted fallback is never unmuted when the lost output returns.
        case.neutrafi_muted = None;
        let action = decide(&case).expect("switch without unmute");
        assert!(matches!(
            action,
            Action::Switch { ref target_id, ref unmute, .. }
                if target_id == "a" && unmute.is_none()
        ));
    }

    #[test]
    fn priority_table_and_ambiguous_names_are_deterministic() {
        type Case = (
            Vec<(&'static str, Option<&'static str>)>,
            &'static str,
            &'static str,
        );
        let mut table: Vec<Case> = vec![
            (vec![("Desk B", Some("b")), ("Desk C", None)], "b", "Desk B"),
            (vec![("desk c", None)], "c", "Desk C"),
            (vec![("Missing", None), ("Desk C", None)], "c", "Desk C"),
        ];
        let b = output("b", "Desk B");
        let c = output("c", "Desk C");
        let before = [output("a", "Desk A")];
        let after = [b, c];
        let mut preferences = prefs(FallbackPolicy::Priority);
        for (entries, expected_id, expected_name) in table.drain(..) {
            preferences.priority = priority(&entries);
            let action = decide(&input(&before, &after, Some("a"), Some("b"), &preferences))
                .expect("switch");
            match action {
                Action::Switch {
                    target_id,
                    target_name,
                    ..
                } => {
                    assert_eq!(target_id, expected_id);
                    assert_eq!(target_name, expected_name);
                }
                other => panic!("expected switch, got {other:?}"),
            }
        }
    }

    #[derive(Default)]
    struct FakeDriver {
        notices: Arc<Mutex<Vec<String>>>,
        changed: Arc<AtomicBool>,
    }

    impl Driver for FakeDriver {
        fn switch_output(&mut self, service: &DeviceService, target: &str) -> Result<bool, String> {
            service
                .backend()
                .set_default_output(target)
                .map(|()| false)
                .map_err(|error| error.to_string())
        }

        fn changed(&mut self, output: bool, _profile: bool, _volume: bool) {
            if output {
                self.changed.store(true, Ordering::SeqCst);
            }
        }

        fn notice(&mut self, message: &str) {
            self.notices.lock().unwrap().push(message.to_string());
        }
    }

    #[test]
    fn fake_backend_through_the_watcher_switches_to_a_new_higher_priority_output() {
        let mut a = sample_output("dev-a", "Desk A");
        a.is_default_output = true;
        let fake = FakeBackend::with_devices(vec![a]);
        let service = DeviceService::new(Box::new(fake.clone()));
        let monitor = fake.monitor().expect("fake monitor");
        let preferences = OutputsConfig {
            fallback: FallbackPolicy::Priority,
            return_when_reappears: true,
            priority: priority(&[("Desk B", None), ("Desk A", None)]),
            ..OutputsConfig::default()
        };
        let state = WatcherState {
            baseline: observe(&service),
            ..WatcherState::default()
        };
        let notices = Arc::new(Mutex::new(Vec::new()));
        let changed = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let notices = Arc::clone(&notices);
            let changed = Arc::clone(&changed);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut driver = FakeDriver { notices, changed };
                let mut state = state;
                crate::output_fallback::watch_loop(
                    &monitor.receiver,
                    || Duration::from_millis(50),
                    |_| {},
                    || reconcile_state(&mut state, &service, &preferences, false, &mut driver),
                    || false,
                    || stop.load(Ordering::SeqCst),
                );
            })
        };
        fake.add_device(sample_output("dev-b", "Desk B"));
        fake.emit(DeviceEvent::Devices);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if fake.default_output_uid().unwrap().as_deref() == Some("dev-b")
                && changed.load(Ordering::SeqCst)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::SeqCst);
        fake.emit(DeviceEvent::Devices);
        thread.join().expect("watcher thread");
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));
        assert!(changed.load(Ordering::SeqCst));
        let notices = notices.lock().unwrap();
        assert!(
            notices
                .iter()
                .any(|message| message.contains("Desk B connected")),
            "{notices:?}"
        );
    }

    /// A service on a fake backend with the system's own switching done by hand.
    fn fake_with(outputs: &[(&str, &str)]) -> (FakeBackend, DeviceService, WatcherState) {
        let mut devices: Vec<_> = outputs
            .iter()
            .map(|(id, name)| sample_output(id, name))
            .collect();
        devices[0].is_default_output = true;
        let fake = FakeBackend::with_devices(devices);
        let service = DeviceService::new(Box::new(fake.clone()));
        let state = WatcherState {
            baseline: observe(&service),
            ..WatcherState::default()
        };
        (fake, service, state)
    }

    fn priority_with_return(entries: &[(&str, Option<&str>)]) -> OutputsConfig {
        OutputsConfig {
            fallback: FallbackPolicy::Priority,
            return_when_reappears: true,
            priority: priority(entries),
            ..OutputsConfig::default()
        }
    }

    #[test]
    fn a_monitor_that_wakes_up_does_not_take_the_sound_from_a_higher_output() {
        let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A")]);
        let preferences = priority_with_return(&[("Desk A", None), ("Monitor", None)]);
        let mut driver = FakeDriver::default();
        fake.add_device(sample_output("dev-m", "Monitor"));
        fake.set_default_output("dev-m").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));

        // An output outside the list stays where the system put the sound.
        fake.add_device(sample_output("dev-x", "Headphones"));
        fake.set_default_output("dev-x").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-x"));

        // A change between two known outputs is the user's own choice.
        fake.set_default_output("dev-m").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-m"));
    }

    #[test]
    fn an_output_the_system_jumps_to_does_not_end_the_return() {
        let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A"), ("dev-b", "Desk B")]);
        let preferences = OutputsConfig {
            return_when_reappears: true,
            ..OutputsConfig::default()
        };
        let mut driver = FakeDriver::default();
        fake.remove_device("dev-a");
        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        fake.add_device(sample_output("dev-c", "Desk C"));
        fake.set_default_output("dev-c").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        fake.add_device(sample_output("dev-a", "Desk A"));
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));
    }

    #[test]
    fn after_moving_up_the_list_a_lower_lost_output_does_not_pull_it_down() {
        let (fake, service, mut state) = fake_with(&[("dev-low", "Low"), ("dev-x", "Other")]);
        let preferences = priority_with_return(&[("Top", None), ("Low", None)]);
        let mut driver = FakeDriver::default();
        fake.remove_device("dev-low");
        fake.set_default_output("dev-x").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        fake.add_device(sample_output("dev-top", "Top"));
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(
            fake.default_output_uid().unwrap().as_deref(),
            Some("dev-top")
        );
        fake.add_device(sample_output("dev-low", "Low"));
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(
            fake.default_output_uid().unwrap().as_deref(),
            Some("dev-top")
        );
    }

    #[test]
    fn survey_defers_the_decision_and_decides_again_when_it_ends() {
        let mut a = sample_output("dev-a", "Desk A");
        a.is_default_output = true;
        let fake = FakeBackend::with_devices(vec![a]);
        let service = DeviceService::new(Box::new(fake.clone()));
        let preferences = OutputsConfig {
            fallback: FallbackPolicy::Priority,
            return_when_reappears: true,
            priority: priority(&[("Desk B", None), ("Desk A", None)]),
            ..OutputsConfig::default()
        };
        let mut state = WatcherState {
            baseline: observe(&service),
            ..WatcherState::default()
        };
        fake.add_device(sample_output("dev-b", "Desk B"));
        let mut driver = FakeDriver::default();
        assert!(reconcile_state(
            &mut state,
            &service,
            &preferences,
            true,
            &mut driver
        ));
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));
        assert!(driver.notices.lock().unwrap().is_empty());

        assert!(!reconcile_state(
            &mut state,
            &service,
            &preferences,
            false,
            &mut driver
        ));
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));
        assert!(driver.changed.load(Ordering::SeqCst));
        assert!(driver
            .notices
            .lock()
            .unwrap()
            .iter()
            .any(|message| message.contains("Desk B connected")));
    }

    fn follow_off() -> OutputsConfig {
        OutputsConfig {
            follow_system_output: false,
            ..OutputsConfig::default()
        }
    }

    #[test]
    fn follow_system_on_leaves_system_changes_alone() {
        let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A"), ("dev-b", "Desk B")]);
        let preferences = OutputsConfig::default();
        let mut driver = FakeDriver::default();
        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));
        assert!(driver.notices.lock().unwrap().is_empty());
    }

    #[test]
    fn follow_system_off_switches_back_to_the_chosen_output() {
        let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A"), ("dev-b", "Desk B")]);
        let preferences = follow_off();
        let mut driver = FakeDriver::default();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));

        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));
        assert_eq!(state.follow_switch_backs.len(), 1);
        assert!(driver
            .notices
            .lock()
            .unwrap()
            .iter()
            .any(|message| message.contains("The system changed the output")));

        // The switch Neutrafi made itself is the new baseline.
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(state.follow_switch_backs.len(), 1);
        assert_eq!(state.previous.as_deref(), Some("dev-a"));
    }

    #[test]
    fn follow_system_off_uses_fallback_when_chosen_is_gone() {
        let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A"), ("dev-b", "Desk B")]);
        let preferences = follow_off();
        let mut driver = FakeDriver::default();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);

        fake.remove_device("dev-a");
        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));
        assert_eq!(state.previous.as_deref(), Some("dev-a"));

        // Return is off: the chosen output coming back does not switch.
        fake.add_device(sample_output("dev-a", "Desk A"));
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));

        // Return is on: it switches back when the chosen output reappears.
        let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A"), ("dev-b", "Desk B")]);
        let mut preferences = follow_off();
        preferences.return_when_reappears = true;
        let mut driver = FakeDriver::default();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        fake.remove_device("dev-a");
        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        fake.add_device(sample_output("dev-a", "Desk A"));
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));
    }

    #[test]
    fn follow_system_off_stops_after_three_switch_backs_and_one_notice() {
        let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A"), ("dev-b", "Desk B")]);
        let preferences = follow_off();
        let mut driver = FakeDriver::default();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);

        for _ in 0..3 {
            fake.set_default_output("dev-b").unwrap();
            reconcile_state(&mut state, &service, &preferences, false, &mut driver);
            assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));
        }
        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));
        let stopped = driver
            .notices
            .lock()
            .unwrap()
            .iter()
            .filter(|message| message.contains("stopped switching back"))
            .count();
        assert_eq!(stopped, 1);

        // Further system changes stay stopped and do not repeat the notice.
        fake.set_default_output("dev-a").unwrap();
        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));
        assert_eq!(
            driver
                .notices
                .lock()
                .unwrap()
                .iter()
                .filter(|message| message.contains("stopped switching back"))
                .count(),
            1
        );

        // A new choice by the person resets the guard.
        fake.set_default_output("dev-a").unwrap();
        state.note_user_choice(observe(&service), false);
        fake.set_default_output("dev-b").unwrap();
        reconcile_state(&mut state, &service, &preferences, false, &mut driver);
        assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));
    }
}
