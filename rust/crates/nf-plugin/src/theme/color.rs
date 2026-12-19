//! Colour derivation, contrast and colour-space helpers.
#![allow(clippy::wildcard_imports)]

use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct AccentPalette {
    pub(super) base: Color32,
    pub(super) hover: Color32,
    pub(super) pressed: Color32,
    pub(super) fg: Color32,
    pub(super) subtle: Color32,
    pub(super) subtle_fg: Color32,
    pub(super) focus: Color32,
}

pub(super) fn derive_accent(hex: u32, mode: ThemeMode, surface: Color32) -> AccentPalette {
    let mut base = rgb(hex);
    let white = rgb(0xFFFFFF);
    let ink = rgb(0x111111);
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

pub(super) fn ensure_contrast(color: Color32, against: Color32, minimum: f64) -> Color32 {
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

pub(super) fn rgb(value: u32) -> Color32 {
    Color32::from_rgb(
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
    )
}

pub(super) fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.039_28 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) fn luminance(color: Color32) -> f64 {
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

pub(super) fn contrast(a: Color32, b: Color32) -> f64 {
    let first = luminance(a);
    let second = luminance(b);
    let (lighter, darker) = if first >= second {
        (first, second)
    } else {
        (second, first)
    };
    (lighter + 0.05) / (darker + 0.05)
}

pub(super) fn adjust_lightness(color: Color32, delta: f64) -> Color32 {
    let (h, s, l) = rgb_to_hsl(color);
    let (r, g, b) = hsl_to_rgb(h, s, (l + delta).clamp(0.0, 1.0));
    Color32::from_rgb(r, g, b)
}

pub(super) fn rgb_to_hsl(color: Color32) -> (f64, f64, f64) {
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

pub(super) fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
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
