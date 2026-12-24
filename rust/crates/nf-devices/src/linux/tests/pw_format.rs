//! `pw-dump` parsing. The ALSA sink and the source come from a real capture on
//! a development PC, trimmed to the fields read here. The Bluetooth sink is a
//! copy of that sink with the bus changed: this PC has no Bluetooth sink, so
//! its entry is synthetic.

use super::super::format_write::{output_format, rate_reason};
use super::super::pw_format::{bits_of, parse_sinks, SinkFormat};

const DUMP: &str = include_str!("pw_dump_sinks.json");
// The fixture names carry WirePlumber's `.99` and `.1` suffixes; the keys do not.
const ALSA: &str = "alsa_output.pci-0000_00_1f.3.iec958-stereo";
const BLUETOOTH: &str = "bluez_output.00_00_00_00_00_00";

#[test]
fn a_duplicate_suffix_is_only_dropped_after_a_number() {
    use super::super::pw_format::base_name;
    assert_eq!(
        base_name("alsa_output.x.iec958-stereo.99"),
        "alsa_output.x.iec958-stereo"
    );
    assert_eq!(
        base_name("alsa_output.x.iec958-stereo"),
        "alsa_output.x.iec958-stereo"
    );
    assert_eq!(
        base_name("alsa_output.x.hdmi-stereo-extra1"),
        "alsa_output.x.hdmi-stereo-extra1"
    );
    assert_eq!(
        base_name("alsa_output.x.pro-output-0"),
        "alsa_output.x.pro-output-0"
    );
    assert_eq!(base_name(".5"), ".5");
}

fn sinks() -> std::collections::BTreeMap<String, SinkFormat> {
    parse_sinks(DUMP).expect("fixture parses")
}

#[test]
fn only_audio_sinks_are_listed() {
    let names: Vec<String> = sinks().into_keys().collect();
    assert_eq!(names, [ALSA.to_string(), BLUETOOTH.to_string()]);
}

#[test]
fn a_suspended_alsa_sink_has_no_running_format_but_still_offers_one() {
    // The capture was taken with the sink suspended: `Format` is empty, and the
    // channels come from `EnumFormat` instead.
    let sink = &sinks()[ALSA];
    assert!(sink.alsa);
    assert_eq!(sink.channels, Some(2));
    assert_eq!(sink.rate, None);
    assert_eq!(sink.bit_depth, None);
}

#[test]
fn a_running_sink_reports_its_current_format() {
    let json = r#"[{"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"x","factory.name":"api.alsa.pcm.sink"},"params":{"Format":[{"mediaType":"audio","mediaSubtype":"raw","format":"S24LE","rate":96000,"channels":2}]}}}]"#;
    let sink = &parse_sinks(json).unwrap()["x"];
    assert!(sink.alsa);
    assert_eq!(sink.rate, Some(96_000.0));
    assert_eq!(sink.bit_depth, Some(24));
    assert_eq!(sink.channels, Some(2));
}

#[test]
fn alsa_sink_reports_the_period_it_asked_for_only_when_set() {
    // The captured node has `api.alsa.period-size` 0: PipeWire's default.
    assert_eq!(sinks()[ALSA].period_frames, None);
}

#[test]
fn alsa_sink_offers_the_standard_rates_inside_its_range() {
    // The capture reports a 32 kHz to 192 kHz range with 96 kHz as default.
    assert_eq!(
        sinks()[ALSA].rates,
        [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0]
    );
}

#[test]
fn alsa_sink_offers_its_bit_depths_from_every_raw_choice() {
    // `S32LE` default, `S32LE` and `S16LE` alternatives; the IEC958 entry is skipped.
    assert_eq!(sinks()[ALSA].bit_depths, [16, 32]);
}

#[test]
fn a_sink_without_alsa_reports_what_it_can_and_is_not_alsa() {
    let sink = &sinks()[BLUETOOTH];
    assert!(!sink.alsa);
    assert_eq!(sink.rate, Some(48_000.0));
    assert_eq!(sink.bit_depth, Some(16));
    assert_eq!(sink.rates, [48_000.0]);
}

#[test]
fn an_output_that_shares_its_device_says_so() {
    // Captured from a USB interface that PipeWire divides into two outputs.
    let json = r#"[{"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"alsa_output.usb-Audient_Audient_iD14-00.HiFi__Line__sink","device.api":"alsa","api.alsa.path":"hw:iD14,0","api.alsa.split.name":"alsa_output.hw_iD14_0"},"params":{}}}]"#;
    let sinks = parse_sinks(json).unwrap();
    let sink = &sinks["alsa_output.usb-Audient_Audient_iD14-00.HiFi__Line__sink"];
    let reason = "This output shares its device with others, so Neutrafi cannot change its format.";
    assert_eq!(rate_reason(Some(sink)).as_deref(), Some(reason));
    let format = output_format(sink, 2);
    assert_eq!(format.read_only_reason.as_deref(), Some(reason));
    assert!(!format.buffer_writable && !format.bit_depth_writable);
}

#[test]
fn a_period_size_above_zero_is_read() {
    let json = r#"[{"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"x","factory.name":"api.alsa.pcm.sink"},"params":{"Props":[{"params":["api.alsa.period-size",512,"audio.rate",96000]}]}}}]"#;
    assert_eq!(parse_sinks(json).unwrap()["x"].period_frames, Some(512));
}

#[test]
fn discrete_rate_choices_are_read_as_listed() {
    let json = r#"[{"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"x"},"params":{"EnumFormat":[{"mediaSubtype":"raw","format":"S24LE","rate":{"default":44100,"alt1":96000}}]}}}]"#;
    let sink = &parse_sinks(json).unwrap()["x"];
    assert_eq!(sink.rates, [44_100.0, 96_000.0]);
    assert_eq!(sink.bit_depths, [24]);
}

#[test]
fn sample_formats_map_to_bit_depths() {
    assert_eq!(bits_of("S16LE"), Some(16));
    assert_eq!(bits_of("S16BE"), Some(16));
    assert_eq!(bits_of("S24LE"), Some(24));
    assert_eq!(bits_of("S24_32LE"), Some(24));
    assert_eq!(bits_of("S32LE"), Some(32));
    assert_eq!(bits_of("U8"), Some(8));
    assert_eq!(bits_of("F32LE"), None);
}

#[test]
fn a_dump_that_is_not_a_list_is_an_error() {
    assert!(parse_sinks("{}").is_err());
    assert!(parse_sinks("not json").is_err());
}

#[test]
fn only_the_writable_format_names_are_kept() {
    let sink = &sinks()[ALSA];
    assert_eq!(sink.formats, ["S16LE", "S32LE"]);
}

#[test]
fn a_24_bit_depth_takes_the_container_name_when_offered() {
    use super::super::pw_format::format_for_bits;
    let both = ["S24LE".to_string(), "S24_32LE".to_string()];
    assert_eq!(format_for_bits(&both, 24), Some("S24_32LE"));
    let packed = ["S24LE".to_string()];
    assert_eq!(format_for_bits(&packed, 24), Some("S24LE"));
    let thirty_two = ["S32LE".to_string()];
    assert_eq!(format_for_bits(&thirty_two, 24), None);
    assert_eq!(format_for_bits(&thirty_two, 8), None);
}
