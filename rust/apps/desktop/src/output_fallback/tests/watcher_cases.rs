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
                || {},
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
pub(super) fn volume_events_run_at_once_without_reconciling_or_losing_devices() {
    use std::sync::mpsc::channel;
    let (sender, receiver) = channel();
    let (event_tx, event_rx) = channel();
    let (volume_tx, volume_rx) = channel();
    let (reconcile_tx, reconcile_rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        crate::output_fallback::watch_loop(
            &receiver,
            || Duration::from_millis(400),
            move |event| {
                let _ = event_tx.send(event);
            },
            move || {
                let _ = volume_tx.send(());
            },
            move || {
                let _ = reconcile_tx.send(());
                false
            },
            || false,
            move || thread_stop.load(Ordering::SeqCst),
        );
    });
    sender.send(DeviceEvent::Devices).unwrap();
    sender.send(DeviceEvent::Volume).unwrap();

    // The queued Volume event is handled while the Devices burst is still
    // waiting for silence; no reconcile has run.
    volume_rx
        .recv_timeout(Duration::from_millis(150))
        .expect("volume handled at once");
    assert!(
        reconcile_rx.try_recv().is_err(),
        "Volume must not reconcile"
    );
    assert_eq!(
        event_rx.recv_timeout(Duration::from_millis(300)),
        Ok(DeviceEvent::Devices),
        "the Devices event is not lost"
    );
    reconcile_rx
        .recv_timeout(Duration::from_millis(1500))
        .expect("Devices reconciles after the stable window");
    stop.store(true, Ordering::SeqCst);
    sender.send(DeviceEvent::Volume).unwrap();
    thread.join().expect("watcher thread");
}

#[test]
pub(super) fn a_burst_with_volume_events_is_one_device_refresh() {
    // PulseAudio reports every step of a drag as a device and a volume event.
    let (sender, receiver) = std::sync::mpsc::channel();
    for _ in 0..20 {
        sender.send(DeviceEvent::Devices).unwrap();
        sender.send(DeviceEvent::Volume).unwrap();
    }
    let mut latest = receiver.recv().unwrap();
    let mut volumes = 0;
    crate::output_fallback::service::drain_quiet(&receiver, &mut latest, &mut || volumes += 1);
    assert_eq!(latest, DeviceEvent::Devices);
    assert!(volumes >= 1);
    assert!(receiver.try_recv().is_err(), "the whole burst was drained");
}

#[test]
pub(super) fn a_volume_event_alone_never_reconciles() {
    use std::sync::mpsc::channel;
    let (sender, receiver) = channel();
    let (volume_tx, volume_rx) = channel();
    let (reconcile_tx, reconcile_rx) = channel();
    let (event_tx, event_rx) = channel::<DeviceEvent>();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        crate::output_fallback::watch_loop(
            &receiver,
            || Duration::from_millis(100),
            move |event| {
                let _ = event_tx.send(event);
            },
            move || {
                let _ = volume_tx.send(());
            },
            move || {
                let _ = reconcile_tx.send(());
                false
            },
            || false,
            move || thread_stop.load(Ordering::SeqCst),
        );
    });
    sender.send(DeviceEvent::Volume).unwrap();
    volume_rx
        .recv_timeout(Duration::from_millis(150))
        .expect("volume handled at once");
    std::thread::sleep(Duration::from_millis(250));
    assert!(
        reconcile_rx.try_recv().is_err(),
        "Volume must not reconcile"
    );
    assert!(event_rx.try_recv().is_err(), "Volume is not a device event");
    stop.store(true, Ordering::SeqCst);
    sender.send(DeviceEvent::Volume).unwrap();
    thread.join().expect("watcher thread");
}

#[test]
pub(super) fn queued_volume_duplicates_are_dropped_and_the_next_event_kept() {
    use std::sync::mpsc::channel;
    let (sender, receiver) = channel();
    let (event_tx, event_rx) = channel();
    let (volume_tx, volume_rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    // Queued before the watcher runs, so it finds them together.
    sender.send(DeviceEvent::Volume).unwrap();
    sender.send(DeviceEvent::Volume).unwrap();
    sender.send(DeviceEvent::Devices).unwrap();
    let thread = std::thread::spawn(move || {
        crate::output_fallback::watch_loop(
            &receiver,
            || Duration::from_millis(100),
            move |event| {
                let _ = event_tx.send(event);
            },
            move || {
                let _ = volume_tx.send(());
            },
            || false,
            || false,
            move || thread_stop.load(Ordering::SeqCst),
        );
    });
    volume_rx
        .recv_timeout(Duration::from_millis(150))
        .expect("volume handled at once");
    assert_eq!(
        event_rx.recv_timeout(Duration::from_millis(300)),
        Ok(DeviceEvent::Devices),
        "the event after the duplicates is kept"
    );
    assert!(
        volume_rx.try_recv().is_err(),
        "queued duplicate Volume events are dropped"
    );
    stop.store(true, Ordering::SeqCst);
    sender.send(DeviceEvent::Volume).unwrap();
    thread.join().expect("watcher thread");
}

#[test]
pub(super) fn a_volume_change_during_the_read_is_read_again() {
    // The change arrives after the watcher read the output, before it waits
    // again: its event is not a duplicate. Dropping the sender ends the loop.
    let (sender, receiver) = std::sync::mpsc::channel();
    sender.send(DeviceEvent::Volume).unwrap();
    let mut sender = Some(sender);
    let mut reads = 0;
    crate::output_fallback::watch_loop(
        &receiver,
        || Duration::from_millis(20),
        |_| {},
        || {
            reads += 1;
            if let Some(sender) = sender.take() {
                sender.send(DeviceEvent::Volume).unwrap();
            }
        },
        || false,
        || false,
        || false,
    );
    assert_eq!(reads, 2, "alone");

    let (sender, receiver) = std::sync::mpsc::channel();
    sender.send(DeviceEvent::Volume).unwrap();
    let mut sender = Some(sender);
    let mut reads = 0;
    let mut latest = DeviceEvent::Devices;
    crate::output_fallback::service::drain_quiet(&receiver, &mut latest, &mut || {
        reads += 1;
        if let Some(sender) = sender.take() {
            sender.send(DeviceEvent::Volume).unwrap();
        }
    });
    assert_eq!(reads, 2, "during a burst");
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
