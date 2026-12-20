//! The Neutrafi-owned file: exact text for both WirePlumber layouts, merge and
//! remove by node, and refusal of a file that was edited by hand.

use super::super::format_config::{parse, render, update, valid_node, Layout, Rule};

fn rule(node: &str, rate: Option<u32>, format: Option<&str>, period: Option<u32>) -> Rule {
    Rule {
        node: node.to_string(),
        rate,
        format: format.map(str::to_string),
        period,
        offered_rates: None,
        offered_formats: None,
    }
}

const NODE: &str = "alsa_output.pci-0000_00_1f.3.iec958-stereo";
/// The conf regex for `NODE`: SPA-JSON text, so each regex `\` is written `\\`.
const PATTERN: &str = r"~^alsa_output\\.pci-0000_00_1f\\.3\\.iec958-stereo(\\.[0-9]+)?$";
const OTHER: &str = "alsa_output.usb-Example_DAC.analog-stereo";

#[test]
fn conf_text_for_a_full_rule_is_exact() {
    let text = render(
        Layout::Conf05,
        &[rule(NODE, Some(96_000), Some("S24_32LE"), Some(1024))],
    );
    let expected = format!(
        "# Written by Neutrafi. Delete this file and restart WirePlumber to undo.\n\
         monitor.alsa.rules = [\n\
         # neutrafi-rule {{\"node\":\"{NODE}\",\"rate\":96000,\"format\":\"S24_32LE\",\"period\":1024}}\n\
         \x20 {{\n\
         \x20   matches = [\n\
         \x20     {{ node.name = \"{PATTERN}\" }}\n\
         \x20   ]\n\
         \x20   actions = {{\n\
         \x20     update-props = {{\n\
         \x20       audio.rate = 96000\n\
         \x20       audio.format = \"S24_32LE\"\n\
         \x20       api.alsa.period-size = 1024\n\
         \x20     }}\n\
         \x20   }}\n\
         \x20 }}\n\
         ]\n"
    );
    assert_eq!(text, expected);
}

#[test]
fn conf_text_sets_only_the_values_that_are_set() {
    let text = render(Layout::Conf05, &[rule(NODE, None, Some("S16LE"), None)]);
    assert!(text.contains("audio.format = \"S16LE\""));
    assert!(!text.contains("audio.rate"));
    assert!(!text.contains("api.alsa.period-size"));
}

#[test]
fn conf_text_for_a_packed_24_bit_sink_names_s24le() {
    let text = render(Layout::Conf05, &[rule(NODE, None, Some("S24LE"), None)]);
    assert!(text.contains("audio.format = \"S24LE\""), "{text}");
}

#[test]
fn lua_text_for_wireplumber_04_is_exact() {
    let text = render(
        Layout::Lua04,
        &[rule(NODE, Some(48_000), Some("S24LE"), Some(512))],
    );
    let expected = format!(
        "-- Written by Neutrafi. Delete this file and restart WirePlumber to undo.\n\
         -- neutrafi-rule {{\"node\":\"{NODE}\",\"rate\":48000,\"format\":\"S24LE\",\"period\":512}}\n\
         table.insert(alsa_monitor.rules, {{\n\
         \x20 matches = {{\n\
         \x20   {{ {{ \"node.name\", \"equals\", \"{NODE}\" }} }},\n\
         \x20   {{ {{ \"node.name\", \"matches\", \"{NODE}.*\" }} }},\n\
         \x20 }},\n\
         \x20 apply_properties = {{\n\
         \x20   [\"audio.rate\"] = 48000,\n\
         \x20   [\"audio.format\"] = \"S24LE\",\n\
         \x20   [\"api.alsa.period-size\"] = 512,\n\
         \x20 }},\n\
         }})\n"
    );
    assert_eq!(text, expected);
}

#[test]
fn lua_text_for_a_container_24_bit_sink_names_s24_32le() {
    let text = render(Layout::Lua04, &[rule(NODE, None, Some("S24_32LE"), None)]);
    assert!(
        text.contains("[\"audio.format\"] = \"S24_32LE\","),
        "{text}"
    );
}

#[test]
fn both_layouts_keep_every_rule_in_order() {
    let rules = [
        rule(NODE, Some(96_000), None, None),
        rule(OTHER, None, Some("S32LE"), None),
    ];
    for layout in [Layout::Conf05, Layout::Lua04] {
        let text = render(layout, &rules);
        assert_eq!(parse(layout, &text).unwrap(), rules, "{layout:?}");
    }
}

#[test]
fn no_rules_means_no_text() {
    assert_eq!(render(Layout::Conf05, &[]), "");
    assert_eq!(parse(Layout::Lua04, "").unwrap(), Vec::<Rule>::new());
}

#[test]
fn update_creates_a_rule_and_keeps_other_devices() {
    let rules = vec![rule(OTHER, Some(44_100), None, None)];
    let rules = update(rules, NODE, |rule| rule.format = Some("S24_32LE".into())).unwrap();
    assert_eq!(
        rules,
        [
            rule(OTHER, Some(44_100), None, None),
            rule(NODE, None, Some("S24_32LE"), None),
        ]
    );
}

#[test]
fn update_changes_one_value_and_leaves_its_position() {
    let rules = vec![
        rule(OTHER, Some(44_100), None, None),
        rule(NODE, Some(48_000), Some("S16LE"), None),
    ];
    let rules = update(rules, NODE, |rule| rule.rate = Some(96_000)).unwrap();
    assert_eq!(rules[1], rule(NODE, Some(96_000), Some("S16LE"), None));
    assert_eq!(rules[0].node, OTHER);
}

#[test]
fn default_removes_the_rule_once_no_value_is_left() {
    let rules = vec![
        rule(NODE, None, Some("S24LE"), None),
        rule(OTHER, Some(96_000), None, None),
    ];
    let rules = update(rules, NODE, |rule| rule.format = None).unwrap();
    assert_eq!(rules, [rule(OTHER, Some(96_000), None, None)]);
}

#[test]
fn default_on_an_output_without_a_rule_changes_nothing() {
    let rules = vec![rule(OTHER, Some(96_000), None, None)];
    let kept = update(rules.clone(), NODE, |rule| rule.rate = None).unwrap();
    assert_eq!(kept, rules);
}

#[test]
fn a_device_name_that_is_not_plain_is_refused() {
    assert!(valid_node(NODE));
    assert!(!valid_node(""));
    assert!(!valid_node("bad\"name"));
    assert!(!valid_node("name with space"));
    assert!(update(Vec::new(), "x\"}", |_| {}).is_err());
}

#[test]
fn a_file_edited_by_hand_is_refused() {
    let text = format!(
        "{}\nmonitor.alsa.rules = []\n",
        render(Layout::Conf05, &[rule(NODE, Some(96_000), None, None)])
    );
    let error = parse(Layout::Conf05, &text).unwrap_err();
    assert!(error.contains("edited by hand"), "{error}");
}

#[test]
fn a_marker_that_is_not_a_rule_is_refused() {
    let text = "# neutrafi-rule {not json}\n";
    let error = parse(Layout::Conf05, text).unwrap_err();
    assert!(error.contains("not one Neutrafi wrote"), "{error}");
}

#[test]
fn a_file_for_the_other_layout_is_refused() {
    let text = render(Layout::Lua04, &[rule(NODE, Some(96_000), None, None)]);
    assert!(parse(Layout::Conf05, &text).is_err());
}

#[test]
fn a_rule_naming_a_format_neutrafi_does_not_write_is_refused() {
    let text = render(Layout::Conf05, &[rule(NODE, None, Some("S24_32LE"), None)])
        .replace("S24_32LE", "F32LE");
    let error = parse(Layout::Conf05, &text).unwrap_err();
    assert!(error.contains("does not write"), "{error}");
}
