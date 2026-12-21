//! Neutrafi's own PipeWire nodes while the Linux engine runs: its sink is never
//! a device, its output stream is never an app, and the default output names
//! the device the output stream plays to. Fixtures trimmed from `pactl -f json`.

use super::model::{
    live_output_uid, parse_sink_inputs, parse_sinks, resolve_default_output, without_neutrafi,
    SinkInput,
};

/// The real output (`.99` is WirePlumber's duplicate suffix) and Neutrafi's sink.
const SINKS: &str = r#"[
  {"index": 16256, "name": "alsa_output.pci-0000_00_1f.3.iec958-stereo.99",
   "description": "Built-in Audio Digital Stereo (IEC958)",
   "sample_specification": "s32le 2ch 96000Hz", "channel_map": "front-left,front-right",
   "mute": false, "volume": {"front-left": {"value": 26214}, "front-right": {"value": 26214}},
   "flags": ["HARDWARE", "HW_VOLUME_CTRL"], "properties": {"device.bus": "pci"}},
  {"index": 16300, "name": "neutrafi", "description": "Neutrafi",
   "sample_specification": "float32le 2ch 48000Hz", "channel_map": "front-left,front-right",
   "mute": false, "volume": {"front-left": {"value": 65536}, "front-right": {"value": 65536}},
   "flags": ["DECIBEL_VOLUME"], "properties": {"node.name": "neutrafi"}}
]"#;

/// The engine's output stream (`neutrafi-output`) plays to the real output; a
/// music player plays into Neutrafi; a game plays straight to the device.
const SINK_INPUTS: &str = r#"[
  {"index": 201, "sink": 16256, "corked": false, "mute": false,
   "channel_map": "front-left,front-right",
   "volume": {"front-left": {"value": 65536}, "front-right": {"value": 65536}},
   "properties": {"node.name": "neutrafi-output", "application.name": "Neutrafi output",
                  "application.process.id": "4242"}},
  {"index": 202, "sink": 16300, "corked": false, "mute": false,
   "channel_map": "front-left,front-right",
   "volume": {"front-left": {"value": 65536}, "front-right": {"value": 65536}},
   "properties": {"application.name": "Music", "application.process.binary": "music",
                  "application.process.id": "777", "node.name": "Music"}},
  {"index": 203, "sink": 16256, "corked": false, "mute": false,
   "channel_map": "front-left,front-right",
   "volume": {"front-left": {"value": 65536}, "front-right": {"value": 65536}},
   "properties": {"application.name": "Game", "application.process.binary": "game",
                  "application.process.id": "888"}}
]"#;

#[test]
fn neutrafi_sink_is_never_listed_as_an_output() {
    let sinks = without_neutrafi(parse_sinks(SINKS).expect("fixture parses"));
    let names: Vec<&str> = sinks.iter().map(|sink| sink.name.as_str()).collect();
    assert_eq!(names, ["alsa_output.pci-0000_00_1f.3.iec958-stereo.99"]);
}

#[test]
fn a_suffixed_neutrafi_sink_name_is_filtered_too() {
    let json = SINKS.replace("\"neutrafi\"", "\"neutrafi.3\"");
    let sinks = without_neutrafi(parse_sinks(&json).expect("fixture parses"));
    assert_eq!(sinks.len(), 1);
}

#[test]
fn engine_output_stream_is_not_an_app_but_the_others_are() {
    let inputs = parse_sink_inputs(SINK_INPUTS).expect("fixture parses");
    let apps: Vec<String> = inputs
        .into_iter()
        .filter_map(SinkInput::into_process)
        .map(|process| process.bundle_id)
        .collect();
    assert_eq!(apps, ["music", "game"]);
}

#[test]
fn default_output_is_the_device_the_output_stream_plays_to() {
    let sinks = without_neutrafi(parse_sinks(SINKS).expect("fixture parses"));
    let inputs = parse_sink_inputs(SINK_INPUTS).expect("fixture parses");
    // Index 16256 is the device; its `.99` suffix is not part of the uid.
    assert_eq!(
        live_output_uid(&sinks, &inputs).as_deref(),
        Some("alsa_output.pci-0000_00_1f.3.iec958-stereo")
    );
}

#[test]
fn no_output_stream_means_no_default_output_yet() {
    let sinks = without_neutrafi(parse_sinks(SINKS).expect("fixture parses"));
    let only_apps = parse_sink_inputs(SINK_INPUTS).expect("fixture parses");
    let apps: Vec<SinkInput> = only_apps
        .into_iter()
        .filter(|input| !input.is_engine_output())
        .collect();
    assert_eq!(live_output_uid(&sinks, &apps), None);
}

/// The engine's output stream is still connecting or relinking: no `sink`
/// index yet, but `target.object` names the device it is moving to.
const UNLINKED_OUTPUT: &str = r#"[
  {"index": 201, "corked": false, "mute": false,
   "channel_map": "front-left,front-right",
   "volume": {"front-left": {"value": 65536}, "front-right": {"value": 65536}},
   "properties": {"node.name": "neutrafi-output", "application.name": "Neutrafi output",
                  "application.process.id": "4242",
                  "target.object": "alsa_output.pci-0000_00_1f.3.iec958-stereo"}}
]"#;

#[test]
fn unlinked_output_stream_still_names_its_target_device() {
    let sinks = without_neutrafi(parse_sinks(SINKS).expect("fixture parses"));
    let inputs = parse_sink_inputs(UNLINKED_OUTPUT).expect("fixture parses");
    assert_eq!(
        live_output_uid(&sinks, &inputs).as_deref(),
        Some("alsa_output.pci-0000_00_1f.3.iec958-stereo")
    );
    assert_eq!(
        resolve_default_output("neutrafi", &sinks, &inputs, None).as_deref(),
        Some("alsa_output.pci-0000_00_1f.3.iec958-stereo")
    );
}

#[test]
fn neutrafi_default_falls_back_to_the_last_known_device_while_it_exists() {
    let sinks = without_neutrafi(parse_sinks(SINKS).expect("fixture parses"));
    let base = "alsa_output.pci-0000_00_1f.3.iec958-stereo";
    assert_eq!(
        resolve_default_output("neutrafi", &sinks, &[], Some(base)).as_deref(),
        Some(base)
    );
    assert_eq!(
        resolve_default_output("neutrafi", &sinks, &[], Some("alsa_output.gone")),
        None,
        "a disconnected last device is not reported"
    );
}

#[test]
fn a_neutrafi_default_without_any_known_device_has_no_output_yet() {
    let sinks = without_neutrafi(parse_sinks(SINKS).expect("fixture parses"));
    assert_eq!(resolve_default_output("neutrafi", &sinks, &[], None), None);
}

#[test]
fn a_real_default_sink_is_reported_by_its_base_name() {
    let sinks = parse_sinks(SINKS).expect("fixture parses");
    assert_eq!(
        resolve_default_output(
            "alsa_output.pci-0000_00_1f.3.iec958-stereo.99\n",
            &sinks,
            &[],
            Some("alsa_output.usb-other")
        )
        .as_deref(),
        Some("alsa_output.pci-0000_00_1f.3.iec958-stereo")
    );
}

#[test]
fn a_target_object_of_minus_one_or_neutrafi_is_not_a_device() {
    let sinks = without_neutrafi(parse_sinks(SINKS).expect("fixture parses"));
    for target in ["-1", "neutrafi", ""] {
        let json = UNLINKED_OUTPUT.replace("alsa_output.pci-0000_00_1f.3.iec958-stereo", target);
        let inputs = parse_sink_inputs(&json).expect("fixture parses");
        assert_eq!(live_output_uid(&sinks, &inputs), None, "{target:?}");
    }
}
