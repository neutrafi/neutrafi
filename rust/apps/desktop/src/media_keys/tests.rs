use super::*;

pub(super) fn data1(code: i64, state: i64, repeat: bool) -> i64 {
    (code << 16) | (state << 8) | i64::from(repeat)
}

#[test]
pub(super) fn decodes_volume_keys_and_ignores_others() {
    // Values as macOS sends them: key code << 16 | state << 8 | repeat.
    assert_eq!(
        decode(0x0000_0A00),
        Some(KeyEvent {
            key: Key::Up,
            down: true,
            repeat: false
        })
    );
    assert_eq!(
        decode(0x0001_0B00),
        Some(KeyEvent {
            key: Key::Down,
            down: false,
            repeat: false
        })
    );
    assert_eq!(
        decode(0x0007_0A01),
        Some(KeyEvent {
            key: Key::Mute,
            down: true,
            repeat: true
        })
    );
    // Play/pause (16) and brightness (2) keep their native behaviour.
    assert_eq!(decode(data1(16, 0xA, false)), None);
    assert_eq!(decode(data1(2, 0xA, false)), None);
    // An unknown key state is not a press.
    assert_eq!(decode(data1(0, 0x5, false)), None);
}

pub(crate) fn press(key: Key, repeat: bool) -> KeyEvent {
    KeyEvent {
        key,
        down: true,
        repeat,
    }
}

pub(crate) fn release(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        down: false,
        repeat: false,
    }
}

#[test]
pub(super) fn press_steps_and_release_is_swallowed_only_after_a_swallowed_press() {
    let mut keys = Keys::default();
    let now = Instant::now();
    assert_eq!(keys.handle(release(Key::Up), false, now), (false, None));
    assert_eq!(
        keys.handle(press(Key::Up, false), false, now),
        (true, Some(Action::Step(STEP)))
    );
    assert_eq!(keys.handle(release(Key::Up), false, now), (true, None));
    assert_eq!(
        keys.handle(press(Key::Down, false), true, now),
        (true, Some(Action::Step(-FINE_STEP)))
    );
}

#[test]
pub(super) fn repeats_are_throttled_then_accelerate() {
    let mut keys = Keys::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    assert!(keys.handle(press(Key::Up, false), false, at(0)).1.is_some());
    // Under 0.4 s held: one step per 200 ms.
    assert!(keys
        .handle(press(Key::Up, true), false, at(100))
        .1
        .is_none());
    assert!(keys
        .handle(press(Key::Up, true), false, at(200))
        .1
        .is_some());
    // Past 1.2 s held: one step per 80 ms.
    assert!(keys
        .handle(press(Key::Up, true), false, at(1300))
        .1
        .is_some());
    assert!(keys
        .handle(press(Key::Up, true), false, at(1350))
        .1
        .is_none());
    assert!(keys
        .handle(press(Key::Up, true), false, at(1380))
        .1
        .is_some());
    // Repeats are swallowed even when throttled.
    assert!(keys.handle(press(Key::Up, true), false, at(1390)).0);
}

#[test]
pub(super) fn alt_and_shift_together_select_the_fine_step() {
    assert!(fine_from_state(-32768, -32768));
    assert!(!fine_from_state(0, -32768));
    assert!(!fine_from_state(-32768, 0));
    assert!(!fine_from_state(0, 0));
}

#[test]
pub(super) fn mute_toggles_once_per_hold() {
    let mut keys = Keys::default();
    let now = Instant::now();
    assert_eq!(
        keys.handle(press(Key::Mute, false), false, now),
        (true, Some(Action::ToggleMute))
    );
    assert_eq!(
        keys.handle(press(Key::Mute, true), false, now),
        (true, None)
    );
    assert_eq!(keys.handle(release(Key::Mute), false, now), (true, None));
    assert_eq!(
        keys.handle(press(Key::Mute, false), false, now),
        (true, Some(Action::ToggleMute))
    );
}

#[test]
pub(super) fn repeats_use_the_middle_interval_after_400_ms_held() {
    let mut keys = Keys::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    assert!(keys
        .handle(press(Key::Down, false), false, at(0))
        .1
        .is_some());
    // Between 0.4 s and 1.2 s held: one step per 120 ms.
    assert!(keys
        .handle(press(Key::Down, true), false, at(450))
        .1
        .is_some());
    assert!(keys
        .handle(press(Key::Down, true), false, at(500))
        .1
        .is_none());
    assert_eq!(
        keys.handle(press(Key::Down, true), false, at(570)).1,
        Some(Action::Step(-STEP))
    );
}

#[test]
pub(super) fn status_changes_cover_trust_and_the_live_tap() {
    let base = MediaKeysStatus {
        enabled: true,
        take_over: true,
        trusted: true,
        permission: Permission::Override,
        active: true,
        platform: "macos",
    };
    assert!(!status_changed(&base, &base));
    for next in [
        MediaKeysStatus {
            enabled: false,
            ..base
        },
        MediaKeysStatus {
            take_over: false,
            ..base
        },
        MediaKeysStatus {
            trusted: false,
            ..base
        },
        MediaKeysStatus {
            active: false,
            ..base
        },
    ] {
        assert!(status_changed(&base, &next));
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
pub(super) fn linux_has_no_media_key_backend() {
    assert_eq!(platform::NAME, "linux");
    assert!(!platform::may_listen(true) && !platform::may_take_over(true));
    assert!(!platform::active());
    assert!(platform::start(Mode::Listen).is_none());
    platform::stop();
    let status = status();
    assert_eq!(status.platform, "linux");
    assert!(!status.trusted);
    assert!(!status.active);
    assert_eq!(status.enabled, ENABLED.load(Ordering::Relaxed));
}

#[test]
fn the_permission_has_the_name_of_the_macos_version() {
    for (version, expected) in [
        (Some("14.2"), Permission::Accessibility),
        (Some("26.5.1"), Permission::Accessibility),
        (Some("27.0"), Permission::DeviceControl),
        (Some("27.2.1"), Permission::DeviceControl),
        (Some("27.3"), Permission::Override),
        (Some("28.0"), Permission::Override),
        (None, Permission::Accessibility),
    ] {
        assert_eq!(Permission::on(version, true), expected, "{version:?}");
        // To listen, every version asks for the same small permission.
        assert_eq!(
            Permission::on(version, false),
            Permission::InputMonitoring,
            "{version:?}"
        );
    }
}

#[test]
fn the_keys_are_taken_only_on_request_and_with_permission() {
    let mode = |enabled, take_over, listen_allowed, take_over_allowed| {
        Access {
            listen: listen_allowed,
            take_over: take_over_allowed,
        }
        .mode(enabled, take_over)
    };
    assert_eq!(mode(false, true, true, true), None);
    assert_eq!(mode(true, false, false, false), None);
    // The larger permission alone does not make Neutrafi take the keys.
    assert_eq!(mode(true, false, true, true), Some(Mode::Listen));
    assert_eq!(mode(true, true, true, true), Some(Mode::TakeOver));
    // While that permission is missing, listening still works.
    assert_eq!(mode(true, true, true, false), Some(Mode::Listen));
    assert_eq!(mode(true, true, false, false), None);
}

#[test]
fn asking_clears_the_old_entry_then_asks_then_opens_the_pane() {
    let steps = std::cell::RefCell::new(Vec::new());
    let run = |already: bool| {
        steps.borrow_mut().clear();
        let asked = ask_for_trust(
            |prompt| {
                if prompt {
                    steps.borrow_mut().push("ask");
                }
                already
            },
            || steps.borrow_mut().push("clear"),
            || {
                steps.borrow_mut().push("open");
                Ok::<(), ()>(())
            },
        );
        assert!(asked.is_ok());
        steps.borrow().clone()
    };
    assert_eq!(run(false), ["clear", "ask", "open"]);
    // A working grant must never be removed.
    assert!(run(true).is_empty());
}
