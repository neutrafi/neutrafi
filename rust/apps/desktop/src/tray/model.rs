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
    pub const EFFECT_STATUS: &str = "effect_status";
    pub const EFFECT_SETUP: &str = "effect_setup";
    pub const SOUND_SETTINGS: &str = "sound_settings";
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
    /// The effect is confirmed live on the active output (Windows checks its
    /// state file; other platforms follow `processing`).
    pub live: bool,
    /// The live path faulted and passes sound through until Restart.
    pub faulted: bool,
    /// Windows: why the output keeps the effect from running, when the user can change that.
    pub effect_message: Option<String>,
    /// The output the Set up action targets. Without one, the Sound settings help.
    pub effect_setup_output: Option<Choice>,
}

/// Tray status, most urgent first (see [`TrayState::status`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    OutputMissing,
    NotRunning,
    Stopped,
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
            Status::OutputMissing
            | Status::NotRunning
            | Status::Stopped
            | Status::CorrectionOff => Glyph::Off,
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
        } else if self.correction_enabled && self.faulted {
            Status::Stopped
        } else if self.correction_enabled && (!self.processing || !self.live) {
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
        if let Some(message) = &self.effect_message {
            return message.clone();
        }
        let off = format!("{SWITCH_NAME} off");
        let mut parts = vec!["Neutrafi"];
        if let Some(profile) = self.active_name(&self.profiles, &self.active_profile) {
            parts.push(profile);
        }
        parts.push(match self.status() {
            Status::OutputMissing => "Output missing",
            Status::NotRunning => "Not running",
            Status::Stopped => "Stopped",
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
    if let Some(message) = &state.effect_message {
        entries.push(item(ids::EFFECT_STATUS, message, false));
        entries.push(if state.effect_setup_output.is_some() {
            item(ids::EFFECT_SETUP, "Set up", true)
        } else {
            item(ids::SOUND_SETTINGS, "Open Sound settings", true)
        });
        entries.push(Entry::Separator);
    }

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
    SetUp,
    SoundSettings,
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
        ids::EFFECT_SETUP => Action::SetUp,
        ids::SOUND_SETTINGS => Action::SoundSettings,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
