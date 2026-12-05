//! Liquid Glass theme for the plugin editor.
//!
//! Values follow `design/figcraft/pages/28-liquid-glass.mjs` (BASE and
//! ACCENTS) and the desktop app's `rust/ui/src/lib/theme.ts`: dark and light
//! peers, a user-selectable accent from the seven Liquid Glass presets
//! (Graphite default), and a continuous 0–100 contrast slider that
//! interpolates text, border and surface tokens toward the High Contrast Pro
//! endpoint. egui has no backdrop blur, so the glass is drawn opaque: a
//! vertical gradient, a 1 px rim and a top highlight. The board for this
//! editor is `design/figcraft/pages/35-lg-plugin.mjs`; the plugin is dark by
//! default (platform rule: plugins live in dark DAWs).
//!
//! The accent derivation contract is unchanged from the Daylight Studio
//! theme: choose white or ink-inverse for text on the accent, adjust the
//! accent until text-on-accent is at least 4.5:1, then ensure the accent is at
//! least 3:1 against the surface. Hover, pressed, focus and subtle tokens are
//! derived and re-checked from the adjusted accent. The accent drives the
//! result curve, switches and the knob arc; status colours never follow it.

use nih_plug::prelude::Enum;
use serde::{Deserialize, Serialize};

use nih_plug_egui::egui::Color32;

/// Accent presets from `ACCENTS` in `design/figcraft/pages/28-liquid-glass.mjs`.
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
            (Self::Graphite, ThemeMode::Dark) => (0xE5_E5_EA, 0xAE_AE_B2),
            (Self::Graphite, ThemeMode::Light) => (0x3A_3A_3C, 0x8E_8E_93),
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

/// The resolved colours for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub mode: ThemeMode,
    /// Window background.
    pub base: Color32,
    /// Glass card, middle of its gradient. Contrast checks use this.
    pub raised: Color32,
    /// Glass card gradient, top and bottom stops.
    pub glass_top: Color32,
    pub glass_bottom: Color32,
    /// Recessed tracks, wells and the slider rail.
    pub sunken: Color32,
    /// Popovers and windows.
    pub overlay: Color32,
    /// Capsule control fill and its hover.
    pub control: Color32,
    pub control_hover: Color32,
    /// Top specular line on glass (translucent white).
    pub highlight: Color32,
    /// Drop shadow under floating glass.
    pub shadow: Color32,
    /// Glow strength (design `glowK`): 1 in dark, 0.65 in light.
    pub glow: f32,
    pub border_subtle: Color32,
    /// The 1 px glass rim.
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub accent: Color32,
    /// Lit top of accent gradients (switch, mark).
    pub accent_hi: Color32,
    /// Second gradient stop (knob arc start).
    pub accent2: Color32,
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

/// Contrast-interpolated surface, border and text roles.
struct Roles {
    base: Color32,
    raised: Color32,
    glass_top: Color32,
    glass_bottom: Color32,
    sunken: Color32,
    overlay: Color32,
    control: Color32,
    control_hover: Color32,
    border_subtle: Color32,
    border: Color32,
    border_strong: Color32,
    text: Color32,
    text_secondary: Color32,
    text_tertiary: Color32,
}

impl Roles {
    /// Liquid Glass values: BASE in 28-liquid-glass.mjs composited over the
    /// solid window colour, with the desktop app's AA text greys.
    fn liquid_glass(mode: ThemeMode) -> Self {
        let white = rgb(0xFFFFFF);
        let black = rgb(0x000000);
        match mode {
            ThemeMode::Dark => {
                let base = rgb(0x1C1D23);
                let raised = mix(base, white, 0.07);
                Self {
                    base,
                    raised,
                    glass_top: mix(base, white, 0.10),
                    glass_bottom: mix(base, white, 0.04),
                    sunken: mix(base, black, 0.35),
                    overlay: mix(base, white, 0.05),
                    control: mix(raised, white, 0.08),
                    control_hover: mix(raised, white, 0.12),
                    border_subtle: mix(raised, white, 0.08),
                    border: mix(raised, white, 0.16),
                    border_strong: mix(raised, white, 0.42),
                    text: rgb(0xFFFFFF),
                    text_secondary: rgb(0xD1D1D6),
                    text_tertiary: rgb(0xB4B4BA),
                }
            }
            ThemeMode::Light => {
                let base = rgb(0xF2F3F7);
                let raised = mix(base, white, 0.66);
                Self {
                    base,
                    raised,
                    glass_top: mix(base, white, 0.82),
                    glass_bottom: mix(base, white, 0.5),
                    sunken: mix(base, black, 0.06),
                    overlay: mix(base, white, 0.7),
                    control: white,
                    control_hover: mix(white, black, 0.04),
                    border_subtle: mix(raised, black, 0.08),
                    border: mix(raised, black, 0.14),
                    border_strong: mix(raised, black, 0.52),
                    text: rgb(0x1D1D1F),
                    text_secondary: rgb(0x48484C),
                    text_tertiary: rgb(0x5A5A5F),
                }
            }
        }
    }

    /// High Contrast Pro (dirI), the contrast = 100 endpoint.
    fn high_contrast(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                base: rgb(0x000000),
                raised: rgb(0x0C0C0C),
                glass_top: rgb(0x0C0C0C),
                glass_bottom: rgb(0x0C0C0C),
                sunken: rgb(0x000000),
                overlay: rgb(0x121212),
                control: rgb(0x1A1A1A),
                control_hover: rgb(0x262626),
                border_subtle: rgb(0x2E2E2E),
                border: rgb(0x4A4A4A),
                border_strong: rgb(0xB8B8B8),
                text: rgb(0xFFFFFF),
                text_secondary: rgb(0xE0E0E0),
                text_tertiary: rgb(0xC8C8C8),
            },
            ThemeMode::Light => Self {
                base: rgb(0xFFFFFF),
                raised: rgb(0xF7F7F7),
                glass_top: rgb(0xF7F7F7),
                glass_bottom: rgb(0xF7F7F7),
                sunken: rgb(0xEDEDED),
                overlay: rgb(0xFFFFFF),
                control: rgb(0xFFFFFF),
                control_hover: rgb(0xEDEDED),
                border_subtle: rgb(0xD6D6D6),
                border: rgb(0x8A8A8A),
                border_strong: rgb(0x4A4A4A),
                text: rgb(0x000000),
                text_secondary: rgb(0x333333),
                text_tertiary: rgb(0x4F4F4F),
            },
        }
    }

    fn interpolate(mode: ThemeMode, t: f32) -> Self {
        let from = Self::liquid_glass(mode);
        let to = Self::high_contrast(mode);
        Self {
            base: mix(from.base, to.base, t),
            raised: mix(from.raised, to.raised, t),
            glass_top: mix(from.glass_top, to.glass_top, t),
            glass_bottom: mix(from.glass_bottom, to.glass_bottom, t),
            sunken: mix(from.sunken, to.sunken, t),
            overlay: mix(from.overlay, to.overlay, t),
            control: mix(from.control, to.control, t),
            control_hover: mix(from.control_hover, to.control_hover, t),
            border_subtle: mix(from.border_subtle, to.border_subtle, t),
            border: mix(from.border, to.border, t),
            border_strong: mix(from.border_strong, to.border_strong, t),
            text: mix(from.text, to.text, t),
            text_secondary: mix(from.text_secondary, to.text_secondary, t),
            text_tertiary: mix(from.text_tertiary, to.text_tertiary, t),
        }
    }
}

impl Theme {
    /// Resolve the tokens for one appearance.
    pub fn resolve(appearance: AppearanceSettings) -> Self {
        let appearance = appearance.clamped();
        let mode = appearance.theme;
        let t = appearance.contrast / 100.0;
        let roles = Roles::interpolate(mode, t);
        let white = rgb(0xFFFFFF);
        let black = rgb(0x000000);

        let surface = roles.raised;
        let (accent_hex, accent2_hex) = appearance.accent.hex(mode);
        let accent = derive_accent(accent_hex, mode, surface);

        // Feedback colours are fixed per theme (the desktop app's
        // `--nf-color-feedback-*`), so warnings read the same with any accent.
        let (
            live,
            live_surface,
            warning,
            warning_surface,
            danger,
            danger_surface,
            neutral,
            neutral_surface,
        ) = match mode {
            ThemeMode::Light => (
                rgb(0x1D7A35),
                rgb(0xE3F3E7),
                rgb(0x8A5A00),
                rgb(0xFBF0DA),
                rgb(0xC41A1A),
                rgb(0xFBE7E6),
                rgb(0x48484C),
                mix(roles.raised, black, 0.06),
            ),
            ThemeMode::Dark => (
                rgb(0x4ADE80),
                rgb(0x13291C),
                rgb(0xFFD60A),
                rgb(0x2A2414),
                rgb(0xFF8A80),
                rgb(0x2B1614),
                rgb(0xD1D1D6),
                mix(roles.raised, white, 0.10),
            ),
        };

        // The chart sits straight on the card glass: ink grid, a dashed ink
        // target, and the result curve in the accent (27-glass-directions
        // drawChart). The correction-only series and the band stay fixed.
        let canvas = roles.raised;
        let (ink, glow, shadow, highlight_alpha) = match mode {
            ThemeMode::Dark => (white, 1.0, black.gamma_multiply(0.55), 0.24),
            ThemeMode::Light => (
                rgb(0x1D1D1F),
                0.65,
                Color32::from_rgb(0x1A, 0x25, 0x50).gamma_multiply(0.28),
                0.9,
            ),
        };
        let (series_correction, series_band) = match mode {
            ThemeMode::Dark => (
                rgb(0xA3ACBD),
                Color32::from_rgba_unmultiplied(0x9C, 0xA3, 0xAF, 0x1F),
            ),
            ThemeMode::Light => (
                rgb(0x5A6270),
                Color32::from_rgba_unmultiplied(0x6B, 0x72, 0x80, 0x1A),
            ),
        };

        Self {
            mode,
            base: roles.base,
            raised: roles.raised,
            glass_top: roles.glass_top,
            glass_bottom: roles.glass_bottom,
            sunken: roles.sunken,
            overlay: roles.overlay,
            control: roles.control,
            control_hover: roles.control_hover,
            // The specular line fades out toward High Contrast Pro.
            highlight: white.gamma_multiply(highlight_alpha * (1.0 - t)),
            shadow,
            glow,
            border_subtle: roles.border_subtle,
            border: roles.border,
            border_strong: roles.border_strong,
            text: roles.text,
            text_secondary: roles.text_secondary,
            text_tertiary: roles.text_tertiary,
            accent: accent.base,
            accent_hi: mix(
                accent.base,
                white,
                match mode {
                    ThemeMode::Dark => 0.16,
                    ThemeMode::Light => 0.10,
                },
            ),
            accent2: rgb(accent2_hex),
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
            chart_canvas: canvas,
            grid_minor: mix(canvas, ink, 0.07),
            grid_major: mix(canvas, ink, 0.12),
            axis_line: mix(canvas, ink, 0.22),
            axis_label: roles.text_tertiary,
            series_correction,
            series_target: mix(canvas, ink, 0.7),
            series_result: accent.base,
            series_band,
        }
    }
}

/// Linear blend of two opaque colours (alpha is dropped).
pub(crate) fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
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
    fn new_instances_default_to_dark_graphite() {
        let settings = AppearanceSettings::default();
        assert_eq!(settings.accent, AccentPreset::Graphite);
        assert_eq!(settings.theme, ThemeMode::Dark);
        assert_eq!(settings.contrast, 0.0);
        // A state document without any appearance keys gets the same defaults.
        let empty: AppearanceSettings = serde_json::from_str("{}").expect("empty appearance");
        assert_eq!(empty, settings);
    }

    #[test]
    fn dark_zero_contrast_is_exactly_liquid_glass() {
        let theme = Theme::resolve(AppearanceSettings::default());
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert_eq!(theme.base, rgb(0x1C1D23));
        assert_eq!(theme.text, rgb(0xFFFFFF));
        assert_eq!(theme.text_secondary, rgb(0xD1D1D6));
        assert_eq!(theme.text_tertiary, rgb(0xB4B4BA));
        // Glass: the gradient runs light to dark and the card sits between.
        assert!(luminance(theme.glass_top) > luminance(theme.raised));
        assert!(luminance(theme.raised) > luminance(theme.glass_bottom));
        assert!(luminance(theme.glass_bottom) > luminance(theme.base));
        assert!(theme.highlight.a() > 0);
    }

    #[test]
    fn light_peer_uses_the_liquid_glass_light_tokens() {
        let theme = Theme::resolve(appearance(ThemeMode::Light, AccentPreset::Graphite, 0.0));
        assert_eq!(theme.base, rgb(0xF2F3F7));
        assert_eq!(theme.text, rgb(0x1D1D1F));
        assert!(contrast(theme.text, theme.base) >= 12.0);
    }

    #[test]
    fn contrast_one_hundred_reaches_the_high_contrast_endpoint() {
        let theme = Theme::resolve(appearance(ThemeMode::Dark, AccentPreset::Graphite, 100.0));
        assert_eq!(theme.base, rgb(0x000000));
        assert_eq!(theme.text, rgb(0xFFFFFF));
        assert_eq!(theme.border, rgb(0x4A4A4A));
        assert_eq!(theme.highlight.a(), 0);
        assert!(contrast(theme.text_tertiary, theme.raised) >= 7.0);

        let light = Theme::resolve(appearance(ThemeMode::Light, AccentPreset::Blue, 100.0));
        assert_eq!(light.base, rgb(0xFFFFFF));
        assert_eq!(light.text, rgb(0x000000));
        assert_eq!(light.border, rgb(0x8A8A8A));
    }

    #[test]
    fn every_accent_keeps_text_and_ui_contrast_in_both_themes() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for contrast_value in [0.0_f32, 50.0, 100.0] {
                for accent in AccentPreset::ALL {
                    let theme = Theme::resolve(appearance(mode, accent, contrast_value));
                    let name = accent.label();
                    assert!(
                        contrast(theme.accent_fg, theme.accent) >= 4.5,
                        "{name} text on accent in {mode:?} at {contrast_value}: {}",
                        contrast(theme.accent_fg, theme.accent)
                    );
                    assert!(
                        contrast(theme.accent, theme.raised) >= 3.0,
                        "{name} accent against raised in {mode:?} at {contrast_value}: {}",
                        contrast(theme.accent, theme.raised)
                    );
                    assert!(
                        contrast(theme.accent_focus, theme.raised) >= 4.5,
                        "{name} focus against raised in {mode:?} at {contrast_value}"
                    );
                    assert!(
                        contrast(theme.accent_subtle_fg, theme.accent_subtle) >= 4.5,
                        "{name} subtle foreground in {mode:?} at {contrast_value}"
                    );
                    // Selected rows draw primary text on the subtle accent.
                    assert!(
                        contrast(theme.text, theme.accent_subtle) >= 4.5,
                        "{name} text on subtle accent in {mode:?} at {contrast_value}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_result_curve_follows_the_accent_and_status_colours_do_not() {
        let graphite = Theme::resolve(appearance(ThemeMode::Dark, AccentPreset::Graphite, 0.0));
        let pink = Theme::resolve(appearance(ThemeMode::Dark, AccentPreset::Pink, 0.0));
        assert_eq!(graphite.series_result, graphite.accent);
        assert_eq!(pink.series_result, pink.accent);
        assert_ne!(graphite.series_result, pink.series_result);
        assert_eq!(graphite.series_target, pink.series_target);
        assert_eq!(graphite.series_correction, pink.series_correction);
        assert_eq!(graphite.series_band, pink.series_band);
        assert_eq!(graphite.live, pink.live);
        assert_eq!(graphite.warning, pink.warning);
        assert_eq!(graphite.danger, pink.danger);
    }

    #[test]
    fn kept_accent_ids_load_unchanged() {
        for (id, preset) in [
            ("blue", AccentPreset::Blue),
            ("amber", AccentPreset::Amber),
            ("teal", AccentPreset::Teal),
            ("violet", AccentPreset::Violet),
        ] {
            let json = format!(r#"{{"accent":"{id}","contrast":35.0,"theme":"light"}}"#);
            let settings: AppearanceSettings = serde_json::from_str(&json).expect("kept id loads");
            assert_eq!(settings.accent, preset, "{id}");
            assert_eq!(settings.contrast, 35.0);
            assert_eq!(settings.theme, ThemeMode::Light);
            // Saving writes the same id back.
            let saved = serde_json::to_string(&settings).expect("serialises");
            assert!(saved.contains(&format!(r#""accent":"{id}""#)), "{saved}");
        }
    }

    #[test]
    fn removed_accent_ids_load_as_the_nearest_liquid_glass_preset() {
        for (id, preset) in [
            ("coral", AccentPreset::Pink),
            ("rust", AccentPreset::Amber),
            ("cyan", AccentPreset::Teal),
            ("green", AccentPreset::Teal),
        ] {
            let json = format!(r#"{{"accent":"{id}","contrast":62.0,"theme":"dark"}}"#);
            let settings: AppearanceSettings =
                serde_json::from_str(&json).expect("removed id still loads");
            assert_eq!(settings.accent, preset, "{id}");
            // The rest of the appearance is kept, not reset.
            assert_eq!(settings.contrast, 62.0);
            assert_eq!(settings.theme, ThemeMode::Dark);
        }
    }

    #[test]
    fn new_accent_ids_round_trip() {
        for preset in AccentPreset::ALL {
            let settings = appearance(ThemeMode::Dark, preset, 10.0);
            let json = serde_json::to_string(&settings).expect("serialises");
            let back: AppearanceSettings = serde_json::from_str(&json).expect("parses");
            assert_eq!(back, settings, "{json}");
        }
    }

    #[test]
    fn text_on_surface_pairs_meet_wcag_aa_at_every_contrast() {
        // WCAG 2.2 AA body text is 4.5:1. The editor uses these token pairs for
        // the Corrections label, graph legend, axis labels, metadata and
        // footer at the default contrast and at both ends of the slider.
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for contrast_value in [0.0_f32, 50.0, 100.0] {
                let theme =
                    Theme::resolve(appearance(mode, AccentPreset::Graphite, contrast_value));
                let surfaces = [
                    ("base", theme.base),
                    ("raised", theme.raised),
                    ("glass top", theme.glass_top),
                    ("glass bottom", theme.glass_bottom),
                    ("sunken", theme.sunken),
                    ("overlay", theme.overlay),
                    ("control", theme.control),
                    ("control hover", theme.control_hover),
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
                // Status text (CLIP, warnings) on the card glass.
                for (name, color) in [
                    ("warning", theme.warning),
                    ("danger", theme.danger),
                    ("live", theme.live),
                ] {
                    let ratio = contrast(color, theme.raised);
                    assert!(
                        ratio >= 4.5,
                        "{name} on raised in {mode:?} at contrast {contrast_value}: {ratio:.2}:1"
                    );
                }
            }
        }
    }
}
