//! Shared device model: stable codes, error messages, capability presets and
//! the serde defaults the UI relies on.

use super::*;

#[test]
fn every_transport_code_maps_and_unknown_codes_fall_back() {
    let table = [
        (0, Transport::BuiltIn),
        (1, Transport::Usb),
        (2, Transport::Bluetooth),
        (3, Transport::Virtual),
        (4, Transport::Aggregate),
        (5, Transport::Hdmi),
        (6, Transport::DisplayPort),
        (7, Transport::AirPlay),
        (8, Transport::Thunderbolt),
        (9, Transport::FireWire),
        (10, Transport::Pci),
        (11, Transport::Unknown),
        (u32::MAX, Transport::Unknown),
    ];
    for (code, expected) in table {
        assert_eq!(Transport::from_code(code), expected, "code {code}");
    }
}

#[test]
fn platform_names_are_the_ones_the_ui_reads() {
    let table = [
        (Platform::Mac, "mac"),
        (Platform::Win, "win"),
        (Platform::Linux, "linux"),
    ];
    for (platform, name) in table {
        assert_eq!(platform.as_str(), name);
        let json = serde_json::to_string(&platform).unwrap();
        assert_eq!(json, format!("\"{name}\""));
    }
}

#[test]
fn every_error_variant_has_a_code_and_a_readable_message() {
    let table = [
        (
            DeviceError::Unsupported("nope".into()),
            "devices.unsupported",
            "nope",
            true,
        ),
        (
            DeviceError::NotFound("out".into()),
            "devices.not_found",
            "audio device `out` was not found",
            false,
        ),
        (
            DeviceError::AppNotFound("Player".into()),
            "apps.not_found",
            "app `Player` is not playing",
            false,
        ),
        (
            DeviceError::CoreAudio("-10851".into()),
            "devices.core_audio",
            "Core Audio: -10851",
            false,
        ),
        (
            DeviceError::Invalid("volume".into()),
            "devices.invalid",
            "invalid request: volume",
            false,
        ),
        (
            DeviceError::Io("pipe".into()),
            "devices.io",
            "I/O error: pipe",
            false,
        ),
    ];
    for (error, code, message, unsupported) in table {
        assert_eq!(error.code(), code);
        assert_eq!(error.to_string(), message);
        assert_eq!(error.is_unsupported(), unsupported, "{code}");
    }
}

#[test]
fn platform_unsupported_names_the_platform_before_the_detail() {
    let error = DeviceError::platform_unsupported("no `pactl`");
    assert!(error.is_unsupported());
    assert_eq!(error.code(), "devices.unsupported");
    assert_eq!(
        error.to_string(),
        "this platform cannot control audio devices: no `pactl`"
    );
}

#[test]
fn capability_presets_set_the_flags_they_promise() {
    struct Expect {
        list: bool,
        volume: bool,
        mute: bool,
        exclusions: bool,
        ducking: bool,
        mixer: bool,
        max: u32,
    }
    let cases = [
        (
            ProcessAudioCapability::unsupported("x"),
            Expect {
                list: false,
                volume: false,
                mute: false,
                exclusions: false,
                ducking: false,
                mixer: false,
                max: 100,
            },
        ),
        (
            ProcessAudioCapability::listing_only("x"),
            Expect {
                list: true,
                volume: false,
                mute: false,
                exclusions: false,
                ducking: false,
                mixer: false,
                max: 100,
            },
        ),
        (
            ProcessAudioCapability::listing_with_exclusions("x"),
            Expect {
                list: true,
                volume: false,
                mute: false,
                exclusions: true,
                ducking: false,
                mixer: false,
                max: 100,
            },
        ),
        (
            ProcessAudioCapability::system_mixer(150, "x"),
            Expect {
                list: true,
                volume: true,
                mute: true,
                exclusions: false,
                ducking: false,
                mixer: true,
                max: 150,
            },
        ),
        (
            ProcessAudioCapability::per_app("x"),
            Expect {
                list: true,
                volume: true,
                mute: true,
                exclusions: true,
                ducking: true,
                mixer: false,
                max: 200,
            },
        ),
    ];
    for (capability, expect) in cases {
        assert_eq!(capability.list_processes, expect.list);
        assert_eq!(capability.per_app_volume, expect.volume);
        assert_eq!(capability.per_app_mute, expect.mute);
        assert_eq!(capability.exclusions, expect.exclusions);
        assert_eq!(capability.ducking, expect.ducking);
        assert_eq!(capability.system_mixer, expect.mixer);
        assert_eq!(capability.max_level, expect.max);
        assert_eq!(capability.detail.as_deref(), Some("x"));
    }
}

#[test]
fn older_capability_json_defaults_to_unity_and_no_mixer() {
    let json =
        r#"{"listProcesses":true,"perAppVolume":false,"perAppMute":false,"exclusions":true}"#;
    let capability: ProcessAudioCapability = serde_json::from_str(json).unwrap();
    assert_eq!(capability.max_level, 100);
    assert!(!capability.ducking);
    assert!(!capability.system_mixer);
    assert_eq!(capability.detail, None);
}

#[test]
fn process_without_level_or_mute_reads_as_unset() {
    let json = r#"{"pid":42,"bundleId":"org.player","name":"Player","runningOutput":true,"runningInput":false}"#;
    let process: AudioProcess = serde_json::from_str(json).unwrap();
    assert_eq!(process.key(), "org.player");
    assert_eq!(process.level, None);
    assert_eq!(process.muted, None);
}

#[test]
fn device_kind_helpers_follow_channel_counts() {
    let mut device = AudioDevice {
        uid: "d".into(),
        name: "D".into(),
        kind: DeviceKind::Output,
        transport: Transport::Usb,
        output_channels: 0,
        input_channels: 0,
        nominal_sample_rate: 48_000.0,
        available_sample_rates: vec![],
        sample_rate_reason: None,
        is_default_output: false,
        is_default_input: false,
        alive: true,
        volume: None,
        mute: None,
    };
    assert!(!device.is_output() && !device.is_input());
    device.input_channels = 1;
    assert!(!device.is_output() && device.is_input());
    device.output_channels = 2;
    assert!(device.is_output() && device.is_input());
}

#[test]
fn device_events_serialise_with_their_kind_tag() {
    let table = [
        (DeviceEvent::Devices, r#"{"kind":"devices"}"#),
        (DeviceEvent::DefaultOutput, r#"{"kind":"defaultOutput"}"#),
        (DeviceEvent::DefaultInput, r#"{"kind":"defaultInput"}"#),
        (DeviceEvent::Volume, r#"{"kind":"volume"}"#),
    ];
    for (event, json) in table {
        assert_eq!(serde_json::to_string(&event).unwrap(), json);
        let back: DeviceEvent = serde_json::from_str(json).unwrap();
        assert_eq!(back, event);
    }
}
