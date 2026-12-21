//! Volume, mute, process and app-mixer commands against the scripted fake
//! `pactl`: every written level, mute and failure path is checked.

use super::fake_pactl::{make_backend, sink, stereo, FakePactl, INPUTS, SINKS};
use crate::service::DeviceBackend;
use crate::types::DeviceError;
use serde_json::json;
use serde_json::Value;

#[test]
fn set_default_output_uses_the_full_sink_name_and_reports_refusals() {
    let pactl = FakePactl::new();
    pactl.ok(
        SINKS,
        json!([sink(
            1,
            "dev-default.99",
            "Desk DAC",
            false,
            stereo(65536, 65536),
            json!({}),
        )])
        .to_string(),
    );
    pactl.ok("set-default-sink dev-default.99", "");
    let backend = make_backend(&pactl);
    backend
        .set_default_output("dev-default")
        .expect("set default");
    assert!(pactl
        .calls()
        .contains(&"set-default-sink dev-default.99".to_string()));

    let missing = FakePactl::new();
    missing.ok(SINKS, "[]");
    let error = make_backend(&missing)
        .set_default_output("dev-gone")
        .unwrap_err();
    assert!(matches!(error, DeviceError::NotFound(_)), "{error:?}");
    assert_eq!(
        missing.calls(),
        [SINKS],
        "no set command for a missing sink"
    );

    let refused = FakePactl::new();
    refused.ok(
        SINKS,
        json!([sink(
            1,
            "dev-default-refused",
            "Desk DAC",
            false,
            stereo(65536, 65536),
            json!({}),
        )])
        .to_string(),
    );
    refused.fail(
        "set-default-sink dev-default-refused",
        DeviceError::Io("permission denied".into()),
    );
    let error = make_backend(&refused)
        .set_default_output("dev-default-refused")
        .unwrap_err();
    assert!(error.to_string().contains("permission denied"), "{error}");
}

#[test]
fn volume_reads_the_loudest_channel_and_writes_the_scaled_channels() {
    let pactl = FakePactl::new();
    let initial = json!([sink(
        1,
        "dev-vol.99",
        "DAC",
        false,
        stereo(32768, 16384),
        json!({"device.bus": "usb"}),
    )]);
    let updated = json!([sink(
        1,
        "dev-vol.99",
        "DAC",
        false,
        stereo(26214, 13107),
        json!({"device.bus": "usb"}),
    )]);
    pactl.ok(SINKS, initial.to_string());
    pactl.ok("set-sink-volume dev-vol.99 32768 16384", "");
    pactl.ok(SINKS, updated.to_string());

    let backend = make_backend(&pactl);
    let read = backend.get_volume("dev-vol").unwrap().expect("volume");
    assert!((read.level - 0.5).abs() < 1e-6);
    assert_eq!(read.path, "hardware");
    assert!(read.writable);

    let written = backend.set_volume("dev-vol", 0.5).expect("set volume");
    assert!((written.level - 0.4).abs() < 1e-3, "{written:?}");
    assert_eq!(
        pactl.calls(),
        [
            SINKS,
            SINKS,
            "set-sink-volume dev-vol.99 32768 16384",
            SINKS
        ]
    );
}

#[test]
fn volume_refuses_non_finite_values_errors_and_missing_controls() {
    let pactl = FakePactl::new();
    let backend = make_backend(&pactl);
    for level in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let error = backend.set_volume("dev-anything", level).unwrap_err();
        assert!(matches!(error, DeviceError::Invalid(_)), "{error:?}");
    }
    assert!(pactl.calls().is_empty(), "invalid levels never run pactl");

    let quiet = FakePactl::new();
    quiet.ok(
        SINKS,
        json!([sink(
            1,
            "dev-unwritable",
            "DAC",
            false,
            json!({}),
            json!({}),
        )])
        .to_string(),
    );
    quiet.ok("set-sink-volume dev-unwritable 32768", "");
    let backend = make_backend(&quiet);
    assert_eq!(backend.get_volume("dev-unwritable").unwrap(), None);
    let error = backend.set_volume("dev-unwritable", 0.5).unwrap_err();
    assert!(
        matches!(error, DeviceError::Unsupported(ref message) if message.contains("no volume control")),
        "{error:?}"
    );

    let failing = FakePactl::new();
    failing.ok(
        SINKS,
        json!([sink(
            1,
            "dev-failvol",
            "DAC",
            false,
            stereo(65536, 65536),
            json!({}),
        )])
        .to_string(),
    );
    failing.fail(
        "set-sink-volume dev-failvol 65536 65536",
        DeviceError::Io("device gone".into()),
    );
    let error = make_backend(&failing)
        .set_volume("dev-failvol", 1.0)
        .unwrap_err();
    assert!(error.to_string().contains("device gone"), "{error}");
    assert_eq!(
        failing.count(SINKS),
        1,
        "a failed write is not followed by a re-read"
    );
}

#[test]
fn mute_reads_writes_and_propagates_failures() {
    let pactl = FakePactl::new();
    let initial = json!([sink(
        1,
        "dev-mute.3",
        "DAC",
        false,
        stereo(65536, 65536),
        json!({}),
    )]);
    let muted = json!([sink(
        1,
        "dev-mute.3",
        "DAC",
        true,
        stereo(65536, 65536),
        json!({}),
    )]);
    pactl.ok(SINKS, initial.to_string());
    pactl.ok("set-sink-mute dev-mute.3 1", "");
    pactl.ok(SINKS, muted.to_string());

    let backend = make_backend(&pactl);
    let before = backend.get_mute("dev-mute").unwrap().expect("mute");
    assert!(!before.muted);
    let after = backend.set_mute("dev-mute", true).expect("set mute");
    assert!(after.muted);
    assert_eq!(
        pactl.calls(),
        [SINKS, SINKS, "set-sink-mute dev-mute.3 1", SINKS]
    );

    let failing = FakePactl::new();
    failing.ok(
        SINKS,
        json!([sink(
            1,
            "dev-mutefail",
            "DAC",
            false,
            stereo(65536, 65536),
            json!({}),
        )])
        .to_string(),
    );
    failing.fail(
        "set-sink-mute dev-mutefail 0",
        DeviceError::Io("mute refused".into()),
    );
    let error = make_backend(&failing)
        .set_mute("dev-mutefail", false)
        .unwrap_err();
    assert!(error.to_string().contains("mute refused"), "{error}");

    let missing = FakePactl::new();
    missing.ok(SINKS, "[]");
    assert!(matches!(
        make_backend(&missing).get_mute("dev-nomute"),
        Err(DeviceError::NotFound(_))
    ));
}

fn app_input(index: u32, identifier: &str, channels: Value) -> Value {
    let properties = json!({
        "application.name": identifier,
        "application.process.id": index.to_string(),
    });
    json!({
        "index": index,
        "sink": 1,
        "corked": false,
        "mute": false,
        "channel_map": "front-left,front-right",
        "volume": channels,
        "properties": properties,
    })
}

#[test]
fn app_levels_and_mutes_touch_only_matching_streams_and_tolerate_partial_failures() {
    let pactl = FakePactl::new();
    let inputs = json!([
        app_input(201, "Music", stereo(65536, 32768)),
        app_input(202, "Music", stereo(1000, 1000)),
        {
            "index": 203,
            "properties": {
                "application.name": "Other",
                "application.process.binary": "other",
                "application.process.id": "99"
            }
        },
        {
            "index": 204,
            "properties": {
                "node.name": "neutrafi-output",
                "application.name": "Neutrafi output",
                "application.process.id": "98"
            }
        },
        {
            "index": 205,
            "properties": {
                "application.name": "Music",
                "application.process.binary": "neutrafi",
                "application.process.id": "97"
            }
        }
    ]);
    pactl.ok(INPUTS, inputs.to_string());
    pactl.ok(INPUTS, inputs.to_string());
    pactl.ok(INPUTS, inputs.to_string());
    pactl.ok("set-sink-input-volume 201 98304 49152", "");
    pactl.fail(
        "set-sink-input-volume 202 98304 98304",
        DeviceError::Io("stream vanished".into()),
    );
    pactl.fail(
        "set-sink-input-mute 201 1",
        DeviceError::Io("no mute".into()),
    );
    pactl.ok("set-sink-input-mute 202 1", "");

    let backend = make_backend(&pactl);
    let mixer = backend.app_mixer().expect("system mixer");
    mixer
        .set_app_level("Music", 999)
        .expect("one stream worked");
    mixer.set_app_mute("Music", true).expect("one mute worked");

    let calls = pactl.calls();
    assert!(calls.contains(&"set-sink-input-volume 201 98304 49152".to_string()));
    assert!(calls.contains(&"set-sink-input-mute 202 1".to_string()));
    assert!(!calls.iter().any(|call| call.contains(" 203")), "{calls:?}");
    assert!(!calls.iter().any(|call| call.contains(" 204")), "{calls:?}");
    assert!(!calls.iter().any(|call| call.contains(" 205")), "{calls:?}");
}

#[test]
fn app_levels_and_mutes_report_errors_when_no_stream_succeeds_or_matches() {
    let failing = FakePactl::new();
    let one = json!([app_input(301, "Video", stereo(65536, 65536))]);
    failing.ok(INPUTS, one.to_string());
    failing.ok(INPUTS, one.to_string());
    failing.fail(
        "set-sink-input-volume 301 65536 65536",
        DeviceError::Io("level refused".into()),
    );
    failing.fail(
        "set-sink-input-mute 301 0",
        DeviceError::Io("mute refused".into()),
    );
    let backend = make_backend(&failing);
    let mixer = backend.app_mixer().expect("system mixer");
    let level_error = mixer.set_app_level("Video", 100).unwrap_err();
    assert!(
        level_error.to_string().contains("level refused"),
        "{level_error}"
    );
    let mute_error = mixer.set_app_mute("Video", false).unwrap_err();
    assert!(
        mute_error.to_string().contains("mute refused"),
        "{mute_error}"
    );

    let missing = FakePactl::new();
    missing.ok(INPUTS, "[]");
    missing.ok(INPUTS, "[]");
    let backend = make_backend(&missing);
    let mixer = backend.app_mixer().expect("system mixer");
    let error = mixer.set_app_level("Ghost", 50).unwrap_err();
    assert!(matches!(error, DeviceError::AppNotFound(_)), "{error:?}");
    let error = mixer.set_app_mute("Ghost", true).unwrap_err();
    assert!(matches!(error, DeviceError::AppNotFound(_)), "{error:?}");
}

#[test]
fn process_capability_reports_mixer_reasons_and_caches_success() {
    let unsupported = FakePactl::new();
    unsupported.fail(INPUTS, DeviceError::Unsupported("no sink inputs".into()));
    let backend = make_backend(&unsupported);
    let capability = backend.process_capability();
    assert!(!capability.system_mixer);
    assert_eq!(capability.detail.as_deref(), Some("no sink inputs"));
    assert!(backend.app_mixer().is_none());

    let down = FakePactl::new();
    down.fail(INPUTS, DeviceError::Io("Connection refused".into()));
    let backend = make_backend(&down);
    let capability = backend.process_capability();
    assert!(!capability.system_mixer);
    let detail = capability.detail.expect("reason");
    assert!(
        detail.contains("running PipeWire or PulseAudio server")
            && detail.contains("Connection refused"),
        "{detail}"
    );

    let working = FakePactl::new();
    working.ok(INPUTS, "[]");
    let backend = make_backend(&working);
    let capability = backend.process_capability();
    assert!(capability.system_mixer);
    assert!(capability.list_processes && capability.per_app_volume && capability.per_app_mute);
    assert_eq!(capability.max_level, 150);
    assert!(capability
        .detail
        .as_deref()
        .is_some_and(|detail| detail.contains("volume mixer")));
    assert!(backend.app_mixer().is_some());
    assert!(backend.process_capability().system_mixer);
    assert_eq!(working.count(INPUTS), 1, "success is remembered");
}

#[test]
fn listing_processes_reports_apps_and_malformed_output() {
    let pactl = FakePactl::new();
    let inputs = json!([
        app_input(401, "Music", stereo(32768, 16384)),
        app_input(402, "Video", stereo(65536, 65536)),
    ]);
    pactl.ok(INPUTS, inputs.to_string());
    let processes = make_backend(&pactl)
        .list_audio_processes()
        .expect("processes");
    let names: Vec<&str> = processes
        .iter()
        .map(|process| process.bundle_id.as_str())
        .collect();
    assert_eq!(names, ["Music", "Video"]);
    assert_eq!(processes[0].level, Some(50));

    let broken = FakePactl::new();
    broken.ok(INPUTS, "not json");
    let error = make_backend(&broken).list_audio_processes().unwrap_err();
    assert!(error.to_string().contains("sink input list"), "{error}");
}
