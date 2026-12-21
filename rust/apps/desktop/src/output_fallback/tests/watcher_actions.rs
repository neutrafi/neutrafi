use super::*;
use nf_devices::DeviceMute;

/// Records nothing; refuses every switch so the failure notice can be read.
struct RefusingDriver {
    notices: Vec<String>,
}

impl Driver for RefusingDriver {
    fn switch_output(&mut self, _service: &DeviceService, _target: &str) -> Result<(), String> {
        Err("refused by the device".to_string())
    }
    fn changed(&mut self, _output: bool, _volume: bool) {}
    fn notice(&mut self, message: &str) {
        self.notices.push(message.to_string());
    }
}

fn observation(current: Option<&str>) -> Observation {
    Observation {
        outputs: Vec::new(),
        current: current.map(str::to_string),
    }
}

#[test]
fn observation_names_the_first_output_when_the_system_has_no_default() {
    let fake = FakeBackend::with_devices(vec![
        sample_output("dev-a", "Desk A"),
        sample_output("dev-b", "Desk B"),
    ]);
    let service = DeviceService::new(Box::new(fake));
    let seen = observe(&service).expect("observation");
    assert_eq!(seen.current.as_deref(), Some("dev-a"));
    assert_eq!(seen.outputs.len(), 2);
}

#[test]
fn a_user_choice_remembers_the_old_output_only_when_it_really_changed() {
    let cases = [
        // (follow system, fresh current, expected previous, expected baseline current)
        (true, Some("b"), Some("a"), Some("b")),
        (true, Some("a"), None, Some("a")),
        (false, Some("b"), Some("b"), Some("b")),
    ];
    for (follow, fresh_current, want_previous, want_baseline) in cases {
        let mut state = WatcherState {
            baseline: Some(observation(Some("a"))),
            ..WatcherState::default()
        };
        state.note_user_choice(Some(observation(fresh_current)), follow);
        assert_eq!(state.previous.as_deref(), want_previous, "follow {follow}");
        assert_eq!(
            state
                .baseline
                .as_ref()
                .and_then(|b| b.current.clone())
                .as_deref(),
            want_baseline,
            "follow {follow}"
        );
        assert_eq!(state.follow_system_output, Some(follow));
    }

    let mut state = WatcherState {
        baseline: Some(observation(Some("a"))),
        ..WatcherState::default()
    };
    state.note_user_choice(None, true);
    assert_eq!(
        state
            .baseline
            .as_ref()
            .and_then(|b| b.current.clone())
            .as_deref(),
        Some("a"),
        "no fresh reading keeps the old baseline"
    );
    assert_eq!(state.previous, None);
}

#[test]
fn the_first_reconcile_only_takes_a_baseline_and_changes_nothing() {
    let fake = FakeBackend::with_devices(vec![sample_output("dev-a", "Desk A")]);
    let service = DeviceService::new(Box::new(fake.clone()));
    let mut state = WatcherState::default();
    let mut driver = FakeDriver::default();
    let preferences = prefs(FallbackPolicy::Priority);
    let deferred = reconcile_state(&mut state, &service, &preferences, false, &mut driver);
    assert!(!deferred);
    assert_eq!(
        state
            .baseline
            .as_ref()
            .and_then(|b| b.current.clone())
            .as_deref(),
        Some("dev-a")
    );
    assert!(!driver.changed.load(Ordering::SeqCst));
    assert!(driver.notices.lock().unwrap().is_empty());
}

#[test]
fn a_refused_switch_to_the_fallback_is_reported_as_a_notice() {
    let mut a = sample_output("dev-a", "Desk A");
    a.is_default_output = true;
    let fake = FakeBackend::with_devices(vec![a, sample_output("dev-b", "Desk B")]);
    let service = DeviceService::new(Box::new(fake.clone()));
    let preferences = OutputsConfig {
        fallback: FallbackPolicy::Priority,
        return_when_reappears: true,
        priority: priority(&[("Desk B", None)]),
        ..OutputsConfig::default()
    };
    let mut state = WatcherState {
        baseline: observe(&service),
        ..WatcherState::default()
    };
    fake.remove_device("dev-a");
    let mut driver = RefusingDriver {
        notices: Vec::new(),
    };
    reconcile_state(&mut state, &service, &preferences, false, &mut driver);
    assert!(
        driver
            .notices
            .iter()
            .any(|notice| notice == "Could not switch to Desk B: refused by the device"),
        "{:?}",
        driver.notices
    );
}

#[test]
fn silence_mutes_the_fallback_and_owns_the_mute_until_the_user_clears_it() {
    let mut a = sample_output("dev-a", "Desk A");
    a.is_default_output = true;
    let mut b = sample_output("dev-b", "Desk B");
    b.mute = Some(DeviceMute {
        muted: false,
        writable: true,
    });
    let fake = FakeBackend::with_devices(vec![a, b]);
    let service = DeviceService::new(Box::new(fake.clone()));
    let preferences = prefs(FallbackPolicy::Silence);
    let mut state = WatcherState {
        baseline: observe(&service),
        ..WatcherState::default()
    };
    fake.remove_device("dev-a");
    let mut driver = FakeDriver::default();
    reconcile_state(&mut state, &service, &preferences, false, &mut driver);
    assert!(
        fake.get_mute("dev-b").unwrap().unwrap().muted,
        "fallback is silenced"
    );
    assert_eq!(state.muted_by_us.as_deref(), Some("dev-b"));
    assert!(driver.changed.load(Ordering::SeqCst));

    fake.set_mute("dev-b", false).unwrap();
    reconcile_state(&mut state, &service, &preferences, false, &mut driver);
    assert_eq!(
        state.muted_by_us, None,
        "a mute the user cleared is no longer Neutrafi's to undo"
    );
}

#[test]
fn releasing_a_mute_only_touches_a_mute_neutrafi_owns_and_can_write() {
    let cases = [
        // (owned by us, muted, writable, expect unmuted, expect still owned, expect volume changed)
        (false, true, true, true, false, false),
        (true, true, true, false, false, true),
        (true, true, false, true, false, false),
        (true, false, true, false, false, false),
    ];
    for (owned, muted, writable, expect_muted, expect_owned, expect_volume) in cases {
        let mut device = sample_output("dev-b", "Desk B");
        device.mute = Some(DeviceMute { muted, writable });
        let fake = FakeBackend::with_devices(vec![device]);
        let service = DeviceService::new(Box::new(fake.clone()));
        let mut state = WatcherState {
            muted_by_us: owned.then(|| "dev-b".to_string()),
            ..WatcherState::default()
        };
        let mut volume_changed = false;
        release_mute(&mut state, &service, "dev-b", &mut volume_changed);
        let now = fake.get_mute("dev-b").unwrap().unwrap().muted;
        assert_eq!(
            now, expect_muted,
            "owned {owned} muted {muted} writable {writable}"
        );
        assert_eq!(state.muted_by_us.is_some(), expect_owned);
        assert_eq!(volume_changed, expect_volume);
    }
}

#[test]
fn an_own_mute_event_keeps_silence_ownership_and_an_outside_unmute_ends_it() {
    use crate::correction_commands::CorrectionControl;
    use crate::output_fallback::note_volume_state;
    use std::sync::mpsc::channel;

    let mut a = sample_output("dev-a", "Desk A");
    a.is_default_output = true;
    let mut b = sample_output("dev-b", "Desk B");
    b.mute = Some(DeviceMute {
        muted: false,
        writable: true,
    });
    let fake = FakeBackend::with_devices(vec![a, b]);
    let service = DeviceService::new(Box::new(fake.clone()));
    let preferences = prefs(FallbackPolicy::Silence);
    let mut state = WatcherState {
        baseline: observe(&service),
        ..WatcherState::default()
    };
    fake.remove_device("dev-a");
    fake.set_default_output("dev-b").unwrap();
    let mut driver = FakeDriver::default();
    reconcile_state(&mut state, &service, &preferences, false, &mut driver);
    assert_eq!(state.muted_by_us.as_deref(), Some("dev-b"));
    assert!(fake.get_mute("dev-b").unwrap().unwrap().muted);

    let monitor = fake.monitor().expect("monitor");
    let state = Arc::new(Mutex::new(state));
    let correction = Arc::new(Mutex::new(CorrectionControl::default()));
    let (seen_tx, seen_rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_state = Arc::clone(&state);
    let thread_correction = Arc::clone(&correction);
    let thread_fake = fake.clone();
    let thread_stop = Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        crate::output_fallback::watch_loop(
            &monitor.receiver,
            || Duration::from_millis(20),
            |_| {},
            move || {
                let change =
                    crate::volume_control::current(&thread_fake, &thread_correction, false);
                let device = thread_fake.default_output_uid().ok().flatten();
                let mut state = thread_state.lock().unwrap();
                note_volume_state(&mut state, device.as_deref(), change.muted, &change.path);
                let _ = seen_tx.send(());
            },
            || false,
            || false,
            move || thread_stop.load(Ordering::SeqCst),
        );
    });

    // Neutrafi's own mute causes a Volume event while the output stays muted:
    // the silence mute is still Neutrafi's.
    fake.emit(DeviceEvent::Volume);
    seen_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("own mute event processed");
    assert_eq!(state.lock().unwrap().muted_by_us.as_deref(), Some("dev-b"));

    // The user unmutes outside Neutrafi: the event clears ownership.
    fake.set_mute("dev-b", false).unwrap();
    fake.emit(DeviceEvent::Volume);
    seen_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("outside unmute event processed");
    assert_eq!(
        state.lock().unwrap().muted_by_us,
        None,
        "an outside unmute must be noticed"
    );
    stop.store(true, Ordering::SeqCst);
    fake.emit(DeviceEvent::Volume);
    thread.join().expect("watcher thread");
}

#[test]
fn an_owned_mute_on_an_output_that_cannot_be_read_is_kept_for_later() {
    let fake = FakeBackend::with_devices(vec![sample_output("dev-a", "Desk A")]);
    let service = DeviceService::new(Box::new(fake));
    let mut state = WatcherState {
        muted_by_us: Some("gone-output".to_string()),
        ..WatcherState::default()
    };
    let mut volume_changed = false;
    release_mute(&mut state, &service, "gone-output", &mut volume_changed);
    assert_eq!(state.muted_by_us.as_deref(), Some("gone-output"));
    assert!(!volume_changed);
}

#[test]
fn an_engine_relink_keeps_the_real_output_and_never_mutes_or_switches_it() {
    let mut a = sample_output("dev-a", "Desk A");
    a.is_default_output = true;
    a.mute = Some(DeviceMute {
        muted: false,
        writable: true,
    });
    let mut b = sample_output("dev-b", "Desk B");
    b.mute = Some(DeviceMute {
        muted: false,
        writable: true,
    });
    let fake = FakeBackend::with_devices(vec![a, b]);
    let service = DeviceService::new(Box::new(fake.clone()));
    let preferences = OutputsConfig {
        follow_system_output: false,
        fallback: FallbackPolicy::Silence,
        ..OutputsConfig::default()
    };
    // The backend reports the device Neutrafi plays to while its stream is
    // relinking; the watcher sees an unchanged output.
    let mut state = WatcherState {
        baseline: observe(&service),
        previous: Some("dev-a".to_string()),
        ..WatcherState::default()
    };
    let mut driver = FakeDriver::default();
    assert!(!reconcile_state(
        &mut state,
        &service,
        &preferences,
        false,
        &mut driver
    ));
    assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-a"));
    assert!(!fake.get_mute("dev-a").unwrap().unwrap().muted);
    assert!(driver.notices.lock().unwrap().is_empty());
    assert!(!driver.changed.load(Ordering::SeqCst));
}
