use super::*;
use nf_devices::{sample_output, FakeBackend};

fn output(volume: Option<DeviceVolume>, mute: Option<DeviceMute>) -> FakeBackend {
    let mut device = sample_output("out", "Desk Speakers");
    device.is_default_output = true;
    device.volume = volume;
    device.mute = mute;
    FakeBackend::with_devices(vec![device])
}

fn hardware(level: f32) -> Option<DeviceVolume> {
    Some(DeviceVolume {
        level,
        writable: true,
        path: "usb".to_string(),
    })
}

fn mute(muted: bool, writable: bool) -> Option<DeviceMute> {
    Some(DeviceMute { muted, writable })
}

fn software(level: f32) -> Mutex<CorrectionControl> {
    let control = CorrectionControl::default();
    control.set_software_volume(level).unwrap();
    Mutex::new(control)
}

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 1e-5
}

#[test]
fn step_level_moves_on_the_grid_and_clamps() {
    let grid = 1.0 / 16.0;
    assert_eq!(step_level(0.5, grid), 0.5625);
    assert_eq!(step_level(0.5, -grid), 0.4375);
    // Off-grid levels snap to the next grid point in the step direction.
    assert_eq!(step_level(0.53, grid), 0.5625);
    assert_eq!(step_level(0.53, -grid), 0.5);
    assert_eq!(step_level(1.0, grid), 1.0);
    assert_eq!(step_level(0.98, grid), 1.0);
    assert_eq!(step_level(0.0, -grid), 0.0);
}

#[test]
fn key_steps_are_two_percent_and_one_percent_fine() {
    assert!(close(step_level(0.5, STEP), 0.52));
    assert!(close(step_level(0.5, -STEP), 0.48));
    assert!(close(step_level(0.53, STEP), 0.54));
    assert!(close(step_level(0.53, -STEP), 0.52));
    assert!(close(step_level(0.99, STEP), 1.0));
    assert!(close(step_level(0.5, FINE_STEP), 0.51));
    assert!(close(step_level(0.5, -FINE_STEP), 0.49));
}

#[test]
fn step_through_skips_grid_points_coarse_hardware_rounds_away() {
    // A device with 1/16 hardware steps rounds 0.52 back to 0.5.
    let coarse = |target: f32| Ok::<f32, ()>((target * 16.0).round() / 16.0);
    assert_eq!(step_through(0.5, STEP, coarse), Ok(0.5625));
    assert_eq!(step_through(0.5, -STEP, coarse), Ok(0.4375));
    // A device that ignores writes stops after a few tries.
    let mut writes = 0;
    let stuck = step_through(0.5, STEP, |_| {
        writes += 1;
        Ok::<f32, ()>(0.5)
    });
    assert_eq!((stuck, writes), (Ok(0.5), 5));
    // A fine device takes the first step.
    assert!(close(step_through(0.5, STEP, Ok::<f32, ()>).unwrap(), 0.52));
}

#[test]
fn writable_device_volume_takes_the_hardware_path() {
    let backend = output(hardware(0.5), None);
    let sw = software(0.25);
    let change = step(&backend, &sw, STEP, false).unwrap();
    assert!(close(change.level, 0.52));
    assert_eq!(change.path, "usb");
    assert_eq!(change.device_name.as_deref(), Some("Desk Speakers"));
    assert!(close(
        backend.get_volume("out").unwrap().unwrap().level,
        0.52
    ));
    assert_eq!(lock(&sw).software_volume(), 0.25);
}

#[test]
fn read_only_or_missing_volume_takes_the_software_path() {
    let read_only = Some(DeviceVolume {
        level: 0.9,
        writable: false,
        path: "hardware".to_string(),
    });
    for volume in [read_only, None] {
        let backend = output(volume, None);
        let sw = software(0.5);
        let change = step(&backend, &sw, -FINE_STEP, true).unwrap();
        assert_eq!(change.path, "software");
        assert!(close(change.level, 0.49));
        assert!(close(lock(&sw).software_volume(), 0.49));
    }
}

#[test]
fn no_output_at_all_still_steps_software() {
    let backend = FakeBackend::default();
    let sw = software(1.0);
    let change = step(&backend, &sw, -STEP, true).unwrap();
    assert_eq!(change.path, "software");
    assert!(close(change.level, 0.98));
    assert_eq!(change.device_name, None);
}

#[test]
fn mute_uses_the_device_when_writable_else_software() {
    let backend = output(hardware(0.5), mute(false, true));
    let sw = software(1.0);
    assert!(toggle_mute(&backend, &sw, false).unwrap().muted);
    assert!(backend.get_mute("out").unwrap().unwrap().muted);
    assert!(!lock(&sw).software_muted());
    assert!(!toggle_mute(&backend, &sw, false).unwrap().muted);

    let backend = output(hardware(0.5), mute(false, false));
    assert!(toggle_mute(&backend, &sw, true).unwrap().muted);
    assert!(lock(&sw).software_muted());
    assert!(!backend.get_mute("out").unwrap().unwrap().muted);
}

#[test]
fn a_volume_step_unmutes() {
    let backend = output(hardware(0.5), mute(true, true));
    let sw = software(1.0);
    let change = step(&backend, &sw, STEP, false).unwrap();
    assert!(!change.muted);
    assert!(!backend.get_mute("out").unwrap().unwrap().muted);

    let backend = output(None, None);
    lock(&sw).set_software_muted(true);
    assert!(!step(&backend, &sw, -STEP, true).unwrap().muted);
}

#[test]
fn set_level_uses_the_device_when_writable_and_never_unmutes() {
    let backend = output(hardware(0.5), mute(true, true));
    let sw = software(0.25);
    let change = set_level(&backend, &sw, 0.725, None, false).unwrap();
    assert_eq!(change.path, "usb");
    assert_eq!(change.level, 0.725);
    assert!(change.muted, "a set level leaves mute alone");
    assert_eq!(backend.get_volume("out").unwrap().unwrap().level, 0.725);
    assert_eq!(lock(&sw).software_volume(), 0.25);

    let backend = output(None, None);
    let change = set_level(&backend, &sw, 0.4, None, true).unwrap();
    assert_eq!(change.path, "software");
    assert_eq!(lock(&sw).software_volume(), 0.4);
    assert!(set_level(&backend, &sw, 1.5, None, true).is_err());
    assert_eq!(lock(&sw).software_volume(), 0.4);
}

#[test]
fn a_level_for_another_output_changes_nothing() {
    let sw = software(0.25);
    // The knob of the output before is still dragged when "out" takes over.
    for volume in [hardware(0.2), None] {
        let backend = output(volume.clone(), None);
        let change = set_level(&backend, &sw, 0.9, Some("before"), true).unwrap();
        assert_eq!(change.device_id.as_deref(), Some("out"));
        assert_eq!(change.level, if volume.is_some() { 0.2 } else { 0.25 });
        assert_eq!(backend.get_volume("out").unwrap(), volume);
        assert_eq!(lock(&sw).software_volume(), 0.25);
    }
    let backend = output(hardware(0.2), None);
    let change = set_level(&backend, &sw, 0.3, Some("out"), true).unwrap();
    assert_eq!(change.level, 0.3);
}

#[test]
fn set_muted_uses_the_device_when_writable_else_software() {
    let backend = output(hardware(0.5), mute(false, true));
    let sw = software(1.0);
    assert!(set_muted(&backend, &sw, true, false).unwrap().muted);
    assert!(backend.get_mute("out").unwrap().unwrap().muted);
    assert!(!lock(&sw).software_muted());
    // Setting the same value is not a toggle.
    assert!(set_muted(&backend, &sw, true, false).unwrap().muted);

    let backend = output(hardware(0.5), mute(false, false));
    assert!(set_muted(&backend, &sw, true, true).unwrap().muted);
    assert!(lock(&sw).software_muted());
    assert!(!backend.get_mute("out").unwrap().unwrap().muted);
    assert!(!set_muted(&backend, &sw, false, true).unwrap().muted);
}

#[test]
fn a_volume_change_names_the_active_output_and_a_group_has_none() {
    let backend = output(hardware(0.5), None);
    let sw = software(1.0);
    let change = current(&backend, &sw, false);
    assert_eq!(change.device_id.as_deref(), Some("out"));
    assert_eq!(change.device_name.as_deref(), Some("Desk Speakers"));
    let group = current(&FakeBackend::default(), &sw, true);
    assert_eq!(group.device_id, None);
}

#[test]
fn refusal_table_covers_hardware_engine_aside_and_group() {
    // (has volume, has mute, engine on, group playing, stepped aside)
    // Out of the audio path the engine is off too, but the change brings it back.
    let cases = [
        (true, true, false, false, false),
        (true, true, false, false, true),
        (true, true, true, false, false),
        (false, false, true, false, false),
        (false, false, false, false, false),
        (false, false, false, false, true),
        (false, false, true, true, false),
        (false, false, false, true, false),
        (false, false, false, true, true),
        (false, true, false, false, false),
        (false, true, false, false, true),
        (false, true, false, true, false),
        (true, false, false, false, false),
        (true, false, false, false, true),
    ];
    for (has_volume, has_mute, engine, group, aside) in cases {
        let processing = engine || group || aside;
        let want_volume_refuse = !has_volume && !processing;
        let want_mute_refuse = !has_mute && !processing;
        let label = format!(
            "volume {has_volume} mute {has_mute} engine {engine} group {group} aside {aside}"
        );
        assert_eq!(
            refuses_volume_change(has_volume, processing),
            want_volume_refuse,
            "{label}"
        );
        assert_eq!(
            refuses_mute_change(has_mute, processing),
            want_mute_refuse,
            "{label}"
        );
        assert_eq!(
            current(
                &output(if has_volume { hardware(0.5) } else { None }, None),
                &software(0.5),
                processing
            )
            .adjustable,
            !want_volume_refuse,
            "{label}"
        );
        let fresh = || {
            let volume = if has_volume { hardware(0.5) } else { None };
            let mute = if has_mute { mute(false, true) } else { None };
            output(volume, mute)
        };
        for operation in 0..2 {
            let backend = fresh();
            let sw = software(0.5);
            let result = if operation == 0 {
                step(&backend, &sw, STEP, processing)
            } else {
                set_level(&backend, &sw, 0.4, None, processing)
            };
            assert_eq!(
                result.is_err(),
                want_volume_refuse,
                "{label} op {operation}"
            );
            if want_volume_refuse {
                assert_eq!(
                    result.unwrap_err().to_string(),
                    NO_VOLUME_WHILE_ASIDE,
                    "{label}"
                );
                assert!(close(lock(&sw).software_volume(), 0.5), "{label}");
                assert_eq!(
                    backend
                        .get_volume("out")
                        .unwrap()
                        .map(|volume| volume.level),
                    has_volume.then_some(0.5),
                    "{label}"
                );
            }
        }
        for operation in 0..2 {
            let backend = fresh();
            let sw = software(0.5);
            let result = if operation == 0 {
                toggle_mute(&backend, &sw, processing)
            } else {
                set_muted(&backend, &sw, true, processing)
            };
            assert_eq!(result.is_err(), want_mute_refuse, "{label} op {operation}");
            if want_mute_refuse {
                assert_eq!(
                    result.unwrap_err().to_string(),
                    NO_MUTE_WHILE_ASIDE,
                    "{label}"
                );
                assert!(!lock(&sw).software_muted(), "{label}");
                assert!(
                    !backend.get_mute("out").unwrap().is_some_and(|m| m.muted),
                    "{label}"
                );
            }
        }
    }
}

#[test]
fn a_device_mute_works_without_a_volume_control_when_off() {
    let backend = output(None, mute(false, true));
    let sw = software(0.5);
    assert!(toggle_mute(&backend, &sw, false).unwrap().muted);
    assert!(backend.get_mute("out").unwrap().unwrap().muted);
    assert!(step(&backend, &sw, STEP, false).is_err());
    assert!(set_level(&backend, &sw, 0.4, None, false).is_err());
    assert!(!lock(&sw).software_muted());
    assert!(close(lock(&sw).software_volume(), 0.5));
}

#[test]
fn a_refused_key_press_changes_neither_device_nor_saved_level() {
    let sw = software(0.5);
    let backend = output(None, None);
    assert!(step(&backend, &sw, STEP, false).is_err());
    assert!(set_level(&backend, &sw, 0.4, None, false).is_err());
    assert!(toggle_mute(&backend, &sw, false).is_err());
    assert!(!lock(&sw).software_muted());
    assert!(close(lock(&sw).software_volume(), 0.5));
}

#[test]
fn refusal_text_names_the_app_and_the_amplifier() {
    assert!(NO_VOLUME_WHILE_ASIDE.contains("out of the audio path"));
    assert!(NO_VOLUME_WHILE_ASIDE.ends_with("Use the app's volume or your amplifier."));
}

#[test]
fn a_software_mute_shows_only_while_something_applies_it() {
    let backend = output(hardware(0.5), None);
    let sw = software(1.0);
    assert!(toggle_mute(&backend, &sw, true).unwrap().muted);
    // The engine stopped: the output plays again, so it is not muted.
    assert!(!current(&backend, &sw, false).muted);
    assert!(current(&backend, &sw, true).muted);
}

#[test]
fn night_adds_nothing_while_the_output_hides_its_level() {
    let backend = output(hardware(0.0), None);
    backend.hide_level("out");
    let sw = software(1.0);
    let unread = current(&backend, &sw, true);
    assert_eq!(unread.level, 0.0, "the first step stays quiet");
    assert_eq!(unread.listening(), 1.0);
    let written = set_level(&backend, &sw, 0.2, None, true).unwrap();
    assert_eq!(written.listening(), 0.2);
    assert_eq!(current(&backend, &sw, true).listening(), 0.2);
}

#[test]
fn the_watcher_sends_new_states_once_and_ends_on_the_newest() {
    use std::cell::{Cell, RefCell};
    let at = |level| VolumeChange {
        level,
        ..current(&output(hardware(0.5), None), &software(1.0), false)
    };
    let now = Cell::new(0.5);
    let sent = RefCell::new(vec![at(0.5)]);
    let run = |during: &dyn Fn()| {
        broadcast_until_settled(
            || at(now.get()),
            |change| sent.borrow().last() == Some(change),
            |change| {
                sent.borrow_mut().push(change.clone());
                during();
            },
        );
    };
    run(&|| {});
    assert_eq!(sent.borrow().len(), 1, "an unchanged state is not sent");
    now.set(0.4);
    // Another writer moves the level while the first state is on its way.
    run(&|| now.set(0.6));
    let levels: Vec<f32> = sent.borrow().iter().map(|change| change.level).collect();
    assert_eq!(levels, [0.5, 0.4, 0.6]);
}

#[test]
fn reads_tell_the_chain_which_controls_the_device_owns() {
    let sw = software(0.55);
    current(&output(hardware(0.94), mute(false, true)), &sw, true);
    assert_eq!(lock(&sw).hardware_controls(), (true, true));

    current(&output(hardware(0.94), None), &sw, true);
    assert_eq!(lock(&sw).hardware_controls(), (true, false));

    current(&output(None, None), &sw, true);
    assert_eq!(lock(&sw).hardware_controls(), (false, false));
    // The saved software level itself is never touched.
    assert!(close(lock(&sw).software_volume(), 0.55));
}

#[test]
fn quick_steps_from_several_threads_all_count() {
    let backend = output(hardware(0.0), None);
    let sw = software(1.0);
    let together = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                together.wait();
                for _ in 0..20 {
                    in_turn(|| step(&backend, &sw, FINE_STEP, false)).unwrap();
                }
            });
        }
    });
    let level = backend.get_volume("out").unwrap().unwrap().level;
    assert!((level - 0.80).abs() < 1e-3, "80 steps of 1% gave {level}");
}
