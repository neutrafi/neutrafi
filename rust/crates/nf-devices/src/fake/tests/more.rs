//! Fake backend error paths: unknown devices, read-only or absent controls,
//! sample-rate validation and monitor cleanup.

use super::*;

fn input_only(uid: &str) -> AudioDevice {
    AudioDevice {
        output_channels: 0,
        input_channels: 2,
        is_default_input: false,
        ..sample_output(uid, "Mic")
    }
}

fn without_controls(uid: &str) -> AudioDevice {
    AudioDevice {
        volume: None,
        mute: None,
        ..sample_output(uid, "Bare")
    }
}

#[test]
fn volume_writes_reject_bad_levels_and_unknown_devices() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);
    let table = [
        ("out", f32::NAN, "devices.invalid"),
        ("out", f32::INFINITY, "devices.invalid"),
        ("out", -0.1, "devices.invalid"),
        ("out", 1.5, "devices.invalid"),
        ("missing", 0.5, "devices.not_found"),
    ];
    for (uid, level, code) in table {
        let error = backend
            .set_volume(uid, level)
            .expect_err("bad volume write must fail");
        assert_eq!(error.code(), code, "{uid} {level}");
    }
    assert_eq!(backend.get_volume("out").unwrap().unwrap().level, 0.5);
}

#[test]
fn volume_on_a_device_without_a_control_is_unsupported() {
    let backend = FakeBackend::with_devices(vec![without_controls("bare")]);
    let error = backend.set_volume("bare", 0.5).unwrap_err();
    assert!(error.is_unsupported());
    assert_eq!(error.to_string(), "`bare` exposes no volume control");
    assert_eq!(backend.get_volume("bare").unwrap(), None);
}

#[test]
fn mute_writes_follow_the_writable_flag() {
    let mut locked = sample_output("locked", "Locked");
    locked.mute = Some(DeviceMute {
        muted: false,
        writable: false,
    });
    let backend = FakeBackend::with_devices(vec![
        sample_output("out", "Out"),
        locked,
        without_controls("bare"),
    ]);

    let muted = backend.set_mute("out", true).unwrap();
    assert_eq!(
        muted,
        DeviceMute {
            muted: true,
            writable: true
        }
    );
    assert!(backend.get_mute("out").unwrap().unwrap().muted);

    let read_only = backend.set_mute("locked", true).unwrap_err();
    assert!(read_only.is_unsupported());
    assert_eq!(read_only.to_string(), "`locked` reports mute read-only");
    assert!(!backend.get_mute("locked").unwrap().unwrap().muted);

    let absent = backend.set_mute("bare", true).unwrap_err();
    assert_eq!(absent.to_string(), "`bare` exposes no mute control");
    assert_eq!(
        backend.set_mute("missing", true).unwrap_err().code(),
        "devices.not_found"
    );
}

#[test]
fn default_output_refuses_an_input_only_device() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out"), input_only("mic")]);
    let error = backend.set_default_output("mic").unwrap_err();
    assert!(error.is_unsupported());
    assert_eq!(error.to_string(), "`mic` has no output channels");
    assert_eq!(backend.default_output_uid().unwrap(), None);
    assert_eq!(
        backend.set_default_output("missing").unwrap_err().code(),
        "devices.not_found"
    );
}

#[test]
fn sample_rate_rejects_non_positive_and_non_finite_values() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);
    for rate in [0.0, -48_000.0, f64::NAN, f64::INFINITY] {
        let error = backend
            .set_sample_rate("out", rate)
            .expect_err("invalid rate must fail");
        assert_eq!(error.code(), "devices.invalid", "rate {rate}");
    }
    assert_eq!(
        backend
            .set_sample_rate("missing", 48_000.0)
            .unwrap_err()
            .code(),
        "devices.not_found"
    );
    assert_eq!(
        backend.list_devices().unwrap()[0].nominal_sample_rate,
        48_000.0
    );
}

#[test]
fn sample_rate_must_match_an_offered_rate_within_half_a_hertz() {
    let backend = FakeBackend::with_devices(vec![sample_output("out", "Out")]);

    let refused = backend.set_sample_rate("out", 22_050.0).unwrap_err();
    assert!(refused.is_unsupported());
    assert_eq!(refused.to_string(), "`out` does not offer 22050 Hz");

    let near = backend.set_sample_rate("out", 48_000.4).unwrap();
    assert_eq!(near.nominal_sample_rate, 48_000.4);

    let far = backend.set_sample_rate("out", 48_000.6);
    assert!(far.is_err());
    assert_eq!(
        backend.list_devices().unwrap()[0].nominal_sample_rate,
        48_000.4
    );

    let offered = backend.set_sample_rate("out", 96_000.0).unwrap();
    assert_eq!(offered.nominal_sample_rate, 96_000.0);
}

#[test]
fn any_positive_rate_is_accepted_when_the_device_lists_none() {
    let mut device = sample_output("open", "Open");
    device.available_sample_rates.clear();
    let backend = FakeBackend::with_devices(vec![device]);
    let updated = backend.set_sample_rate("open", 192_000.0).unwrap();
    assert_eq!(updated.nominal_sample_rate, 192_000.0);
}

#[test]
fn app_controls_fail_for_an_app_that_is_not_playing() {
    let backend = FakeBackend::default();
    backend.set_processes(vec![sample_process("player", "Player", 1)]);
    for result in [
        backend.set_app_mute("Player ", true),
        backend.set_app_mute("absent", true),
    ] {
        let error = result.expect_err("unknown app must fail");
        assert_eq!(error.code(), "apps.not_found");
    }
    backend.set_app_mute("PLAYER", true).unwrap();
    assert_eq!(backend.list_audio_processes().unwrap()[0].muted, Some(true));
}

#[test]
fn removed_devices_disappear_and_coalesced_writes_hit_the_same_rules() {
    let backend = FakeBackend::with_devices(vec![sample_output("a", "A"), sample_output("b", "B")]);
    CoalesceSink::write(&backend, "a", 0.8).unwrap();
    assert_eq!(backend.get_volume("a").unwrap().unwrap().level, 0.8);
    assert_eq!(
        CoalesceSink::write(&backend, "gone", 0.8)
            .unwrap_err()
            .code(),
        "devices.not_found"
    );

    backend.remove_device("a");
    assert_eq!(backend.list_devices().unwrap().len(), 1);
    assert_eq!(
        backend.get_volume("a").unwrap_err().code(),
        "devices.not_found"
    );
}

#[test]
fn emit_prunes_monitors_whose_receiver_is_gone() {
    let backend = FakeBackend::default();
    let kept = backend.monitor().expect("monitor");
    let (sender, abandoned) = mpsc::channel();
    drop(abandoned);
    backend
        .state
        .lock()
        .expect("fake state")
        .monitor_senders
        .push((u64::MAX, sender));
    assert_eq!(backend.with_state(|state| state.monitor_senders.len()), 2);
    backend.emit(DeviceEvent::Devices);
    assert_eq!(backend.with_state(|state| state.monitor_senders.len()), 1);
    assert_eq!(
        kept.receiver
            .recv_timeout(std::time::Duration::from_secs(1)),
        Ok(DeviceEvent::Devices)
    );
}
