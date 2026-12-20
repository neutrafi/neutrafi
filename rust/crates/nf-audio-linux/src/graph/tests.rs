use super::*;

fn sink(id: u32, name: &str, priority: i32) -> SinkEntry {
    SinkEntry {
        id,
        name: name.to_owned(),
        description: format!("{name} description"),
        priority,
        rate: None,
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
    assert_eq!(graph.remove(7).map(|s| s.name), Some("a".to_owned()));
    assert_eq!(graph.remove(7), None);
    assert!(graph.sink("a").is_none());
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
    assert!(check_target("fake-speakers").is_ok());
}
