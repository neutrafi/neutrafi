//! Tray icon pixels, drawn at runtime so no extra assets ship.
//!
//! macOS: the Neutrafi logo curve (`design/icons/svg/menubar-template.svg`;
//! same path as `design/icons/svg/app-mark.svg`) with
//! the status dot top-right (drawStatusCard: Live green, Bypass amber, Clip
//! red, Off dimmed without a dot). A template image cannot carry the dot
//! colour, so this is a colour image whose ink follows the menu bar: dark ink
//! on a light bar, light ink on a dark bar. The tray re-renders it when the
//! bar's appearance changes.
//!
//! Windows and Linux: the colour app icon with the same dot; Off dims it.

use super::model::Glyph;

/// Menu-bar image: 20 × 18 pt at 2x. tray-icon shows it 18 pt tall, so a 1x
/// display gets an exact 2:1 downsample.
pub const MENU_BAR_SIZE: (u32, u32) = (40, 36);

type Rgba = [u8; 4];

/// Menu-bar ink, like the bar's own label colour.
const INK_ON_LIGHT: Rgba = [0x00, 0x00, 0x00, 0xD9];
const INK_ON_DARK: Rgba = [0xFF, 0xFF, 0xFF, 0xFF];
/// Opacity of the Off glyph (design 28: 0.4).
const OFF_OPACITY: f32 = 0.4;

/// BASE status colours of design 28 (dark, light).
const GOOD: (Rgba, Rgba) = ([0x30, 0xD1, 0x58, 0xFF], [0x24, 0x8A, 0x3D, 0xFF]);
const WARN: (Rgba, Rgba) = ([0xFF, 0xD6, 0x0A, 0xFF], [0xC2, 0x6A, 0x00, 0xFF]);
const DANGER: (Rgba, Rgba) = ([0xFF, 0x45, 0x3A, 0xFF], [0xD7, 0x00, 0x15, 0xFF]);

/// Dark ring that separates the dot from the colour app icon.
const RING_COLOR: Rgba = [0x10, 0x12, 0x18, 0xFF];

/// Glyph placement in menu-bar pixels: 24-unit SVG box scaled by `K`, wave
/// centre 0.5 pt below the image centre so the dot fits above it.
const K: f32 = 1.44;
const ORIGIN: (f32, f32) = (-2.0, 19.0 - 12.0 * K);
/// Stroke width in pixels (1.2 pt; design 1.5 of 24 units, a touch heavier
/// so it holds up at 1x).
const STROKE: f32 = 2.4;
/// Dot centre and radius in pixels: design position (top-right of the box),
/// nudged down 1 pt to stay inside the 18 pt bar.
const DOT: (f32, f32, f32) = (33.4, 6.0, 5.5);

/// The dot colour for a glyph, `None` for Off.
fn dot_color(glyph: Glyph, dark_bar: bool) -> Option<Rgba> {
    let pick = |(dark, light): (Rgba, Rgba)| if dark_bar { dark } else { light };
    match glyph {
        Glyph::Live => Some(pick(GOOD)),
        Glyph::Bypass => Some(pick(WARN)),
        Glyph::Clip => Some(pick(DANGER)),
        Glyph::Off => None,
    }
}

/// The menu-bar image for `glyph` on a dark or light menu bar.
pub fn menu_bar_rgba(glyph: Glyph, dark_bar: bool) -> Vec<u8> {
    let (width, height) = MENU_BAR_SIZE;
    let mut rgba = vec![0_u8; (width * height * 4) as usize];
    let mut ink = if dark_bar { INK_ON_DARK } else { INK_ON_LIGHT };
    if glyph == Glyph::Off {
        ink[3] = (f32::from(ink[3]) * OFF_OPACITY).round() as u8;
    }
    let points = waveform_points();
    let dot = dot_color(glyph, dark_bar);
    for py in 0..height {
        for px in 0..width {
            let p = (px as f32 + 0.5, py as f32 + 0.5);
            let distance = points
                .windows(2)
                .map(|pair| segment_distance(p, pair[0], pair[1]))
                .fold(f32::INFINITY, f32::min);
            let offset = ((py * width + px) * 4) as usize;
            let pixel = &mut rgba[offset..offset + 4];
            over(pixel, ink, coverage(STROKE / 2.0 - distance));
            if let Some(color) = dot {
                let (cx, cy, radius) = DOT;
                let from_dot = ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt();
                over(pixel, color, coverage(radius - from_dot));
            }
        }
    }
    rgba
}

/// The colour app icon for `glyph`: a dot on a dark ring top-right, or the
/// whole icon dimmed for Off.
pub fn app_icon_rgba(base: &[u8], width: u32, height: u32, glyph: Glyph) -> Vec<u8> {
    let mut rgba = base.to_vec();
    let Some(color) = dot_color(glyph, true) else {
        for pixel in rgba.chunks_mut(4) {
            pixel[3] = (f32::from(pixel[3]) * OFF_OPACITY).round() as u8;
        }
        return rgba;
    };
    let size = width.min(height) as f32;
    let radius = 0.19 * size;
    let ring = 0.07 * size;
    let pad = 0.03 * size;
    let cx = width as f32 - pad - ring - radius;
    let cy = pad + ring + radius;
    for py in 0..height {
        for px in 0..width {
            let distance = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
            let ring_cover = coverage(radius + ring - distance);
            if ring_cover <= 0.0 {
                continue;
            }
            let offset = ((py * width + px) * 4) as usize;
            let pixel = &mut rgba[offset..offset + 4];
            over(pixel, RING_COLOR, ring_cover);
            over(pixel, color, coverage(radius - distance));
        }
    }
    rgba
}

/// The Neutrafi logo curve (`design/icons/svg/menubar-template.svg`, same path
/// as `design/icons/svg/app-mark.svg`) as a polyline in menu-bar pixels.
fn waveform_points() -> Vec<(f32, f32)> {
    const SEGMENTS: [[(f32, f32); 4]; 8] = [
        [(3.0, 12.0), (3.75, 9.53), (4.5, 7.29), (5.25, 7.29)],
        [(5.25, 7.29), (6.0, 7.29), (6.75, 9.53), (7.5, 12.0)],
        [(7.5, 12.0), (8.25, 14.47), (9.0, 16.71), (9.75, 16.71)],
        [(9.75, 16.71), (10.5, 16.71), (11.25, 14.47), (12.0, 12.0)],
        [(12.0, 12.0), (12.75, 9.53), (13.5, 7.29), (14.25, 7.29)],
        [(14.25, 7.29), (15.0, 7.29), (15.75, 9.53), (16.5, 12.0)],
        [(16.5, 12.0), (17.25, 14.47), (18.0, 16.71), (18.75, 16.71)],
        [(18.75, 16.71), (19.5, 16.71), (20.25, 14.47), (21.0, 12.0)],
    ];
    const STEPS: usize = 32;
    let map = |(x, y): (f32, f32)| (ORIGIN.0 + x * K, ORIGIN.1 + y * K);
    let mut points = vec![map(SEGMENTS[0][0])];
    for [p0, p1, p2, p3] in SEGMENTS {
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            points.push(map((
                a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
                a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
            )));
        }
    }
    points
}

/// Antialiasing coverage for a signed distance inside an edge, in pixels.
fn coverage(inside: f32) -> f32 {
    (inside + 0.5).clamp(0.0, 1.0)
}

/// Source-over of `color` at `amount` onto a straight-alpha pixel.
fn over(pixel: &mut [u8], color: Rgba, amount: f32) {
    let top = f32::from(color[3]) / 255.0 * amount;
    if top <= 0.0 {
        return;
    }
    let below = f32::from(pixel[3]) / 255.0;
    let alpha = top + below * (1.0 - top);
    for channel in 0..3 {
        let mixed = (f32::from(color[channel]) * top
            + f32::from(pixel[channel]) * below * (1.0 - top))
            / alpha;
        pixel[channel] = mixed.round() as u8;
    }
    pixel[3] = (alpha * 255.0).round() as u8;
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    let (qx, qy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - qx).powi(2) + (p.1 - qy).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Glyph; 4] = [Glyph::Live, Glyph::Bypass, Glyph::Off, Glyph::Clip];

    fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> Rgba {
        let offset = ((y * width + x) * 4) as usize;
        rgba[offset..offset + 4].try_into().unwrap()
    }

    /// The wave's first crossing of its centre line, at SVG (3, 12).
    fn on_stroke() -> (u32, u32) {
        let (x, y) = (ORIGIN.0 + 3.0 * K, ORIGIN.1 + 12.0 * K);
        (x.round() as u32, y as u32)
    }

    #[test]
    fn every_state_and_bar_appearance_renders_a_distinct_image() {
        let mut images: Vec<Vec<u8>> = Vec::new();
        for dark in [false, true] {
            for glyph in ALL {
                let image = menu_bar_rgba(glyph, dark);
                assert_eq!(image.len(), (40 * 36 * 4) as usize);
                assert!(!images.contains(&image), "{glyph:?} dark={dark} repeats");
                images.push(image);
            }
        }
    }

    #[test]
    fn ink_follows_the_menu_bar_and_off_is_dimmed() {
        let (width, _) = MENU_BAR_SIZE;
        let (x, y) = on_stroke();
        let light = pixel(&menu_bar_rgba(Glyph::Live, false), width, x, y);
        let dark = pixel(&menu_bar_rgba(Glyph::Live, true), width, x, y);
        assert_eq!(&light[..3], &[0, 0, 0]);
        assert_eq!(&dark[..3], &[255, 255, 255]);
        assert!(light[3] > 150 && dark[3] > 150);
        let off = pixel(&menu_bar_rgba(Glyph::Off, true), width, x, y);
        assert!(off[3] < dark[3] / 2 + 10 && off[3] > 0);
        // Corners stay clear.
        assert_eq!(pixel(&menu_bar_rgba(Glyph::Clip, true), width, 0, 35)[3], 0);
    }

    #[test]
    fn dot_sits_top_right_in_the_state_colour() {
        let (width, _) = MENU_BAR_SIZE;
        let (cx, cy) = (DOT.0 as u32, DOT.1 as u32);
        for (glyph, colours) in [
            (Glyph::Live, GOOD),
            (Glyph::Bypass, WARN),
            (Glyph::Clip, DANGER),
        ] {
            assert_eq!(pixel(&menu_bar_rgba(glyph, true), width, cx, cy), colours.0);
            assert_eq!(
                pixel(&menu_bar_rgba(glyph, false), width, cx, cy),
                colours.1
            );
        }
        assert_eq!(pixel(&menu_bar_rgba(Glyph::Off, true), width, cx, cy)[3], 0);
        // The dot never touches the image edge.
        assert!(DOT.1 - DOT.2 >= 0.5 && DOT.0 + DOT.2 <= 40.0 - 0.5);
    }

    #[test]
    fn app_icon_gets_the_dot_top_right_or_dims_for_off() {
        let size = 64;
        let base = vec![200_u8; (size * size * 4) as usize];
        let s = size as f32;
        let centre_x = (s - 0.03 * s - 0.07 * s - 0.19 * s) as u32;
        let centre_y = (0.03 * s + 0.07 * s + 0.19 * s) as u32;
        let images: Vec<Vec<u8>> = ALL
            .iter()
            .map(|glyph| app_icon_rgba(&base, size, size, *glyph))
            .collect();
        assert_eq!(pixel(&images[0], size, centre_x, centre_y), GOOD.0);
        assert_eq!(pixel(&images[1], size, centre_x, centre_y), WARN.0);
        assert_eq!(pixel(&images[3], size, centre_x, centre_y), DANGER.0);
        // Away from the dot the icon is untouched; Off dims everything.
        assert_eq!(pixel(&images[0], size, 2, 60), [200, 200, 200, 200]);
        assert_eq!(pixel(&images[2], size, 2, 60), [200, 200, 200, 80]);
        assert_eq!(pixel(&images[2], size, centre_x, centre_y)[3], 80);
    }
}
