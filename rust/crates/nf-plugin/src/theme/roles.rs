//! Theme roles resolved from the appearance settings.
#![allow(clippy::wildcard_imports)]

use super::*;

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
pub(super) struct Roles {
    pub(super) base: Color32,
    pub(super) raised: Color32,
    pub(super) glass_top: Color32,
    pub(super) glass_bottom: Color32,
    pub(super) sunken: Color32,
    pub(super) overlay: Color32,
    pub(super) control: Color32,
    pub(super) control_hover: Color32,
    pub(super) border_subtle: Color32,
    pub(super) border: Color32,
    pub(super) border_strong: Color32,
    pub(super) text: Color32,
    pub(super) text_secondary: Color32,
    pub(super) text_tertiary: Color32,
}

impl Roles {
    /// Liquid Glass values: BASE in 28-liquid-glass.mjs composited over the
    /// solid window colour, with the desktop app's AA text greys.
    pub(super) fn liquid_glass(mode: ThemeMode) -> Self {
        let white = rgb(0xFFFFFF);
        let black = rgb(0x000000);
        match mode {
            ThemeMode::Dark => {
                let base = rgb(0x000000);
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
                    text_secondary: rgb(0xD1D1D1),
                    text_tertiary: rgb(0xB4B4B4),
                }
            }
            ThemeMode::Light => {
                let base = rgb(0xFFFFFF);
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
                    text: rgb(0x000000),
                    text_secondary: rgb(0x484848),
                    text_tertiary: rgb(0x5A5A5A),
                }
            }
        }
    }

    /// High Contrast Pro (dirI), the contrast = 100 endpoint.
    pub(super) fn high_contrast(mode: ThemeMode) -> Self {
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

    pub(super) fn interpolate(mode: ThemeMode, t: f32) -> Self {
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
                rgb(0x484848),
                mix(roles.raised, black, 0.06),
            ),
            ThemeMode::Dark => (
                rgb(0x4ADE80),
                rgb(0x13291C),
                rgb(0xFFD60A),
                rgb(0x2A2414),
                rgb(0xFF8A80),
                rgb(0x2B1614),
                rgb(0xD1D1D1),
                mix(roles.raised, white, 0.10),
            ),
        };

        // The chart sits straight on the card glass: ink grid, a dashed ink
        // target, and the result curve in the accent (27-glass-directions
        // drawChart). The correction-only series and the band stay fixed.
        let canvas = roles.raised;
        let (ink, glow, shadow, highlight_alpha) = match mode {
            ThemeMode::Dark => (white, 1.0, black.gamma_multiply(0.55), 0.24),
            ThemeMode::Light => (black, 0.65, black.gamma_multiply(0.28), 0.9),
        };
        let (series_correction, series_band) = match mode {
            ThemeMode::Dark => (
                rgb(0xABABAB),
                Color32::from_rgba_unmultiplied(0xA3, 0xA3, 0xA3, 0x1F),
            ),
            ThemeMode::Light => (
                rgb(0x616161),
                Color32::from_rgba_unmultiplied(0x72, 0x72, 0x72, 0x1A),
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
