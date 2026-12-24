//! PipeWire/pactl JSON model edge cases: unknown bus, channel-map mismatch,
//! app-name fallbacks and malformed sink-input lists.

use crate::linux::model::{ordered_volumes, parse_sink_inputs, ChannelVolume, Sink, SinkInput};
use crate::types::{DeviceError, Transport};
use std::collections::BTreeMap;

fn sink_input(properties: &str, channel_map: &str, volume: &str) -> SinkInput {
    let json = format!(
        r#"{{"index": 7, "channel_map": "{channel_map}", "volume": {volume}, "properties": {properties}}}"#
    );
    serde_json::from_str(&json).expect("sink input json")
}

#[test]
fn unknown_or_missing_bus_maps_to_unknown_transport() {
    let table = [
        (r#"{"device.bus": "usb"}"#, Transport::Usb),
        (r#"{"device.bus": "bluetooth"}"#, Transport::Bluetooth),
        (r#"{"device.bus": "pci"}"#, Transport::Pci),
        (r#"{"device.bus": "firewire"}"#, Transport::Unknown),
        (r#"{"device.bus": 3}"#, Transport::Unknown),
        (r#"{}"#, Transport::Unknown),
    ];
    for (properties, expected) in table {
        let json = format!(r#"{{"name": "alsa_output", "properties": {properties}}}"#);
        let sink: Sink = serde_json::from_str(&json).unwrap();
        assert_eq!(sink.transport(), expected, "{properties}");
    }
}

#[test]
fn an_output_with_nothing_plugged_in_is_not_connected() {
    let speaker = r#"{"name": "speaker", "availability": "availability unknown"}"#;
    let jack = r#"{"name": "jack", "availability": "not available"}"#;
    let hdmi = r#"{"name": "hdmi", "availability": "available"}"#;
    let table = [
        // The port in use decides.
        (format!("[{speaker}, {jack}]"), r#""speaker""#, true),
        (format!("[{speaker}, {jack}]"), r#""jack""#, false),
        (format!("[{hdmi}]"), r#""hdmi""#, true),
        // With no port in use, one that can play is enough.
        (format!("[{jack}, {hdmi}]"), "null", true),
        (format!("[{jack}]"), "null", false),
        // USB and network sinks have no ports.
        ("[]".to_string(), "null", true),
    ];
    for (ports, active, expected) in table {
        let json = format!(r#"{{"name": "out", "ports": {ports}, "active_port": {active}}}"#);
        let sink: Sink = serde_json::from_str(&json).unwrap();
        assert_eq!(sink.into_device(None).alive, expected, "{json}");
    }
}

#[test]
fn channel_volumes_fall_back_to_map_order_on_mismatch() {
    let volume: BTreeMap<String, ChannelVolume> = serde_json::from_str(
        r#"{"front-left": {"value": 10}, "front-right": {"value": 20}, "rear": {"value": 30}}"#,
    )
    .unwrap();
    // The map names only two of the three channels, so the mapped values are
    // not the whole set: every volume is returned in the volume table's order.
    assert_eq!(
        ordered_volumes("front-right,front-left", &volume),
        vec![10, 20, 30]
    );
    // A complete map orders the values by the map.
    assert_eq!(
        ordered_volumes("front-right,rear,front-left", &volume),
        vec![20, 30, 10]
    );
    assert_eq!(ordered_volumes("", &BTreeMap::new()), Vec::<u32>::new());
}

#[test]
fn app_name_falls_back_from_generic_names_to_binary_then_id() {
    let cases = [
        // Generic name with a binary: the binary wins.
        (
            r#"{"application.name": "Chromium", "application.process.binary": "chrome"}"#,
            "chrome",
        ),
        // Named app: the name wins.
        (
            r#"{"application.name": "Spotify", "application.process.binary": "spotify"}"#,
            "Spotify",
        ),
        // No name: the binary is used.
        (r#"{"application.process.binary": "mpv"}"#, "mpv"),
        // Empty name and empty binary: the identifier is used.
        (r#"{"application.name": "  "}"#, "org.example.Player"),
        // ALSA plug-in names are generic too.
        (
            r#"{"application.name": "ALSA plug-in [mpv]", "application.process.binary": "mpv"}"#,
            "mpv",
        ),
    ];
    for (properties, expected) in cases {
        let input = sink_input(properties, "", "{}");
        let identifier = input
            .identifier()
            .unwrap_or_else(|| "org.example.Player".to_string());
        assert_eq!(input.name(&identifier), expected, "{properties}");
    }
}

#[test]
fn sink_input_channel_volumes_use_the_map_when_it_matches() {
    let input = sink_input(
        "{}",
        "front-left,front-right",
        r#"{"front-left": {"value": 65536}, "front-right": {"value": 32768}}"#,
    );
    assert_eq!(input.channel_volumes(), vec![65536, 32768]);
}

#[test]
fn malformed_sink_input_list_is_an_io_error_with_context() {
    for json in ["", "{}", "[{\"index\": \"seven\"}]", "[{\"corked\": true}]"] {
        match parse_sink_inputs(json) {
            Err(DeviceError::Io(message)) => {
                assert!(message.contains("sink input list"), "{json}: {message}");
            }
            other => panic!("{json}: expected an io error, got {other:?}"),
        }
    }
    assert_eq!(parse_sink_inputs("[]").unwrap().len(), 0);
}
