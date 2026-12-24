use super::*;
use crate::routes::tests::route;
use crate::volume::SinkVolume;
use pipewire::spa::param::ParamType;

fn sink(id: u32, name: &str, priority: i32) -> SinkEntry {
    SinkEntry {
        id,
        name: name.to_owned(),
        description: format!("{name} description"),
        priority,
        rate: None,
        channels: 0,
        bluetooth: false,
        card: None,
        serial: None,
        volume: None,
    }
}

fn graph_with(sinks: &[SinkEntry]) -> Graph {
    let mut graph = Graph::default();
    for entry in sinks {
        graph.add_sink(entry.clone());
    }
    graph
}

#[test]
fn metadata_names_parse_and_format_as_json() {
    assert_eq!(format_name("neutrafi"), r#"{"name":"neutrafi"}"#);
    assert_eq!(
        parse_name(r#"{"name":"fake-speakers"}"#).as_deref(),
        Some("fake-speakers")
    );
    assert_eq!(parse_name(r#"{"name":""}"#), None);
    assert_eq!(parse_name(r#"{"other":"x"}"#), None);
    assert_eq!(parse_name("not json"), None);
}

#[test]
fn configured_and_effective_defaults_read_from_metadata() {
    let mut graph = Graph::default();
    graph.set(Meta::Default, KEY_CONFIGURED, Some(r#"{"name":"a"}"#));
    graph.set(Meta::Default, KEY_EFFECTIVE, Some(r#"{"name":"b"}"#));
    assert_eq!(graph.configured_name().as_deref(), Some("a"));
    assert_eq!(graph.effective_name().as_deref(), Some("b"));
    graph.set(Meta::Default, KEY_CONFIGURED, None);
    assert_eq!(graph.configured_name(), None);
    graph.set(Meta::Default, KEY_EFFECTIVE, Some("garbage"));
    assert_eq!(graph.effective_name(), None);
}

#[test]
fn clear_forgets_every_key_of_one_metadata_object() {
    let mut graph = Graph::default();
    graph.set(Meta::Default, KEY_CONFIGURED, Some(r#"{"name":"a"}"#));
    graph.set(Meta::Settings, KEY_CLOCK_RATE, Some("44100"));
    graph.clear(Meta::Default);
    assert_eq!(graph.configured_name(), None);
    assert_eq!(graph.clock_rate(), Some(44_100));
}

#[test]
fn clock_settings_parse_and_missing_values_are_none() {
    let mut graph = Graph::default();
    assert_eq!(graph.clock_rate(), None);
    assert_eq!(graph.clock_quantum(), None);
    graph.set(Meta::Settings, KEY_CLOCK_RATE, Some(" 48000 "));
    graph.set(Meta::Settings, KEY_CLOCK_QUANTUM, Some("256"));
    assert_eq!(graph.clock_rate(), Some(48_000));
    assert_eq!(graph.clock_quantum(), Some(256));
}

#[test]
fn removing_a_sink_returns_it_once() {
    let mut graph = graph_with(&[sink(7, "a", 1)]);
    assert_eq!(
        graph.remove(7).map(|removed| match removed {
            Removed::Sink(sink) => sink.name,
            Removed::Stream(_) => String::new(),
        }),
        Some("a".to_owned())
    );
    assert_eq!(graph.remove(7), None);
    assert!(graph.sink("a").is_none());
}

#[test]
fn streams_and_their_formats_are_forgotten_with_the_node() {
    let mut graph = Graph::default();
    graph.add_stream(12);
    graph.set_format(12, crate::format::Kind::Encoded);
    graph.set_target(12, Some(("Spa:Id".into(), "7".into())));
    assert!(graph.has_stream(12));
    assert_eq!(graph.remove(12), Some(Removed::Stream(12)));
    assert!(!graph.has_stream(12));
    assert_eq!(graph.format(12), None);
    assert_eq!(graph.target(12), None);
    assert_eq!(graph.remove(12), None);
}

#[test]
fn targets_are_kept_per_node_and_cleared_with_the_default_object() {
    let mut graph = Graph::default();
    graph.set_target(5, Some(("Spa:Id".into(), "40".into())));
    graph.set_target(6, Some(("Spa:String".into(), "fake".into())));
    assert_eq!(graph.target(5), Some(&("Spa:Id".into(), "40".into())));
    graph.set_target(5, None);
    assert_eq!(graph.target(5), None);
    graph.clear(Meta::Default);
    assert_eq!(graph.target(6), None);
}

#[test]
fn a_stream_is_pinned_elsewhere_only_to_a_sink_that_is_there() {
    let mut graph = Graph::default();
    for (id, name, serial) in [(30, "neutrafi", 42), (31, "headphones", 41)] {
        graph.add_sink(SinkEntry {
            serial: Some(serial),
            ..sink(id, name, 0)
        });
    }
    let object = |value: &str| Some(("Spa:Id".to_string(), value.to_string()));
    for (target, node, expected) in [
        (None, None, false),
        (object("41"), None, true),
        (object("headphones"), None, true),
        (object("42"), None, false),
        (object("neutrafi"), None, false),
        (object("neutrafi.5"), None, false),
        (object("-1"), None, false),
        (object(""), None, false),
        // A sink that is gone: the session manager plays on the default.
        (object("7"), None, false),
        // The older key counts only without the newer one.
        (None, Some("31"), true),
        (None, Some("30"), false),
        (None, Some("-1"), false),
        (object("42"), Some("31"), false),
    ] {
        graph.set_target(9, target.clone());
        graph.set_target_node(9, node);
        assert_eq!(graph.pinned_elsewhere(9), expected, "{target:?} {node:?}");
    }
}

#[test]
fn the_serial_of_a_sink_that_is_gone_is_no_live_target() {
    let mut graph = Graph::default();
    graph.add_sink(SinkEntry {
        serial: Some(41),
        ..sink(31, "headphones", 0)
    });
    assert!(!graph.has_live_target(9));
    for (value, expected) in [("41", true), ("-1", true), ("42", false)] {
        graph.set_target(9, Some(("Spa:Id".into(), value.into())));
        assert_eq!(graph.has_live_target(9), expected, "{value}");
    }
}

#[test]
fn points_to_neutrafi_recognizes_the_name_and_serial() {
    assert!(points_to_neutrafi("neutrafi", None));
    assert!(points_to_neutrafi("42", Some(42)));
    assert!(!points_to_neutrafi("41", Some(42)));
    assert!(!points_to_neutrafi("42", None));
    assert!(!points_to_neutrafi("-1", Some(42)));
    assert!(!points_to_neutrafi("", Some(42)));
}

#[test]
fn sink_props_merge_into_the_volume_and_a_mute_alone_keeps_the_levels() {
    let mut graph = graph_with(&[sink(3, "fake-speakers", 1000)]);
    graph.note_sink_props(
        3,
        Props {
            volumes: Some(vec![0.4, 0.5]),
            mute: None,
            ..Props::default()
        },
    );
    let volume = graph.sink("fake-speakers").and_then(|s| s.volume.clone());
    assert_eq!(
        volume,
        Some(SinkVolume {
            volumes: vec![0.4, 0.5],
            mute: false
        })
    );
    graph.note_sink_props(
        3,
        Props {
            mute: Some(true),
            ..Props::default()
        },
    );
    let volume = graph.sink("fake-speakers").and_then(|s| s.volume.clone());
    assert_eq!(
        volume,
        Some(SinkVolume {
            volumes: vec![0.4, 0.5],
            mute: true
        })
    );
}

#[test]
fn target_is_the_previous_default_when_it_is_a_real_sink() {
    let graph = graph_with(&[
        sink(1, "fake-speakers", 1000),
        sink(2, "fake-headphones", 900),
    ]);
    assert_eq!(
        choose_target(&graph, Some("fake-headphones".into())).as_deref(),
        Some("fake-headphones")
    );
}

#[test]
fn target_falls_back_to_the_effective_default_then_priority() {
    let mut graph = graph_with(&[
        sink(1, "fake-speakers", 1000),
        sink(2, "fake-headphones", 900),
    ]);
    assert_eq!(
        choose_target(&graph, None).as_deref(),
        Some("fake-speakers")
    );
    graph.set(
        Meta::Default,
        KEY_EFFECTIVE,
        Some(r#"{"name":"fake-headphones"}"#),
    );
    assert_eq!(
        choose_target(&graph, None).as_deref(),
        Some("fake-headphones")
    );
}

#[test]
fn an_output_that_is_not_plugged_in_is_the_last_choice() {
    let hdmi = SinkEntry {
        card: Some((50, 3)),
        ..sink(1, "hdmi", 1000)
    };
    let mut graph = graph_with(&[hdmi, sink(2, "speakers", 900)]);
    let hdmi_or_speakers = |graph: &Graph| {
        let configured = choose_target(graph, Some("hdmi".into()));
        let by_priority = choose_target(graph, None);
        assert_eq!(configured, by_priority);
        configured.expect("an output")
    };
    assert_eq!(
        hdmi_or_speakers(&graph),
        "hdmi",
        "its card is not known yet"
    );
    graph
        .routes_mut(50)
        .note(1, ParamType::Route, &route(3, false));
    assert_eq!(hdmi_or_speakers(&graph), "speakers");
    assert!(!graph.has_usable("hdmi") && graph.has_usable("speakers"));
    graph.set(Meta::Default, KEY_EFFECTIVE, Some(r#"{"name":"hdmi"}"#));
    assert_eq!(hdmi_or_speakers(&graph), "speakers");
    graph.remove(2);
    assert_eq!(hdmi_or_speakers(&graph), "hdmi", "nothing else is there");
    graph.add_sink(sink(2, "speakers", 900));
    graph
        .routes_mut(50)
        .note(2, ParamType::Route, &route(3, true));
    assert_eq!(hdmi_or_speakers(&graph), "hdmi", "it is plugged in again");
}

#[test]
fn neutrafi_is_never_a_target() {
    let mut graph = graph_with(&[
        sink(1, SINK_NODE_NAME, 5000),
        sink(2, "fake-speakers", 1000),
    ]);
    graph.set(Meta::Default, KEY_EFFECTIVE, Some(r#"{"name":"neutrafi"}"#));
    assert_eq!(
        choose_target(&graph, Some(SINK_NODE_NAME.into())).as_deref(),
        Some("fake-speakers")
    );
    let only_neutrafi = graph_with(&[sink(1, SINK_NODE_NAME, 5000)]);
    assert_eq!(
        choose_target(&only_neutrafi, Some(SINK_NODE_NAME.into())),
        None
    );
}

#[test]
fn a_previous_default_that_is_gone_is_skipped() {
    let graph = graph_with(&[sink(2, "fake-headphones", 900)]);
    assert_eq!(
        choose_target(&graph, Some("unplugged".into())).as_deref(),
        Some("fake-headphones")
    );
}

#[test]
fn equal_priority_goes_to_the_lowest_registry_id() {
    let graph = graph_with(&[sink(9, "late", 500), sink(4, "early", 500)]);
    assert_eq!(choose_target(&graph, None).as_deref(), Some("early"));
}

#[test]
fn no_real_sink_means_no_target() {
    assert_eq!(choose_target(&Graph::default(), None), None);
}

#[test]
fn feedback_guard_refuses_the_neutrafi_sink_only() {
    assert!(matches!(
        check_target(SINK_NODE_NAME),
        Err(LinuxAudioError::NoOutput)
    ));
    assert!(matches!(
        check_target("neutrafi.2"),
        Err(LinuxAudioError::NoOutput)
    ));
    assert!(check_target("fake-speakers").is_ok());
}

#[test]
fn base_name_strips_only_a_numeric_suffix() {
    assert_eq!(
        base_name("alsa_output.iec958-stereo.99"),
        "alsa_output.iec958-stereo"
    );
    assert_eq!(base_name("a.1.2"), "a.1");
    assert_eq!(base_name("a"), "a");
    assert_eq!(base_name("a."), "a.");
    assert_eq!(base_name(".1"), ".1");
    assert_eq!(base_name("a.12x"), "a.12x");
    assert_eq!(base_name("a.x"), "a.x");
}

#[test]
fn sink_resolution_prefers_an_exact_match_over_a_base_match() {
    let graph = graph_with(&[
        sink(1, "fake-speakers.9", 1000),
        sink(2, "fake-speakers", 900),
    ]);
    assert_eq!(graph.sink("fake-speakers").map(|s| s.id), Some(2));
    assert_eq!(graph.sink("fake-speakers.9").map(|s| s.id), Some(1));
    assert_eq!(graph.sink("fake-speakers.8").map(|s| s.id), Some(2));
    let only_suffixed = graph_with(&[sink(3, "fake-speakers.7", 1000)]);
    assert_eq!(only_suffixed.sink("fake-speakers").map(|s| s.id), Some(3));
    assert_eq!(only_suffixed.full_name("fake-speakers"), "fake-speakers.7");
}

#[test]
fn a_suffixed_sink_target_is_stored_by_base_name() {
    let graph = graph_with(&[
        sink(1, SINK_NODE_NAME, 5000),
        sink(2, "fake-speakers.4", 1000),
    ]);
    assert_eq!(
        choose_target(&graph, None).as_deref(),
        Some("fake-speakers")
    );
    assert_eq!(
        choose_target(&graph, Some("fake-speakers.4".into())).as_deref(),
        Some("fake-speakers")
    );
    let only_neutrafi = graph_with(&[sink(1, "neutrafi.2", 5000)]);
    assert_eq!(choose_target(&only_neutrafi, None), None);
}

#[test]
fn metadata_names_compare_by_base_name() {
    let mut graph = Graph::default();
    graph.set(
        Meta::Default,
        KEY_CONFIGURED,
        Some(r#"{"name":"fake-speakers.3"}"#),
    );
    graph.set(
        Meta::Default,
        KEY_EFFECTIVE,
        Some(r#"{"name":"fake-headphones.8"}"#),
    );
    assert_eq!(graph.configured_name().as_deref(), Some("fake-speakers"));
    assert_eq!(graph.effective_name().as_deref(), Some("fake-headphones"));
    assert!(points_to_neutrafi("neutrafi.5", None));
}
