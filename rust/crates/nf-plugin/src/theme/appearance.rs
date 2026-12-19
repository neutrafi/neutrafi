//! Accent presets and appearance settings.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Accent presets, matching `ACCENT_PRESETS` in `rust/ui/src/lib/theme.ts`.
///
/// Stored by its serde name in the `editor-appearance` plugin state. Sessions
/// saved with a Daylight Studio preset that no longer exists load as the
/// nearest Liquid Glass preset through the serde aliases: `coral` → Pink,
/// `rust` → Amber, `cyan` and `green` → Teal. `blue`, `amber`, `teal` and
/// `violet` keep their ids.
#[derive(Enum, Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccentPreset {
    #[id = "graphite"]
    #[name = "Graphite"]
    #[default]
    Graphite,
    #[id = "blue"]
    #[name = "Blue"]
    Blue,
    #[id = "indigo"]
    #[name = "Indigo"]
    Indigo,
    #[id = "violet"]
    #[name = "Violet"]
    Violet,
    #[id = "pink"]
    #[name = "Pink"]
    #[serde(alias = "coral")]
    Pink,
    #[id = "amber"]
    #[name = "Amber"]
    #[serde(alias = "rust")]
    Amber,
    #[id = "teal"]
    #[name = "Teal"]
    #[serde(alias = "cyan", alias = "green")]
    Teal,
}

impl AccentPreset {
    /// The authored `[accent, accent2]` pair for one mode, before contrast
    /// adjustment. `accent2` is the second gradient stop (knob arc).
    pub const fn hex(self, mode: ThemeMode) -> (u32, u32) {
        match (self, mode) {
            (Self::Graphite, ThemeMode::Dark) => (0xFF_FF_FF, 0xAE_AE_AE),
            (Self::Graphite, ThemeMode::Light) => (0x11_11_11, 0x8C_8C_8C),
            (Self::Blue, ThemeMode::Dark) => (0x0A_84_FF, 0x64_D2_FF),
            (Self::Blue, ThemeMode::Light) => (0x00_7A_FF, 0x32_AD_E6),
            (Self::Indigo, ThemeMode::Dark) => (0x6E_6B_FF, 0xB3_8C_FF),
            (Self::Indigo, ThemeMode::Light) => (0x58_56_D6, 0x8E_6B_EF),
            (Self::Violet, ThemeMode::Dark) => (0xBF_5A_F2, 0xFF_7A_D9),
            (Self::Violet, ThemeMode::Light) => (0x9A_3F_D0, 0xD6_5B_B5),
            (Self::Pink, ThemeMode::Dark) => (0xFF_4F_9A, 0xFF_9F_6B),
            (Self::Pink, ThemeMode::Light) => (0xD6_24_6E, 0xF0_6A_4A),
            (Self::Amber, ThemeMode::Dark) => (0xFF_9F_0A, 0xFF_D6_0A),
            (Self::Amber, ThemeMode::Light) => (0xC7_6A_00, 0xF0_9A_00),
            (Self::Teal, ThemeMode::Dark) => (0x30_D5_C8, 0x64_D2_FF),
            (Self::Teal, ThemeMode::Light) => (0x0A_8F_8A, 0x0F_A3_B1),
        }
    }

    /// All presets in display order.
    pub const ALL: [Self; 7] = [
        Self::Graphite,
        Self::Blue,
        Self::Indigo,
        Self::Violet,
        Self::Pink,
        Self::Amber,
        Self::Teal,
    ];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Graphite => "Graphite",
            Self::Blue => "Blue",
            Self::Indigo => "Indigo",
            Self::Violet => "Violet",
            Self::Pink => "Pink",
            Self::Amber => "Amber",
            Self::Teal => "Teal",
        }
    }
}

/// Light or dark peer theme. Dark is the default: plugins live in dark hosts.
#[derive(Enum, Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    /// Liquid Glass light.
    #[id = "light"]
    #[name = "Light"]
    Light,
    /// Liquid Glass dark.
    #[id = "dark"]
    #[name = "Dark"]
    #[default]
    Dark,
}

/// Appearance settings persisted in plugin state (`editor-appearance`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceSettings {
    /// User-selectable accent.
    #[serde(default)]
    pub accent: AccentPreset,
    /// Continuous contrast, 0–100.
    #[serde(default)]
    pub contrast: f32,
    /// Light or dark peer.
    #[serde(default)]
    pub theme: ThemeMode,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            accent: AccentPreset::Graphite,
            contrast: 0.0,
            theme: ThemeMode::Dark,
        }
    }
}

impl AppearanceSettings {
    /// Clamp contrast into the supported range.
    pub fn clamped(mut self) -> Self {
        if !self.contrast.is_finite() {
            self.contrast = 0.0;
        }
        self.contrast = self.contrast.clamp(0.0, 100.0);
        self
    }
}
