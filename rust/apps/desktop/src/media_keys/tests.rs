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
pub(super) fn build_id_starts_with_the_package_version() {
    assert!(build_id().starts_with(env!("CARGO_PKG_VERSION")));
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
        trusted: true,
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
    assert!(!platform::trusted(true));
    assert!(!platform::active());
    assert!(platform::start().is_none());
    platform::stop();
    let status = status();
    assert_eq!(status.platform, "linux");
    assert!(!status.trusted);
    assert!(!status.active);
    assert_eq!(status.enabled, ENABLED.load(Ordering::Relaxed));
}
