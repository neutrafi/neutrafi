use super::*;

fn source(name: &str) -> NodeProps {
    NodeProps {
        id: 7,
        name: name.to_owned(),
        description: format!("{name} description"),
        source: true,
        channels: 2,
        ..NodeProps::default()
    }
}

#[test]
fn maps_a_source_to_an_input_device() {
    let node = NodeProps {
        rate: Some(44_100),
        bus: Some("usb".to_owned()),
        ..source("umik")
    };
    let device = input_device(&node, Some("umik"), Some(48_000)).expect("an input");
    assert_eq!(device.uid, "umik");
    assert_eq!(device.name, "umik description");
    assert_eq!(device.input_channels, 2);
    assert_eq!(device.output_channels, 0);
    assert_eq!(device.transport, TransportType::Usb);
    assert_eq!(device.nominal_sample_rate, 44_100.0);
    assert!(device.available_sample_rates.is_empty());
    assert!(device.is_default);
}

#[test]
fn rate_falls_back_to_the_graph_clock_then_zero() {
    let node = source("mic");
    let with_clock = input_device(&node, None, Some(48_000)).expect("an input");
    assert_eq!(with_clock.nominal_sample_rate, 48_000.0);
    assert!(!with_clock.is_default);
    let unknown = input_device(&node, None, None).expect("an input");
    assert_eq!(unknown.nominal_sample_rate, 0.0);
}

#[test]
fn sinks_monitors_neutrafi_nodes_and_channelless_nodes_are_not_inputs() {
    let sink = NodeProps {
        source: false,
        ..source("speakers")
    };
    assert!(input_device(&sink, None, None).is_none());
    assert!(input_device(&source("speakers.monitor"), None, None).is_none());
    assert!(input_device(&source(SINK_NODE_NAME), None, None).is_none());
    assert!(input_device(&source(OUTPUT_NODE_NAME), None, None).is_none());
    let silent = NodeProps {
        channels: 0,
        ..source("unknown")
    };
    assert!(input_device(&silent, None, None).is_none());
}

#[test]
fn transport_follows_bus_and_api() {
    let with = |bus: Option<&str>, api: Option<&str>, is_virtual: bool| {
        transport(&NodeProps {
            bus: bus.map(str::to_owned),
            api: api.map(str::to_owned),
            is_virtual,
            ..NodeProps::default()
        })
    };
    assert_eq!(with(Some("usb"), Some("alsa"), false), TransportType::Usb);
    assert_eq!(
        with(Some("bluetooth"), None, false),
        TransportType::Bluetooth
    );
    assert_eq!(with(None, Some("bluez5"), false), TransportType::Bluetooth);
    assert_eq!(
        with(Some("pci"), Some("alsa"), false),
        TransportType::BuiltIn
    );
    assert_eq!(with(Some("firewire"), None, false), TransportType::Unknown);
    assert_eq!(with(None, Some("alsa"), false), TransportType::Unknown);
    assert_eq!(with(Some("usb"), None, true), TransportType::Virtual);
}

#[test]
fn channel_count_reads_channels_then_positions() {
    assert_eq!(channel_count(Some("6"), Some("[ FL FR ]")), 6);
    assert_eq!(channel_count(None, Some("[ FL FR ]")), 2);
    assert_eq!(channel_count(None, Some("[ MONO ]")), 1);
    assert_eq!(channel_count(Some("x"), Some("[ FL FR AUX2 ]")), 3);
    assert_eq!(channel_count(None, None), 0);
}
