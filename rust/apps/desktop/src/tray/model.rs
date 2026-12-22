//! The tray menu as plain data.
//!
//! `TrayState` is a snapshot of what the menu shows; `menu_entries` turns it
//! into a tree of entries. Both are pure so tests cover the menu without a
//! running app, and the tray only rebuilds the native menu when the snapshot
//! changes.

use crate::correction_commands::SWITCH_NAME;

/// Menu item ids. Profile, saved target and output items carry their id after
/// the prefix.
pub mod ids {
    pub const OPEN: &str = "open";
    pub const MUTE: &str = "mute";
    pub const CORRECTION: &str = "correction";
    pub const PROCESSING: &str = "processing";
    pub const BYPASS: &str = "bypass";
    pub const AB: &str = "ab";
    pub const SETTINGS: &str = "settings";
    pub const QUIT: &str = "quit";
    pub const VOLUME_KEYS: &str = "volume_keys";
    pub const VOLUME_KEYS_ALLOW: &str = "volume_keys_allow";
    pub const PROFILE_PREFIX: &str = "profile:";
    pub const TARGET_PREFIX: &str = "target:";
    pub const OUTPUT_PREFIX: &str = "output:";
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub name: String,
}

/// Mute state of the active output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mute {
    /// Nothing can apply a mute (no output, or one without a mute while
    /// Neutrafi is not processing); the item stays visible but disabled
    /// (HOM-09).
    #[default]
    Unavailable,
    /// Hardware mute when the output has one, else Neutrafi's software mute.
    Available { muted: bool },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayState {
    pub profiles: Vec<Choice>,
    pub active_profile: Option<String>,
    /// Saved targets of the active room profile; the id is the list position.
    pub targets: Vec<Choice>,
    /// The saved target the room correction is designed toward, if any.
    pub active_target: Option<String>,
    pub outputs: Vec<Choice>,
    pub active_output: Option<String>,
    /// False when the output list could not be read (unsupported platform or
    /// a backend error). A missing output is only reported when it was read.
    pub outputs_known: bool,
    pub mute: Mute,
    pub correction_enabled: bool,
    pub bypassed: bool,
    /// The live system-audio tap runs.
    pub processing: bool,
    /// Live processing exists on this platform (macOS and Linux).
    pub processing_supported: bool,
    /// Name of the route the A/B switch would move to, when a pair is set.
    pub ab_target: Option<String>,
    /// Whether the volume keys go through Neutrafi; `None` where key capture
    /// is unsupported (Linux).
    pub volume_keys: Option<bool>,
    /// The volume keys are on but macOS Accessibility access is missing, so
    /// they do nothing until it is granted.
    pub volume_keys_blocked: bool,
    /// The output clipped within the last couple of seconds.
    pub clipping: bool,
    /// Correction is off and Neutrafi is out of the audio path (macOS).
    pub stepped_aside: bool,
}

/// Tray status, most urgent first (see [`TrayState::status`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    OutputMissing,
    NotRunning,
    Clip,
    CorrectionOff,
    Bypassed,
    Live,
}

/// The four menu-bar glyph states of design 28 (drawStatusCard).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    /// Green dot.
    Live,
    /// Amber dot.
    Bypass,
    /// Dimmed glyph, no dot.
    Off,
    /// Red dot.
    Clip,
}

impl Status {
    /// Nothing audible from Neutrafi (no output, processing or Correction off)
    /// dims the glyph; the old "output missing" dot maps here too.
    pub fn glyph(self) -> Glyph {
        match self {
            Status::OutputMissing | Status::NotRunning | Status::CorrectionOff => Glyph::Off,
            Status::Clip => Glyph::Clip,
            Status::Bypassed => Glyph::Bypass,
            Status::Live => Glyph::Live,
        }
    }
}

impl TrayState {
    /// Known output list without a connected active output.
    pub fn output_missing(&self) -> bool {
        self.outputs_known
            && !self
                .active_output
                .as_ref()
                .is_some_and(|active| self.outputs.iter().any(|output| &output.id == active))
    }

    /// What the tray reports, in priority order: nothing reaches an output,
    /// then Correction switched on without the live path running, then
    /// clipping (it can happen with Correction on, off or bypassed), then
    /// Correction off, bypass and live.
    pub fn status(&self) -> Status {
        if self.output_missing() {
            Status::OutputMissing
        } else if self.correction_enabled && !self.processing {
            Status::NotRunning
        } else if self.clipping {
            Status::Clip
        } else if !self.correction_enabled {
            Status::CorrectionOff
        } else if self.bypassed {
            Status::Bypassed
        } else {
            Status::Live
        }
    }

    /// Tooltip line, e.g. "Neutrafi · Studio room · Live".
    pub fn tooltip(&self) -> String {
        let off = format!("{SWITCH_NAME} off");
        let mut parts = vec!["Neutrafi"];
        if let Some(profile) = self.active_name(&self.profiles, &self.active_profile) {
            parts.push(profile);
        }
        parts.push(match self.status() {
            Status::OutputMissing => "Output missing",
            Status::NotRunning => "Not running",
            Status::Clip => "Clipping",
            Status::CorrectionOff if self.stepped_aside => "Direct to device",
            Status::CorrectionOff => &off,
            Status::Bypassed => "Bypassed",
            Status::Live => "Live",
        });
        parts.join(" · ")
    }

    fn active_name<'a>(&self, list: &'a [Choice], active: &Option<String>) -> Option<&'a str> {
        let active = active.as_deref()?;
        list.iter()
            .find(|choice| choice.id == active)
            .map(|choice| choice.name.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Item {
        id: String,
        label: String,
        enabled: bool,
    },
    Check {
        id: String,
        label: String,
        checked: bool,
        enabled: bool,
    },
    Submenu {
        label: String,
        enabled: bool,
        items: Vec<Entry>,
    },
    Separator,
}

fn item(id: &str, label: &str, enabled: bool) -> Entry {
    Entry::Item {
        id: id.to_string(),
        label: label.to_string(),
        enabled,
    }
}

fn check(id: &str, label: &str, checked: bool, enabled: bool) -> Entry {
    Entry::Check {
        id: id.to_string(),
        label: label.to_string(),
        checked,
        enabled,
    }
}

fn choices(prefix: &str, list: &[Choice], active: &Option<String>) -> Vec<Entry> {
    list.iter()
        .map(|choice| {
            check(
                &format!("{prefix}{}", choice.id),
                &choice.name,
                active.as_deref() == Some(choice.id.as_str()),
                true,
            )
        })
        .collect()
}

/// The native tray menu (interface spec §0.4 and S-HOME-LIN-MENU).
pub fn menu_entries(state: &TrayState) -> Vec<Entry> {
    let mut entries = vec![item(ids::OPEN, "Open Neutrafi", true), Entry::Separator];

    // A disabled item says why in its label, since the menu gives no other hint.
    let profile_label = match state.active_name(&state.profiles, &state.active_profile) {
        Some(name) => format!("Profile: {name}"),
        None if state.profiles.is_empty() => "Profile — none saved".to_string(),
        None => "Profile".to_string(),
    };
    entries.push(Entry::Submenu {
        label: profile_label,
        enabled: !state.profiles.is_empty(),
        items: choices(ids::PROFILE_PREFIX, &state.profiles, &state.active_profile),
    });

    // Only a room profile with saved targets has something to switch to.
    if !state.targets.is_empty() {
        let target_label = match state.active_name(&state.targets, &state.active_target) {
            Some(name) => format!("Target: {name}"),
            None => "Target".to_string(),
        };
        entries.push(Entry::Submenu {
            label: target_label,
            enabled: true,
            items: choices(ids::TARGET_PREFIX, &state.targets, &state.active_target),
        });
    }

    let output_label = if state.output_missing() {
        "Output: missing".to_string()
    } else if state.outputs.is_empty() {
        "Output — none connected".to_string()
    } else {
        match state.active_name(&state.outputs, &state.active_output) {
            Some(name) => format!("Output: {name}"),
            None => "Output".to_string(),
        }
    };
    entries.push(Entry::Submenu {
        label: output_label,
        enabled: !state.outputs.is_empty(),
        items: choices(ids::OUTPUT_PREFIX, &state.outputs, &state.active_output),
    });

    let (muted, mute_enabled) = match state.mute {
        Mute::Available { muted } => (muted, true),
        Mute::Unavailable => (false, false),
    };
    let mute_label = if mute_enabled {
        "Mute"
    } else if state.outputs.is_empty() || state.output_missing() {
        "Mute — no output"
    } else {
        "Mute — not supported by this output"
    };
    entries.push(check(ids::MUTE, mute_label, muted, mute_enabled));
    entries.push(Entry::Separator);

    let processing_label = if state.processing_supported {
        "Processing"
    } else {
        "Processing — not supported here"
    };
    entries.push(check(
        ids::PROCESSING,
        processing_label,
        state.processing,
        state.processing_supported,
    ));
    entries.push(check(
        ids::CORRECTION,
        SWITCH_NAME,
        state.correction_enabled,
        true,
    ));
    // A/B listening only means something while Correction is on (HOM-11).
    let bypass_label = if state.correction_enabled {
        "Bypass (latched)".to_string()
    } else {
        format!("Bypass (latched) — turn {SWITCH_NAME} on")
    };
    entries.push(check(
        ids::BYPASS,
        &bypass_label,
        state.correction_enabled && state.bypassed,
        state.correction_enabled,
    ));
    // OUT-19: only shown once the user paired two routes in Outputs.
    if let Some(target) = &state.ab_target {
        entries.push(item(ids::AB, &format!("A/B: switch to {target}"), true));
    }
    if let Some(enabled) = state.volume_keys {
        entries.push(check(ids::VOLUME_KEYS, "Volume keys", enabled, true));
        if enabled && state.volume_keys_blocked {
            entries.push(item(
                ids::VOLUME_KEYS_ALLOW,
                "Allow Volume Keys in Accessibility…",
                true,
            ));
        }
    }
    entries.push(Entry::Separator);

    entries.push(item(ids::SETTINGS, "Settings…", true));
    entries.push(Entry::Separator);
    entries.push(item(ids::QUIT, "Quit Neutrafi", true));
    entries
}

/// A menu event id, decoded.
#[derive(Debug, PartialEq, Eq)]
pub enum Action<'a> {
    Open,
    Profile(&'a str),
    Target(&'a str),
    Output(&'a str),
    Mute,
    Correction,
    Processing,
    Bypass,
    SwitchAb,
    VolumeKeys,
    AllowVolumeKeys,
    Settings,
    Quit,
}

pub fn parse_action(id: &str) -> Option<Action<'_>> {
    if let Some(profile) = id.strip_prefix(ids::PROFILE_PREFIX) {
        return Some(Action::Profile(profile));
    }
    if let Some(target) = id.strip_prefix(ids::TARGET_PREFIX) {
        return Some(Action::Target(target));
    }
    if let Some(output) = id.strip_prefix(ids::OUTPUT_PREFIX) {
        return Some(Action::Output(output));
    }
    Some(match id {
        ids::OPEN => Action::Open,
        ids::MUTE => Action::Mute,
        ids::CORRECTION => Action::Correction,
        ids::PROCESSING => Action::Processing,
        ids::BYPASS => Action::Bypass,
        ids::AB => Action::SwitchAb,
        ids::VOLUME_KEYS => Action::VolumeKeys,
        ids::VOLUME_KEYS_ALLOW => Action::AllowVolumeKeys,
        ids::SETTINGS => Action::Settings,
        ids::QUIT => Action::Quit,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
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
        assert!(menu_entries(&state).iter().any(
            |entry| matches!(entry, Entry::Submenu { label, .. } if label == "Output: missing")
        ));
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
        state.bypassed = true;
        assert_eq!(state.status().glyph(), Glyph::Bypass);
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
}
