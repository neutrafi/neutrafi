//! Daylight Studio theme for the plugin editor.
//!
//! Values are taken from `design/system/tokens.json` / `tokens.css`:
//! light and dark peers, a user-selectable accent from the eight preset
//! colours, and a continuous 0–100 contrast slider that interpolates text,
//! border and surface tokens toward the High Contrast Pro endpoint. Chart
//! series and feedback hues stay fixed so the response graph remains readable.
//!
//! The accent derivation follows the contract documented in `tokens.css`:
//! choose white or ink-inverse for text on the accent, adjust the accent until
//! text-on-accent is at least 4.5:1, then ensure the accent is at least 3:1
//! against the surface. Hover, pressed, focus and subtle tokens are derived
//! and re-checked from the adjusted accent.

use nih_plug::prelude::Enum;
use serde::{Deserialize, Serialize};

use nih_plug_egui::egui::Color32;

/// Accent presets from `design/system/tokens.json`.
#[derive(Enum, Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccentPreset {
    #[id = "blue"]
    #[name = "Blue"]
    #[default]
    Blue,
    #[id = "amber"]
    #[name = "Amber"]
    Amber,
    #[id = "coral"]
    #[name = "Coral"]
    Coral,
    #[id = "teal"]
    #[name = "Teal"]
    Teal,
    #[id = "cyan"]
    #[name = "Cyan"]
    Cyan,
    #[id = "rust"]
    #[name = "Rust"]
    Rust,
    #[id = "green"]
    #[name = "Green"]
    Green,
    #[id = "violet"]
    #[name = "Violet"]
    Violet,
}

impl AccentPreset {
    /// The authored preset colour before contrast adjustment.
    pub const fn hex(self) -> u32 {
        match self {
            Self::Blue => 0x1E_5A_C8,
            Self::Amber => 0xE0_B8_6F,
            Self::Coral => 0xFF_6A_55,
            Self::Teal => 0x1F_6F_6B,
            Self::Cyan => 0x5B_E1_FF,
            Self::Rust => 0xA8_43_1F,
            Self::Green => 0x0F_6B_3A,
            Self::Violet => 0x6B_4B_D8,
        }
    }

    /// All presets in display order.
    pub const ALL: [Self; 8] = [
        Self::Blue,
        Self::Amber,
        Self::Coral,
        Self::Teal,
        Self::Cyan,
        Self::Rust,
        Self::Green,
        Self::Violet,
    ];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Amber => "Amber",
            Self::Coral => "Coral",
            Self::Teal => "Teal",
            Self::Cyan => "Cyan",
            Self::Rust => "Rust",
            Self::Green => "Green",
            Self::Violet => "Violet",
        }
    }
}

/// Light or dark peer theme.
#[derive(Enum, Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    /// Daylight Studio light.
    #[id = "light"]
    #[name = "Light"]
    #[default]
    Light,
    /// Daylight Studio dark.
    #[id = "dark"]
    #[name = "Dark"]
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
            accent: AccentPreset::Blue,
            contrast: 0.0,
            theme: ThemeMode::Light,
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

/// The resolved colours for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub mode: ThemeMode,
    pub base: Color32,
    pub raised: Color32,
    pub sunken: Color32,
    pub overlay: Color32,
    pub border_subtle: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub accent_fg: Color32,
    pub accent_subtle: Color32,
    pub accent_subtle_fg: Color32,
    pub accent_focus: Color32,
    pub live: Color32,
    pub live_surface: Color32,
    pub warning: Color32,
    pub warning_surface: Color32,
    pub danger: Color32,
    pub danger_surface: Color32,
    pub neutral: Color32,
    pub neutral_surface: Color32,
    pub chart_canvas: Color32,
    pub grid_minor: Color32,
    pub grid_major: Color32,
    pub axis_line: Color32,
    pub axis_label: Color32,
    pub series_correction: Color32,
    pub series_target: Color32,
    pub series_result: Color32,
    pub series_band: Color32,
}

impl Theme {
    /// Resolve the tokens for one appearance.
    pub fn resolve(appearance: AppearanceSettings) -> Self {
        let appearance = appearance.clamped();
        let t = appearance.contrast / 100.0;
        let (
            base,
            raised,
            sunken,
            overlay,
            border_subtle,
            border,
            border_strong,
            text,
            text_secondary,
            text_tertiary,
        ) = match appearance.theme {
            ThemeMode::Light => (
                mix(rgb(0xF7F7F5), rgb(0xFFFFFF), t),
                mix(rgb(0xFFFFFF), rgb(0xF7F7F7), t),
                mix(rgb(0xEFEFEC), rgb(0xEDEDED), t),
                mix(rgb(0xFFFFFF), rgb(0xFFFFFF), t),
                mix(rgb(0xECECE8), rgb(0xD6D6D6), t),
                mix(rgb(0xDFDFD9), rgb(0x8A8A8A), t),
                mix(rgb(0x8E8E86), rgb(0x4A4A4A), t),
                mix(rgb(0x1B1D1B), rgb(0x000000), t),
                mix(rgb(0x5C605A), rgb(0x333333), t),
                mix(rgb(0x666A63), rgb(0x4F4F4F), t),
            ),
            ThemeMode::Dark => (
                mix(rgb(0x121413), rgb(0x000000), t),
                mix(rgb(0x191C1A), rgb(0x0C0C0C), t),
                mix(rgb(0x0D0F0E), rgb(0x000000), t),
                mix(rgb(0x1E2220), rgb(0x121212), t),
                mix(rgb(0x242824), rgb(0x2E2E2E), t),
                mix(rgb(0x2C302D), rgb(0x4A4A4A), t),
                mix(rgb(0x626A61), rgb(0xB8B8B8), t),
                mix(rgb(0xF1F2EE), rgb(0xFFFFFF), t),
                mix(rgb(0xC0C5BC), rgb(0xE0E0E0), t),
                mix(rgb(0xA0A69B), rgb(0xC8C8C8), t),
            ),
        };

        let surface = raised;
        let accent = derive_accent(appearance.accent.hex(), appearance.theme, surface);

        // Feedback, charts and neutral surfaces are fixed per theme so the
        // response graph and warnings stay readable at every contrast value.
        let (
            live,
            live_surface,
            warning,
            warning_surface,
            danger,
            danger_surface,
            neutral,
            neutral_surface,
        ) = match appearance.theme {
            ThemeMode::Light => (
                rgb(0x0E7C5A),
                rgb(0xE6F4EE),
                rgb(0x8A5A00),
                rgb(0xFBEFDA),
                rgb(0xB42318),
                rgb(0xFAE7E4),
                rgb(0x4A4A56),
                rgb(0xF2F1EC),
            ),
            ThemeMode::Dark => (
                rgb(0x4ADE9E),
                rgb(0x12281F),
                rgb(0xF2C15C),
                rgb(0x2A2414),
                rgb(0xFF8A80),
                rgb(0x2B1614),
                rgb(0xA6ABA2),
                rgb(0x222624),
            ),
        };

        let (
            chart_canvas,
            grid_minor,
            grid_major,
            axis_line,
            axis_label,
            series_correction,
            series_target,
            series_result,
            series_band,
        ) = match appearance.theme {
            ThemeMode::Light => (
                rgb(0xFFFFFF),
                rgb(0xEDEEE9),
                rgb(0xDDDED7),
                rgb(0xD2D3CC),
                rgb(0x666A63),
                rgb(0x5A6270),
                rgb(0x161815),
                rgb(0x1D4ED8),
                Color32::from_rgba_unmultiplied(0x6B, 0x72, 0x80, 0x1A),
            ),
            ThemeMode::Dark => (
                rgb(0x151817),
                rgb(0x20241F),
                rgb(0x313631),
                rgb(0x343A35),
                rgb(0xA0A69B),
                rgb(0xA3ACBD),
                rgb(0xF3F4F6),
                rgb(0x8AB4FF),
                Color32::from_rgba_unmultiplied(0x9C, 0xA3, 0xAF, 0x1F),
            ),
        };

        Self {
            mode: appearance.theme,
            base,
            raised,
            sunken,
            overlay,
            border_subtle,
            border,
            border_strong,
            text,
            text_secondary,
            text_tertiary,
            accent: accent.base,
            accent_hover: accent.hover,
            accent_pressed: accent.pressed,
            accent_fg: accent.fg,
            accent_subtle: accent.subtle,
            accent_subtle_fg: accent.subtle_fg,
            accent_focus: accent.focus,
            live,
            live_surface,
            warning,
            warning_surface,
            danger,
            danger_surface,
            neutral,
            neutral_surface,
            chart_canvas,
            grid_minor,
            grid_major,
            axis_line,
            axis_label,
            series_correction,
            series_target,
            series_result,
            series_band,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct AccentPalette {
    base: Color32,
    hover: Color32,
    pressed: Color32,
    fg: Color32,
    subtle: Color32,
    subtle_fg: Color32,
    focus: Color32,
}

fn derive_accent(hex: u32, mode: ThemeMode, surface: Color32) -> AccentPalette {
    let mut base = rgb(hex);
    let white = rgb(0xFFFFFF);
    let ink = rgb(0x0A0A0C);
    let white_contrast = contrast(base, white);
    let ink_contrast = contrast(base, ink);
    let fg = if white_contrast >= ink_contrast {
        white
    } else {
        ink
    };

    // Text-on-accent first, then UI separation from the surface.
    base = ensure_contrast(base, fg, 4.5);
    base = ensure_contrast(base, surface, 3.0);
    base = ensure_contrast(base, fg, 4.5);

    let hover = match mode {
        ThemeMode::Light => adjust_lightness(base, -0.06),
        ThemeMode::Dark => adjust_lightness(base, 0.05),
    };
    let hover = ensure_contrast(ensure_contrast(hover, fg, 4.5), surface, 3.0);
    let pressed = match mode {
        ThemeMode::Light => adjust_lightness(base, -0.12),
        ThemeMode::Dark => adjust_lightness(base, -0.04),
    };
    let pressed = ensure_contrast(ensure_contrast(pressed, fg, 4.5), surface, 3.0);

    let focus = ensure_contrast(base, surface, 4.5);
    let subtle_ratio = match mode {
        ThemeMode::Light => 0.14,
        ThemeMode::Dark => 0.18,
    };
    let subtle = mix(surface, base, subtle_ratio);
    let subtle_fg = ensure_contrast(base, subtle, 4.5);

    AccentPalette {
        base,
        hover,
        pressed,
        fg,
        subtle,
        subtle_fg,
        focus,
    }
}

fn ensure_contrast(color: Color32, against: Color32, minimum: f64) -> Color32 {
    let mut current = color;
    for _ in 0..100 {
        if contrast(current, against) >= minimum {
            return current;
        }
        // Move away from the reference. A light reference means darken; a dark
        // reference means lighten.
        let step = if luminance(against) > 0.5 {
            -0.01
        } else {
            0.01
        };
        current = adjust_lightness(current, step);
    }
    current
}

fn rgb(value: u32) -> Color32 {
    Color32::from_rgb(
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
    )
}

fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| {
        (a as f32 + (b as f32 - a as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
    )
}

fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.039_28 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(color: Color32) -> f64 {
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

fn contrast(a: Color32, b: Color32) -> f64 {
    let first = luminance(a);
    let second = luminance(b);
    let (lighter, darker) = if first >= second {
        (first, second)
    } else {
        (second, first)
    };
    (lighter + 0.05) / (darker + 0.05)
}

fn adjust_lightness(color: Color32, delta: f64) -> Color32 {
    let (h, s, l) = rgb_to_hsl(color);
    let (r, g, b) = hsl_to_rgb(h, s, (l + delta).clamp(0.0, 1.0));
    Color32::from_rgb(r, g, b)
}

fn rgb_to_hsl(color: Color32) -> (f64, f64, f64) {
    let r = f64::from(color.r()) / 255.0;
    let g = f64::from(color.g()) / 255.0;
    let b = f64::from(color.b()) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < f64::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    if s == 0.0 {
        let value = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return (value, value, value);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |t: f64| {
        let t = if t < 0.0 {
            t + 1.0
        } else if t > 1.0 {
            t - 1.0
        } else {
            t
        };
        let value = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (value * 255.0).round().clamp(0.0, 255.0) as u8
    };
    (channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn appearance(theme: ThemeMode, accent: AccentPreset, contrast: f32) -> AppearanceSettings {
        AppearanceSettings {
            accent,
            contrast,
            theme,
        }
    }

    #[test]
    fn light_zero_contrast_is_exactly_daylight_studio() {
        let theme = Theme::resolve(AppearanceSettings::default());
        assert_eq!(theme.mode, ThemeMode::Light);
        assert_eq!(theme.base, rgb(0xF7F7F5));
        assert_eq!(theme.raised, rgb(0xFFFFFF));
        assert_eq!(theme.text, rgb(0x1B1D1B));
        assert_eq!(theme.border, rgb(0xDFDFD9));
    }

    #[test]
    fn contrast_one_hundred_reaches_the_high_contrast_endpoint() {
        let theme = Theme::resolve(appearance(ThemeMode::Light, AccentPreset::Blue, 100.0));
        assert_eq!(theme.base, rgb(0xFFFFFF));
        assert_eq!(theme.text, rgb(0x000000));
        assert_eq!(theme.border, rgb(0x8A8A8A));
        assert!(contrast(theme.text, theme.base) >= 7.0);
    }

    #[test]
    fn dark_peer_uses_the_dark_tokens() {
        let theme = Theme::resolve(appearance(ThemeMode::Dark, AccentPreset::Blue, 0.0));
        assert_eq!(theme.base, rgb(0x121413));
        assert_eq!(theme.text, rgb(0xF1F2EE));
        assert!(contrast(theme.text, theme.base) >= 12.0);
    }

    #[test]
    fn every_accent_keeps_text_and_ui_contrast_in_both_themes() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for accent in AccentPreset::ALL {
                let theme = Theme::resolve(appearance(mode, accent, 0.0));
                let name = accent.label();
                assert!(
                    contrast(theme.accent_fg, theme.accent) >= 4.5,
                    "{name} text on accent in {mode:?}: {}",
                    contrast(theme.accent_fg, theme.accent)
                );
                assert!(
                    contrast(theme.accent, theme.raised) >= 3.0,
                    "{name} accent against raised in {mode:?}: {}",
                    contrast(theme.accent, theme.raised)
                );
                assert!(
                    contrast(theme.accent_focus, theme.raised) >= 4.5,
                    "{name} focus against raised in {mode:?}"
                );
                assert!(
                    contrast(theme.accent_subtle_fg, theme.accent_subtle) >= 4.5,
                    "{name} subtle foreground in {mode:?}"
                );
            }
        }
    }

    #[test]
    fn accent_does_not_change_the_fixed_chart_series() {
        let blue = Theme::resolve(appearance(ThemeMode::Light, AccentPreset::Blue, 0.0));
        let coral = Theme::resolve(appearance(ThemeMode::Light, AccentPreset::Coral, 100.0));
        assert_eq!(blue.series_result, coral.series_result);
        assert_eq!(blue.series_target, coral.series_target);
        assert_eq!(blue.series_correction, coral.series_correction);
        assert_eq!(blue.warning, coral.warning);
    }
    #[test]
    fn text_on_surface_pairs_meet_wcag_aa_at_every_contrast() {
        // WCAG 2.2 AA body text is 4.5:1. The editor uses these token pairs for
        // the Corrections label, graph legend, axis labels, metadata and
        // footer at the default contrast and at both ends of the slider.
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for contrast_value in [0.0_f32, 50.0, 100.0] {
                let theme = Theme::resolve(appearance(mode, AccentPreset::Blue, contrast_value));
                let surfaces = [
                    ("base", theme.base),
                    ("raised", theme.raised),
                    ("sunken", theme.sunken),
                    ("overlay", theme.overlay),
                    ("warning surface", theme.warning_surface),
                    ("danger surface", theme.danger_surface),
                    ("neutral surface", theme.neutral_surface),
                ];
                for (surface_name, surface) in surfaces {
                    for (name, color) in [
                        ("text", theme.text),
                        ("secondary text", theme.text_secondary),
                        ("tertiary text", theme.text_tertiary),
                    ] {
                        let ratio = contrast(color, surface);
                        assert!(
                            ratio >= 4.5,
                            "{name} on {surface_name} in {mode:?} at contrast \
                             {contrast_value}: {ratio:.2}:1"
                        );
                    }
                }
                for (surface_name, surface) in [
                    ("base", theme.base),
                    ("raised", theme.raised),
                    ("sunken", theme.sunken),
                    ("overlay", theme.overlay),
                    ("chart canvas", theme.chart_canvas),
                ] {
                    let ratio = contrast(theme.axis_label, surface);
                    assert!(
                        ratio >= 4.5,
                        "axis label on {surface_name} in {mode:?} at contrast \
                         {contrast_value}: {ratio:.2}:1"
                    );
                }
            }
        }
    }
}
