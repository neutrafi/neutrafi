//! The worker's decisions: when to read the settings file, when to check the
//! app's lock, and what the chain should play. Platform-neutral; the worker
//! thread only calls [`Supervisor::tick`].
//!
//! Playing needs three things at once: settings that were accepted, a running
//! app, and a `process` flag set in the settings. Otherwise the last accepted
//! settings go out with `process` off, and the chain fades to a dry copy.

use crate::liveness::{app_running, LockProbe, LockState};
use crate::log::EventLog;
use crate::settings::{idle_params, validate_for_rate, FileSettings, SettingsError, Stamp};
use nf_live::{LiveChainPublisher, LiveParams};
use std::time::{Duration, Instant};

/// How often the worker wakes. Settings changes are seen within one tick.
pub const TICK: Duration = Duration::from_millis(100);
/// How often the app's lock is checked.
pub const LIVENESS_EVERY: Duration = Duration::from_millis(250);

/// Where the settings come from.
pub trait SettingsSource: Send {
    fn name(&self) -> String;
    fn stamp(&self) -> Option<Stamp>;
    fn read(&self) -> Result<LiveParams, SettingsError>;
}

impl SettingsSource for FileSettings {
    fn name(&self) -> String {
        FileSettings::name(self)
    }

    fn stamp(&self) -> Option<Stamp> {
        FileSettings::stamp(self)
    }

    fn read(&self) -> Result<LiveParams, SettingsError> {
        FileSettings::read(self)
    }
}

/// Where the chain's parameters go.
pub trait ParamSink: Send {
    fn publish(&mut self, params: &LiveParams) -> Result<(), String>;
}

impl ParamSink for LiveChainPublisher {
    fn publish(&mut self, params: &LiveParams) -> Result<(), String> {
        LiveChainPublisher::publish(self, params)
    }
}

pub struct Supervisor<S, P, K, L> {
    source: S,
    probe: P,
    sink: K,
    log: L,
    rate: u32,
    /// The last accepted settings. `generation` counts accepted changes.
    good: Option<LiveParams>,
    generation: u64,
    /// Whether the file on disk is the accepted one.
    usable: bool,
    stamp: Option<Stamp>,
    alive: Option<bool>,
    next_probe: Option<Instant>,
    /// The (generation, playing) pair the chain was last given.
    published: Option<(u64, bool)>,
    /// The last error logged, so a repeated error is logged once.
    error: Option<String>,
}

impl<S, P, K, L> Supervisor<S, P, K, L>
where
    S: SettingsSource,
    P: LockProbe,
    K: ParamSink,
    L: EventLog,
{
    /// Starts from the settings the chain was built with. `accepted` is `Some`
    /// only when the settings read at that moment passed validation; the chain
    /// was built with `process` off either way.
    pub fn new(
        source: S,
        probe: P,
        sink: K,
        log: L,
        rate: u32,
        accepted: Option<LiveParams>,
        stamp: Option<Stamp>,
    ) -> Self {
        let generation = u64::from(accepted.is_some());
        Self {
            source,
            probe,
            sink,
            log,
            rate,
            usable: accepted.is_some(),
            good: accepted,
            generation,
            stamp,
            alive: None,
            next_probe: None,
            published: Some((generation, false)),
            error: None,
        }
    }

    /// One pass of the worker: settings, then the app's lock, then the chain.
    pub fn tick(&mut self, now: Instant) {
        self.check_settings();
        self.check_app(now);
        self.publish();
    }

    fn check_settings(&mut self) {
        let stamp = self.source.stamp();
        if stamp == self.stamp {
            return;
        }
        self.stamp = stamp;
        let loaded = self
            .source
            .read()
            .and_then(|params| validate_for_rate(&params, self.rate).map(|()| params));
        match loaded {
            Ok(params) => {
                self.good = Some(params);
                self.generation += 1;
                self.usable = true;
                self.error = None;
                self.log
                    .event(&format!("settings loaded from {}", self.source.name()));
            }
            Err(error) => {
                self.usable = false;
                let text = format!("{}: {}", self.source.name(), error.describe());
                self.report(text);
            }
        }
    }

    fn check_app(&mut self, now: Instant) {
        if self.next_probe.is_some_and(|due| now < due) {
            return;
        }
        self.next_probe = Some(now + LIVENESS_EVERY);
        let state = self.probe.probe();
        let running = app_running(state);
        if self.alive != Some(running) {
            self.alive = Some(running);
            self.log.event(&app_text(running, state));
        }
    }

    fn publish(&mut self) {
        let base_playing = self.good.as_ref().is_some_and(|params| params.process);
        let playing = self.usable && self.alive == Some(true) && base_playing;
        let want = (self.generation, playing);
        if self.published == Some(want) {
            return;
        }
        let mut params = self.good.clone().unwrap_or_else(idle_params);
        params.process = playing;
        match self.sink.publish(&params) {
            Ok(()) => self.published = Some(want),
            Err(error) => self.report(format!("could not give the chain its settings: {error}")),
        }
    }

    /// Logs `text` unless the same text was the last error logged.
    fn report(&mut self, text: String) {
        if self.error.as_deref() != Some(text.as_str()) {
            self.log.event(&text);
            self.error = Some(text);
        }
    }
}

fn app_text(running: bool, state: LockState) -> String {
    if running {
        "app running: settings active".to_string()
    } else {
        format!(
            "app not running ({}): sound passes through",
            state.describe()
        )
    }
}

#[cfg(test)]
mod tests;
