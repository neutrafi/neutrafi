use super::*;

pub(super) fn follow_off() -> OutputsConfig {
    OutputsConfig {
        follow_system_output: false,
        ..OutputsConfig::default()
    }
}

#[test]
pub(super) fn follow_system_on_leaves_system_changes_alone() {
    let (fake, service, mut state) = fake_with(&[("dev-a", "Desk A"), ("dev-b", "Desk B")]);
    let preferences = OutputsConfig::default();
    let mut driver = FakeDriver::default();
    fake.set_default_output("dev-b").unwrap();
    reconcile_state(&mut state, &service, &preferences, false, &mut driver);
    assert_eq!(fake.default_output_uid().unwrap().as_deref(), Some("dev-b"));
    assert!(driver.notices.lock().unwrap().is_empty());
}

#[test]
pub(super) fn follow_system_off_switches_back_to_the_chosen_output() {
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
pub(super) fn follow_system_off_uses_fallback_when_chosen_is_gone() {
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
pub(super) fn follow_system_off_stops_after_three_switch_backs_and_one_notice() {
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
