use super::*;

#[test]
pub(super) fn fake_backend_through_the_watcher_switches_to_a_new_higher_priority_output() {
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

#[test]
pub(super) fn a_monitor_that_wakes_up_does_not_take_the_sound_from_a_higher_output() {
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
pub(super) fn an_output_the_system_jumps_to_does_not_end_the_return() {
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
pub(super) fn after_moving_up_the_list_a_lower_lost_output_does_not_pull_it_down() {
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
pub(super) fn survey_defers_the_decision_and_decides_again_when_it_ends() {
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
