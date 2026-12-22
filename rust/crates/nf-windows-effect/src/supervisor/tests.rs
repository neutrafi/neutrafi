//! Supervisor decisions with fake settings, lock, sink and log.

use super::*;
use crate::fixtures::params;
use crate::state::StateSink;
use nf_audio_windows::state::{EffectState, SettingsStatus};
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Shared {
    stamp: Option<Stamp>,
    read: Option<Result<LiveParams, SettingsError>>,
    lock: Option<LockState>,
    published: Vec<(bool, u32)>,
    publish_error: Option<String>,
    log: Vec<String>,
    states: Vec<EffectState>,
    state_error: Option<String>,
    clips: Arc<AtomicU32>,
    fault: Arc<AtomicBool>,
}

#[derive(Clone)]
struct Fakes(Arc<Mutex<Shared>>);

impl Fakes {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Shared {
            lock: Some(LockState::Held),
            clips: Arc::new(AtomicU32::new(0)),
            fault: Arc::new(AtomicBool::new(false)),
            ..Shared::default()
        })))
    }
    fn with<R>(&self, f: impl FnOnce(&mut Shared) -> R) -> R {
        f(&mut self.0.lock().expect("lock"))
    }
    fn set_file(&self, read: Result<LiveParams, SettingsError>, len: u64) {
        self.with(|s| {
            s.read = Some(read);
            s.stamp = Some(Stamp {
                len,
                modified: None,
            });
        });
    }
    fn remove_file(&self) {
        self.with(|s| {
            s.read = Some(Err(SettingsError::Missing));
            s.stamp = None;
        });
    }
    fn lines(&self) -> Vec<String> {
        self.with(|s| s.log.clone())
    }
    fn published(&self) -> Vec<(bool, u32)> {
        self.with(|s| s.published.clone())
    }
    fn states(&self) -> Vec<EffectState> {
        self.with(|s| s.states.clone())
    }
    fn last_state(&self) -> Option<EffectState> {
        self.with(|s| s.states.last().cloned())
    }
    fn clips(&self) -> Arc<AtomicU32> {
        self.with(|s| Arc::clone(&s.clips))
    }
    fn fault(&self) -> Arc<AtomicBool> {
        self.with(|s| Arc::clone(&s.fault))
    }
}

impl StateSink for Fakes {
    fn write_state(&mut self, state: &EffectState) -> Result<(), String> {
        self.with(|s| {
            if let Some(error) = s.state_error.clone() {
                return Err(error);
            }
            s.states.push(state.clone());
            Ok(())
        })
    }
}

impl SettingsSource for Fakes {
    fn name(&self) -> String {
        "absent.json".to_string()
    }
    fn stamp(&self) -> Option<Stamp> {
        self.with(|s| s.stamp)
    }
    fn read(&self) -> Result<LiveParams, SettingsError> {
        self.with(|s| s.read.clone().unwrap_or(Err(SettingsError::Missing)))
    }
}

impl LockProbe for Fakes {
    fn probe(&self) -> LockState {
        self.with(|s| s.lock.unwrap_or(LockState::Missing))
    }
}

impl ParamSink for Fakes {
    fn publish(&mut self, params: &LiveParams) -> Result<(), String> {
        self.with(|s| {
            if let Some(error) = s.publish_error.clone() {
                return Err(error);
            }
            // The gain field records which settings went out: 0 for idle, 1 for the good file.
            s.published
                .push((params.process, u32::from(params.eq.preamp_db < -3.0)));
            Ok(())
        })
    }
}

impl EventLog for Fakes {
    fn event(&self, text: &str) {
        self.with(|s| s.log.push(text.to_string()));
    }
}

type Test = Supervisor<Fakes, Fakes, Fakes, Fakes>;

fn supervisor(fakes: &Fakes) -> Test {
    Supervisor::new(
        fakes.clone(),
        fakes.clone(),
        fakes.clone(),
        fakes.clone(),
        48_000,
        2,
        512,
        None,
        None,
        None,
        fakes.fault(),
        fakes.clips(),
        Box::new(fakes.clone()),
    )
}

/// Runs ticks at `millis` milliseconds after `base`.
fn tick_at(test: &mut Test, base: Instant, millis: u64) {
    test.tick(base + Duration::from_millis(millis));
}

fn good() -> LiveParams {
    params(true, -6.0)
}

#[test]
fn without_a_settings_file_nothing_plays_even_with_the_app_running() {
    let fakes = Fakes::new();
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    for step in 0..20 {
        tick_at(&mut test, base, step * 100);
    }
    assert!(fakes.published().is_empty());
}

#[test]
fn a_good_file_plays_while_the_app_runs() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    assert_eq!(fakes.published(), vec![(true, 1)]);
    assert!(fakes
        .lines()
        .iter()
        .any(|line| line.contains("settings loaded")));
}

#[test]
fn the_chain_goes_dry_within_a_second_of_the_app_leaving() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    fakes.with(|s| s.lock = Some(LockState::Free));
    let released = 300;
    let mut went_dry_at = None;
    for step in 1..=20 {
        let millis = released + step * 100;
        tick_at(&mut test, base, millis);
        if fakes.published().last() == Some(&(false, 1)) && went_dry_at.is_none() {
            went_dry_at = Some(millis);
        }
    }
    let at = went_dry_at.expect("dry");
    assert!(at - released <= 1_000, "dry after {} ms", at - released);
}

#[test]
fn the_last_good_settings_go_out_dry_when_the_file_breaks() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    fakes.set_file(Err(SettingsError::BadJson), 11);
    tick_at(&mut test, base, 100);
    assert_eq!(fakes.published().last(), Some(&(false, 1)));
    let lines = fakes.lines();
    assert!(lines
        .iter()
        .any(|line| line.contains("settings file is not valid JSON")));
}

#[test]
fn a_file_of_another_version_passes_sound_through_and_says_so() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    assert_eq!(fakes.published(), vec![(true, 1)]);
    // A newer app writes while this effect is still loaded.
    fakes.set_file(Err(SettingsError::WrongVersion), 11);
    tick_at(&mut test, base, 100);
    assert_eq!(fakes.published().last(), Some(&(false, 1)));
    let state = fakes.last_state().expect("state");
    assert!(!state.processing);
    assert_eq!(state.settings_error.as_deref(), Some("wrong_version"));
}

#[test]
fn a_file_another_program_holds_is_read_again_without_a_change_on_disk() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);

    // A virus scanner has the new file open for one tick: the sound does not change.
    fakes.set_file(Err(SettingsError::Unreadable), 11);
    tick_at(&mut test, base, 100);
    fakes.set_file(Ok(good()), 11);
    tick_at(&mut test, base, 200);
    assert_eq!(fakes.published(), vec![(true, 1), (true, 1)]);

    // It stays unreadable: that is refused, and still read again.
    fakes.set_file(Err(SettingsError::Unreadable), 12);
    tick_at(&mut test, base, 300);
    tick_at(&mut test, base, 400);
    let state = fakes.last_state().expect("state");
    assert_eq!(state.settings_error.as_deref(), Some("unreadable"));
    assert_eq!(
        state.settings_stamp.as_deref(),
        Some("c:0"),
        "the app must see that the refusal is about its new file"
    );
    assert!(!state.processing);
    fakes.set_file(Ok(good()), 12);
    tick_at(&mut test, base, 500);
    assert!(fakes.last_state().expect("state").processing);
}

#[test]
fn a_repeated_error_is_logged_once() {
    let fakes = Fakes::new();
    fakes.set_file(Err(SettingsError::WrongVersion), 5);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    fakes.set_file(Err(SettingsError::WrongVersion), 6);
    tick_at(&mut test, base, 100);
    fakes.set_file(Err(SettingsError::WrongVersion), 7);
    tick_at(&mut test, base, 200);
    let count = fakes
        .lines()
        .iter()
        .filter(|line| line.contains("unsupported version"))
        .count();
    assert_eq!(count, 1);
}

#[test]
fn a_removed_file_stops_playing() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    fakes.remove_file();
    tick_at(&mut test, base, 100);
    assert_eq!(fakes.published().last(), Some(&(false, 1)));
}

#[test]
fn a_file_that_arrives_later_is_picked_up() {
    let fakes = Fakes::new();
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    assert!(fakes.published().is_empty());
    fakes.set_file(Ok(good()), 20);
    tick_at(&mut test, base, 100);
    assert_eq!(fakes.published(), vec![(true, 1)]);
}

#[test]
fn an_app_that_is_not_running_keeps_the_chain_dry() {
    let fakes = Fakes::new();
    fakes.with(|s| s.lock = Some(LockState::Missing));
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    assert_eq!(fakes.published(), vec![(false, 1)]);
    assert!(fakes
        .lines()
        .iter()
        .any(|line| line.contains("app not running (lock file missing)")));
}

#[test]
fn an_unknown_lock_state_counts_as_not_running() {
    let fakes = Fakes::new();
    fakes.with(|s| s.lock = Some(LockState::Unknown));
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    tick_at(&mut test, Instant::now(), 0);
    assert_eq!(fakes.published(), vec![(false, 1)]);
}

#[test]
fn a_refused_publish_is_retried_and_logged_once() {
    let fakes = Fakes::new();
    fakes.with(|s| s.publish_error = Some("bank rejected".to_string()));
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    for step in 0..5 {
        tick_at(&mut test, base, step * 100);
    }
    assert!(fakes.published().is_empty());
    let count = fakes
        .lines()
        .iter()
        .filter(|line| line.contains("could not give the chain"))
        .count();
    assert_eq!(count, 1);
    fakes.with(|s| s.publish_error = None);
    tick_at(&mut test, base, 500);
    assert_eq!(fakes.published(), vec![(true, 1)]);
}

#[test]
fn an_accepted_start_publishes_nothing_until_the_app_is_seen() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let accepted = Some(good());
    let stamp = Some(Stamp {
        len: 10,
        modified: None,
    });
    let mut test = Supervisor::new(
        fakes.clone(),
        fakes.clone(),
        fakes.clone(),
        fakes.clone(),
        48_000,
        2,
        512,
        accepted,
        stamp,
        None,
        fakes.fault(),
        fakes.clips(),
        Box::new(fakes.clone()),
    );
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    // The chain was built dry and is only now told to play: one publish, no reload.
    assert_eq!(fakes.published(), vec![(true, 1)]);
    assert!(!fakes
        .lines()
        .iter()
        .any(|line| line.contains("settings loaded")));
}

#[test]
fn state_reports_lock_ready_live_and_unlock() {
    let fakes = Fakes::new();
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    let ready = fakes.last_state().expect("locked state");
    assert!(ready.locked && !ready.processing);
    assert_eq!(ready.sample_rate, Some(48_000));
    assert_eq!(ready.channels, Some(2));
    assert_eq!(ready.block_frames, Some(512));
    assert_eq!(ready.settings, SettingsStatus::None);

    fakes.set_file(Ok(good()), 10);
    tick_at(&mut test, base, 100);
    let live = fakes.last_state().expect("live state");
    assert!(live.locked && live.processing);
    assert_eq!(live.settings, SettingsStatus::Accepted);
    assert_eq!(live.settings_stamp.as_deref(), Some("a:0"));

    test.unlock();
    let unlocked = fakes.last_state().expect("unlocked state");
    assert!(!unlocked.locked && !unlocked.processing);
}

#[test]
fn a_format_that_passes_through_is_not_reported_as_processing() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    test.channels = 1;
    test.tick(Instant::now());
    let state = fakes.last_state().expect("state");
    assert!(state.locked);
    assert!(!state.processing, "mono passes through: {state:?}");
}

#[test]
fn a_refused_file_is_reported_with_its_kind_and_stamp() {
    let fakes = Fakes::new();
    fakes.set_file(Err(SettingsError::BadJson), 11);
    let mut test = supervisor(&fakes);
    tick_at(&mut test, Instant::now(), 0);
    let state = fakes.last_state().expect("state");
    assert_eq!(state.settings, SettingsStatus::Refused);
    assert_eq!(state.settings_error.as_deref(), Some("bad_json"));
    assert_eq!(state.settings_stamp.as_deref(), Some("b:0"));
    assert!(!state.processing);
}

#[test]
fn a_fault_stops_processing_and_is_reported_once() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    assert_eq!(fakes.published(), vec![(true, 1)]);
    fakes.fault().store(true, Ordering::Release);
    tick_at(&mut test, base, 1000);
    assert_eq!(fakes.published().last(), Some(&(false, 1)));
    let state = fakes.last_state().expect("state");
    assert!(!state.processing);
    assert_eq!(state.fault.as_deref(), Some(FAULT_TEXT));
    // Restarting rewrites the settings file; an accepted newer file clears the fault.
    fakes.set_file(Ok(good()), 11);
    tick_at(&mut test, base, 1100);
    assert_eq!(fakes.published().last(), Some(&(true, 1)));
    assert_eq!(fakes.last_state().expect("state").fault, None);
}

#[test]
fn clip_count_is_reported_at_most_once_a_second() {
    let fakes = Fakes::new();
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    fakes.clips().store(2, Ordering::Relaxed);
    tick_at(&mut test, base, 100);
    assert_eq!(fakes.last_state().expect("state").clips, 2);
    fakes.clips().store(5, Ordering::Relaxed);
    tick_at(&mut test, base, 500);
    assert_eq!(
        fakes.last_state().expect("state").clips,
        2,
        "not twice within one second"
    );
    tick_at(&mut test, base, 1100);
    assert_eq!(fakes.last_state().expect("state").clips, 5);
}

#[test]
fn a_failed_state_write_is_retried_and_logged_once() {
    let fakes = Fakes::new();
    fakes.with(|s| s.state_error = Some("disk full".to_string()));
    fakes.set_file(Ok(good()), 10);
    let mut test = supervisor(&fakes);
    let base = Instant::now();
    tick_at(&mut test, base, 0);
    tick_at(&mut test, base, 100);
    assert!(fakes.states().is_empty());
    let count = fakes
        .lines()
        .iter()
        .filter(|line| line.contains("could not write the effect state"))
        .count();
    assert_eq!(count, 1);
    fakes.with(|s| s.state_error = None);
    tick_at(&mut test, base, 200);
    assert!(!fakes.states().is_empty());
}
