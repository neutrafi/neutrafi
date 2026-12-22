//! The worker's decisions: when to read the settings file, when to check the
//! app's lock, and what the chain should play. Platform-neutral; the worker
//! thread only calls [`Supervisor::tick`].
//!
//! Playing needs three things at once: settings that were accepted, a running
//! app, and a `process` flag set in the settings. Otherwise the last accepted
//! settings go out with `process` off, and the chain fades to a dry copy.
//!
//! The same passes report what the effect is really doing to `state\<key>.json`
//! for the app: lock and format, settings accepted or refused, processing
//! start and stop, a fault, clip count at most once a second, and unlock.

use crate::format::{route, Route};
use crate::liveness::{app_running, LockProbe, LockState};
use crate::log::EventLog;
use crate::settings::{idle_params, validate_for_rate, FileSettings, SettingsError, Stamp};
use crate::state::StateSink;
use nf_audio_windows::state::{EffectState, SettingsStatus, STATE_VERSION};
use nf_live::{LiveChainPublisher, LiveParams};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often the worker wakes. Settings changes are seen within one tick.
pub const TICK: Duration = Duration::from_millis(100);
/// How often the app's lock is checked.
pub const LIVENESS_EVERY: Duration = Duration::from_millis(250);
/// Shortest interval between state writes that carry a changed clip count.
pub const CLIP_REPORT_EVERY: Duration = Duration::from_secs(1);
/// Fault text the state file carries after an audio-path panic.
pub const FAULT_TEXT: &str = "processing fault";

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
    channels: u16,
    block_frames: u32,
    /// The last accepted settings. `generation` counts accepted changes.
    good: Option<LiveParams>,
    generation: u64,
    /// Whether the file on disk is the accepted one.
    usable: bool,
    /// The file last read. Not set for one that could not be opened.
    stamp: Option<Stamp>,
    /// The file the report is about: the one last read or refused.
    reported_stamp: Option<Stamp>,
    /// Whether the last read could not open the file.
    unreadable: bool,
    /// Kind of the last refusal, when the file on disk is not usable.
    refusal: Option<String>,
    alive: Option<bool>,
    next_probe: Option<Instant>,
    /// The (generation, playing) pair the chain was last given.
    published: Option<(u64, bool)>,
    /// Whether the chain is actually processing after the last successful publish.
    playing: bool,
    /// The last error logged, so a repeated error is logged once.
    error: Option<String>,
    /// Set by the audio callback or a worker panic; sound passes through until restart.
    fault: Arc<AtomicBool>,
    local_fault: bool,
    /// Clip count the chain has reached.
    clips: Arc<AtomicU32>,
    reported_clips: u32,
    last_clip_report: Option<Instant>,
    /// `state\<key>.json` writer.
    state: Box<dyn StateSink>,
    reported: Option<EffectState>,
    state_error: Option<String>,
}

impl<S, P, K, L> Supervisor<S, P, K, L>
where
    S: SettingsSource,
    P: LockProbe,
    K: ParamSink,
    L: EventLog,
{
    /// `accepted` is `Some` only when the settings read at lock time passed
    /// validation; the chain was built with `process` off either way. `refusal`
    /// names the kind of the failed read, if there was one.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: S,
        probe: P,
        sink: K,
        log: L,
        rate: u32,
        channels: u16,
        block_frames: u32,
        accepted: Option<LiveParams>,
        stamp: Option<Stamp>,
        refusal: Option<String>,
        fault: Arc<AtomicBool>,
        clips: Arc<AtomicU32>,
        state: Box<dyn StateSink>,
    ) -> Self {
        let generation = u64::from(accepted.is_some());
        Self {
            source,
            probe,
            sink,
            log,
            rate,
            channels,
            block_frames,
            usable: accepted.is_some(),
            good: accepted,
            generation,
            stamp,
            reported_stamp: stamp,
            unreadable: false,
            refusal,
            alive: None,
            next_probe: None,
            published: Some((generation, false)),
            playing: false,
            error: None,
            fault,
            local_fault: false,
            clips,
            reported_clips: 0,
            last_clip_report: None,
            state,
            reported: None,
            state_error: None,
        }
    }

    /// One pass of the worker: settings, then the app's lock, then the chain
    /// and the state file.
    pub fn tick(&mut self, now: Instant) {
        self.check_settings();
        self.check_app(now);
        self.publish();
        self.report_state(now);
    }

    /// Marks a worker-side panic as a fault; the next tick reports it.
    pub fn note_fault(&mut self) {
        self.local_fault = true;
    }

    /// The worker stopped: the stream unlocked. Writes the unlocked state.
    pub fn unlock(&mut self) {
        let state = self.desired_state(false, false);
        self.write_state(&state);
    }

    fn faulted(&self) -> bool {
        self.local_fault || self.fault.load(Ordering::Acquire)
    }

    fn check_settings(&mut self) {
        let stamp = self.source.stamp();
        if stamp == self.stamp {
            return;
        }
        let loaded = self
            .source
            .read()
            .and_then(|params| validate_for_rate(&params, self.rate).map(|()| params));
        // Another program, such as a virus scanner, can hold the new file for a moment. It is
        // read again on the next tick, and only a second failure changes what plays.
        if matches!(loaded, Err(SettingsError::Unreadable)) {
            if !std::mem::replace(&mut self.unreadable, true) {
                return;
            }
        } else {
            self.stamp = stamp;
            self.unreadable = false;
        }
        self.reported_stamp = stamp;
        match loaded {
            Ok(params) => {
                self.good = Some(params);
                self.generation += 1;
                self.usable = true;
                self.refusal = None;
                self.error = None;
                // A fresh accepted file is the app's Restart: clear a fault and try again.
                self.fault.store(false, Ordering::Release);
                self.local_fault = false;
                self.log
                    .event(&format!("settings loaded from {}", self.source.name()));
            }
            Err(error) => {
                self.usable = false;
                self.refusal = Some(error.kind());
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
        let playing = self.usable && self.alive == Some(true) && base_playing && !self.faulted();
        let want = (self.generation, playing);
        if self.published == Some(want) {
            self.playing = playing;
            return;
        }
        let mut params = self.good.clone().unwrap_or_else(idle_params);
        params.process = playing;
        match self.sink.publish(&params) {
            Ok(()) => {
                self.published = Some(want);
                self.playing = playing;
            }
            Err(error) => self.report(format!("could not give the chain its settings: {error}")),
        }
    }

    fn report_state(&mut self, now: Instant) {
        let clips_now = self.clips.load(Ordering::Relaxed);
        if clips_now != self.reported_clips
            && self
                .last_clip_report
                .is_none_or(|at| now.duration_since(at) >= CLIP_REPORT_EVERY)
        {
            self.reported_clips = clips_now;
            self.last_clip_report = Some(now);
        }
        let state = self.desired_state(true, true);
        self.write_state(&state);
    }

    fn desired_state(&self, locked: bool, processing_allowed: bool) -> EffectState {
        let faulted = self.faulted();
        let corrects = route(self.channels) == Route::FrontPair;
        let settings = if self.usable && self.good.is_some() {
            SettingsStatus::Accepted
        } else if self.refusal.is_some() {
            SettingsStatus::Refused
        } else {
            SettingsStatus::None
        };
        EffectState {
            version: STATE_VERSION,
            locked,
            processing: locked && processing_allowed && self.playing && corrects && !faulted,
            sample_rate: Some(self.rate),
            channels: Some(self.channels),
            block_frames: Some(self.block_frames),
            settings,
            settings_stamp: self.reported_stamp.map(Stamp::tag),
            settings_error: self.refusal.clone(),
            fault: faulted.then(|| FAULT_TEXT.to_string()),
            clips: self.reported_clips,
        }
    }

    fn write_state(&mut self, state: &EffectState) {
        if self.reported.as_ref() == Some(state) {
            return;
        }
        match self.state.write_state(state) {
            Ok(()) => {
                self.reported = Some(state.clone());
                self.state_error = None;
            }
            Err(error) => {
                if self.state_error.as_deref() != Some(error.as_str()) {
                    self.log
                        .event(&format!("could not write the effect state: {error}"));
                    self.state_error = Some(error);
                }
            }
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
