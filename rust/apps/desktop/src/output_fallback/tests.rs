use super::*;
use crate::config::{FallbackPolicy, OutputsConfig, PriorityOutput};
use nf_devices::{sample_output, DeviceBackend, DeviceEvent, DeviceService, FakeBackend};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) fn output(id: &str, name: &str) -> OutputInfo {
    OutputInfo {
        id: id.to_string(),
        name: name.to_string(),
        builtin: false,
        muted: false,
        mute_writable: true,
    }
}

pub(crate) fn builtin(id: &str, name: &str) -> OutputInfo {
    OutputInfo {
        builtin: true,
        ..output(id, name)
    }
}

pub(super) fn prefs(fallback: FallbackPolicy) -> OutputsConfig {
    OutputsConfig {
        fallback,
        ..OutputsConfig::default()
    }
}

pub(crate) fn priority(entries: &[(&str, Option<&str>)]) -> Vec<PriorityOutput> {
    entries
        .iter()
        .map(|(name, id)| PriorityOutput {
            name: (*name).to_string(),
            id: id.map(str::to_string),
        })
        .collect()
}

pub(crate) fn input<'a>(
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

mod decide_cases;

#[derive(Default)]
pub(super) struct FakeDriver {
    pub(super) notices: Arc<Mutex<Vec<String>>>,
    pub(super) changed: Arc<AtomicBool>,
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

mod user_choice_cases;
mod watcher_actions;
mod watcher_cases;

/// A service on a fake backend with the system's own switching done by hand.
pub(super) fn fake_with(outputs: &[(&str, &str)]) -> (FakeBackend, DeviceService, WatcherState) {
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

pub(super) fn priority_with_return(entries: &[(&str, Option<&str>)]) -> OutputsConfig {
    OutputsConfig {
        fallback: FallbackPolicy::Priority,
        return_when_reappears: true,
        priority: priority(entries),
        ..OutputsConfig::default()
    }
}

mod follow_cases;
