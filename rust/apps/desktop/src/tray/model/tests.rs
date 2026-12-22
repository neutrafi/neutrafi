use super::*;

fn choice(id: &str, name: &str) -> Choice {
    Choice {
        id: id.to_string(),
        name: name.to_string(),
    }
}

fn live_state() -> TrayState {
    TrayState {
        profiles: vec![choice("flat", "Flat"), choice("studio", "Studio room")],
        active_profile: Some("studio".to_string()),
        targets: Vec::new(),
        active_target: None,
        outputs: vec![
            choice("builtin", "Built-in Speakers"),
            choice("usb", "USB DAC"),
        ],
        active_output: Some("usb".to_string()),
        outputs_known: true,
        mute: Mute::Available { muted: false },
        correction_enabled: true,
        bypassed: false,
        processing: true,
        processing_supported: true,
        ab_target: None,
        volume_keys: None,
        volume_keys_blocked: false,
        clipping: false,
        stepped_aside: false,
        live: true,
        faulted: false,
        effect_message: None,
        effect_setup_output: None,
    }
}

fn find<'a>(entries: &'a [Entry], wanted: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|entry| match entry {
        Entry::Item { id, .. } | Entry::Check { id, .. } if id == wanted => Some(entry),
        Entry::Submenu { items, .. } => find(items, wanted),
        _ => None,
    })
}

fn checked(entries: &[Entry], id: &str) -> bool {
    matches!(find(entries, id), Some(Entry::Check { checked: true, .. }))
}

fn enabled(entries: &[Entry], id: &str) -> bool {
    matches!(
        find(entries, id),
        Some(Entry::Check { enabled: true, .. } | Entry::Item { enabled: true, .. })
    )
}

#[test]
fn menu_lists_profiles_and_outputs_with_the_active_ones_checked() {
    let entries = menu_entries(&live_state());
    assert!(checked(&entries, "profile:studio"));
    assert!(!checked(&entries, "profile:flat"));
    assert!(checked(&entries, "output:usb"));
    assert!(!checked(&entries, "output:builtin"));
    let labels: Vec<&str> = entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Submenu { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, ["Profile: Studio room", "Output: USB DAC"]);
}

#[test]
fn menu_lists_saved_targets_only_when_the_room_has_some() {
    let mut state = live_state();
    let has_target_menu = |entries: &[Entry]| {
        entries.iter().any(
            |entry| matches!(entry, Entry::Submenu { label, .. } if label.starts_with("Target")),
        )
    };
    assert!(!has_target_menu(&menu_entries(&state)));
    state.targets = vec![choice("0", "Movie night"), choice("1", "Late evening")];
    state.active_target = Some("1".to_string());
    let entries = menu_entries(&state);
    assert!(entries.iter().any(
        |entry| matches!(entry, Entry::Submenu { label, .. } if label == "Target: Late evening")
    ));
    assert!(checked(&entries, "target:1"));
    assert!(!checked(&entries, "target:0"));
    assert_eq!(parse_action("target:0"), Some(Action::Target("0")));
}

#[test]
fn menu_order_starts_with_open_and_ends_with_quit() {
    let entries = menu_entries(&live_state());
    assert!(matches!(&entries[0], Entry::Item { id, .. } if id == ids::OPEN));
    assert!(matches!(entries.last(), Some(Entry::Item { id, .. }) if id == ids::QUIT));
    assert!(find(&entries, ids::SETTINGS).is_some());
}

#[test]
fn toggles_mirror_state() {
    let mut state = live_state();
    let entries = menu_entries(&state);
    assert!(checked(&entries, ids::PROCESSING));
    assert!(checked(&entries, ids::CORRECTION));
    assert!(!checked(&entries, ids::BYPASS));
    assert!(enabled(&entries, ids::BYPASS));

    state.bypassed = true;
    state.processing = false;
    let entries = menu_entries(&state);
    assert!(checked(&entries, ids::BYPASS));
    assert!(!checked(&entries, ids::PROCESSING));

    // Correction off: bypass is unticked and disabled.
    state.correction_enabled = false;
    let entries = menu_entries(&state);
    assert!(!checked(&entries, ids::BYPASS));
    assert!(!enabled(&entries, ids::BYPASS));
}

#[test]
fn volume_keys_item_follows_platform_support() {
    let mut state = TrayState::default();
    assert!(!menu_entries(&state)
        .iter()
        .any(|entry| matches!(entry, Entry::Check { id, .. } if id == ids::VOLUME_KEYS)));
    state.volume_keys = Some(true);
    assert!(checked(&menu_entries(&state), ids::VOLUME_KEYS));
    assert_eq!(parse_action(ids::VOLUME_KEYS), Some(Action::VolumeKeys));
}

#[test]
fn blocked_volume_keys_offer_accessibility() {
    let mut state = TrayState {
        volume_keys: Some(true),
        ..TrayState::default()
    };
    assert!(find(&menu_entries(&state), ids::VOLUME_KEYS_ALLOW).is_none());
    state.volume_keys_blocked = true;
    assert!(find(&menu_entries(&state), ids::VOLUME_KEYS_ALLOW).is_some());
    // Switched off, there is nothing to allow.
    state.volume_keys = Some(false);
    assert!(find(&menu_entries(&state), ids::VOLUME_KEYS_ALLOW).is_none());
    assert_eq!(
        parse_action(ids::VOLUME_KEYS_ALLOW),
        Some(Action::AllowVolumeKeys)
    );
}

#[test]
fn mute_is_disabled_only_when_nothing_can_apply_it() {
    let mut state = live_state();
    state.mute = Mute::Available { muted: true };
    assert!(checked(&menu_entries(&state), ids::MUTE));
    state.mute = Mute::Unavailable;
    let entries = menu_entries(&state);
    assert!(!checked(&entries, ids::MUTE));
    assert!(!enabled(&entries, ids::MUTE));
}

#[test]
fn disabled_items_say_why_in_their_label() {
    fn label_of<'a>(entries: &'a [Entry], id: &str) -> &'a str {
        match find(entries, id) {
            Some(Entry::Check { label, .. } | Entry::Item { label, .. }) => label,
            _ => panic!("no item {id}"),
        }
    }
    let mut state = live_state();
    state.profiles.clear();
    state.mute = Mute::Unavailable;
    state.processing_supported = false;
    state.correction_enabled = false;
    let entries = menu_entries(&state);
    assert!(entries.iter().any(|entry| matches!(
        entry,
        Entry::Submenu { label, enabled: false, .. } if label == "Profile — none saved"
    )));
    assert_eq!(
        label_of(&entries, ids::MUTE),
        "Mute — not supported by this output"
    );
    assert_eq!(
        label_of(&entries, ids::PROCESSING),
        "Processing — not supported here"
    );
    assert_eq!(
        label_of(&entries, ids::BYPASS),
        "Bypass (latched) — turn Correction on"
    );
    state.outputs.clear();
    assert_eq!(
        label_of(&menu_entries(&state), ids::MUTE),
        "Mute — no output"
    );
    // Enabled items keep their plain names.
    let mut live_keys = live_state();
    live_keys.volume_keys = Some(true);
    let live = menu_entries(&live_keys);
    assert_eq!(label_of(&live, ids::BYPASS), "Bypass (latched)");
    assert_eq!(label_of(&live, ids::VOLUME_KEYS), "Volume keys");
}

#[test]
fn processing_is_disabled_where_it_is_not_supported() {
    let mut state = live_state();
    state.processing_supported = false;
    state.processing = false;
    assert!(!enabled(&menu_entries(&state), ids::PROCESSING));
}

#[test]
fn ab_item_appears_only_with_a_pair() {
    let mut state = live_state();
    assert!(find(&menu_entries(&state), ids::AB).is_none());
    state.ab_target = Some("Headphones".to_string());
    let entries = menu_entries(&state);
    assert!(matches!(
        find(&entries, ids::AB),
        Some(Entry::Item { label, .. }) if label == "A/B: switch to Headphones"
    ));
}

#[test]
fn status_follows_priority_and_maps_to_four_glyphs() {
    let mut state = live_state();
    assert_eq!(state.status(), Status::Live);
    assert_eq!(state.status().glyph(), Glyph::Live);

    state.bypassed = true;
    assert_eq!(state.status(), Status::Bypassed);
    assert_eq!(state.status().glyph(), Glyph::Bypass);

    // Clip outranks bypass and Correction off: the output clips either way.
    state.clipping = true;
    assert_eq!(state.status(), Status::Clip);
    state.correction_enabled = false;
    assert_eq!(state.status(), Status::Clip);
    assert_eq!(state.status().glyph(), Glyph::Clip);

    state.clipping = false;
    assert_eq!(state.status(), Status::CorrectionOff);
    assert_eq!(state.status().glyph(), Glyph::Off);

    // Not running outranks a stale clip latch.
    state.correction_enabled = true;
    state.clipping = true;
    state.processing = false;
    assert_eq!(state.status(), Status::NotRunning);
    assert_eq!(state.status().glyph(), Glyph::Off);

    // A missing output outranks everything, as the old attention dot did.
    state.processing = true;
    state.active_output = Some("gone".to_string());
    assert!(state.output_missing());
    assert_eq!(state.status(), Status::OutputMissing);
    assert_eq!(state.status().glyph(), Glyph::Off);
    assert!(menu_entries(&state)
        .iter()
        .any(|entry| matches!(entry, Entry::Submenu { label, .. } if label == "Output: missing")));
}

#[test]
fn platforms_without_live_processing_do_not_claim_live() {
    // Unknown device list (Windows) and no live tap.
    let mut state = TrayState {
        processing_supported: false,
        outputs_known: false,
        correction_enabled: true,
        ..TrayState::default()
    };
    assert_eq!(state.status(), Status::NotRunning);
    assert_eq!(state.status().glyph(), Glyph::Off);
    state.correction_enabled = false;
    assert_eq!(state.status().glyph(), Glyph::Off);
    state.correction_enabled = true;
    state.processing = true;
    state.live = true;
    state.bypassed = true;
    assert_eq!(state.status().glyph(), Glyph::Bypass);
}

#[test]
fn a_fault_says_stopped_and_a_missing_effect_offers_setup() {
    let mut state = live_state();
    state.faulted = true;
    assert_eq!(state.status(), Status::Stopped);
    assert_eq!(state.status().glyph(), Glyph::Off);
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Stopped");

    let mut state = live_state();
    state.live = false;
    assert_eq!(state.status(), Status::NotRunning);
    state.effect_message = Some("Correction is not set up on Speakers.".to_string());
    state.effect_setup_output = Some(choice("out", "Speakers"));
    let entries = menu_entries(&state);
    assert!(entries
        .iter()
        .any(|entry| matches!(entry, Entry::Item { id, label, enabled } if id == ids::EFFECT_STATUS && label == "Correction is not set up on Speakers." && !enabled)));
    assert!(matches!(
        find(&entries, ids::EFFECT_SETUP),
        Some(Entry::Item { label, enabled: true, .. }) if label == "Set up"
    ));
    assert_eq!(parse_action(ids::EFFECT_SETUP), Some(Action::SetUp));
    assert_eq!(state.tooltip(), "Correction is not set up on Speakers.");

    // Audio enhancements that are off: nothing to set up, the Sound settings help.
    state.effect_message = Some("Audio enhancements are off for Speakers.".to_string());
    state.effect_setup_output = None;
    let entries = menu_entries(&state);
    assert!(find(&entries, ids::EFFECT_SETUP).is_none());
    assert!(matches!(
        find(&entries, ids::SOUND_SETTINGS),
        Some(Entry::Item { label, enabled: true, .. }) if label == "Open Sound settings"
    ));
    assert_eq!(
        parse_action(ids::SOUND_SETTINGS),
        Some(Action::SoundSettings)
    );
    assert_eq!(state.tooltip(), "Audio enhancements are off for Speakers.");
}

#[test]
fn tooltip_names_profile_and_status() {
    let mut state = live_state();
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Live");
    state.bypassed = true;
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Bypassed");
    state.clipping = true;
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Clipping");
    state.clipping = false;
    state.correction_enabled = false;
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Correction off");
    state.stepped_aside = true;
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Direct to device");
    state.correction_enabled = true;
    state.processing = false;
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Not running");
    state.active_output = None;
    assert_eq!(state.tooltip(), "Neutrafi · Studio room · Output missing");

    let other = TrayState {
        correction_enabled: true,
        ..TrayState::default()
    };
    assert_eq!(other.tooltip(), "Neutrafi · Not running");
}

#[test]
fn action_ids_round_trip() {
    assert_eq!(parse_action("profile:a:b"), Some(Action::Profile("a:b")));
    assert_eq!(
        parse_action("output:BuiltIn"),
        Some(Action::Output("BuiltIn"))
    );
    assert_eq!(parse_action(ids::QUIT), Some(Action::Quit));
    assert_eq!(parse_action(ids::AB), Some(Action::SwitchAb));
    assert_eq!(parse_action("nope"), None);
}
