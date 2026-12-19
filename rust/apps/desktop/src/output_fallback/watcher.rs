use super::{
    decide, Action, DecisionInput, DeviceService, Instant, OutputInfo, OutputsConfig, Transport,
    FOLLOW_BACK_LIMIT, FOLLOW_BACK_STOPPED, FOLLOW_BACK_WINDOW,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Observation {
    pub(super) outputs: Vec<OutputInfo>,
    pub(super) current: Option<String>,
}

impl Observation {
    pub(super) fn output(&self, id: &str) -> Option<&OutputInfo> {
        self.outputs.iter().find(|output| output.id == id)
    }
}

pub(crate) fn observe(service: &DeviceService) -> Option<Observation> {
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
    pub(super) baseline: Option<Observation>,
    pub(super) previous: Option<String>,
    pub(super) pending_lost: Option<String>,
    pub(super) muted_by_us: Option<String>,
    pub(super) follow_system_output: Option<bool>,
    pub(super) follow_switch_backs: Vec<Instant>,
    pub(super) follow_suspended: bool,
}

impl WatcherState {
    pub(super) fn reset_follow_guard(&mut self) {
        self.follow_switch_backs.clear();
        self.follow_suspended = false;
    }

    pub(super) fn note_user_choice(&mut self, fresh: Option<Observation>, follow_system: bool) {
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
pub(super) fn infer_user_chose(before: &Observation, after: &Observation) -> bool {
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

pub(super) fn release_mute(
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
