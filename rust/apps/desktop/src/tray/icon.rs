//! Tray icon pixels, drawn at runtime so no extra assets ship.
//!
//! macOS gets a monochrome template waveform (the menu bar tints it for light,
//! dark and highlighted states). Windows and Linux get the colour app icon.
//! Either can carry the attention dot (interface spec §0.4: processing off or
//! output missing).

/// Menu-bar template size: 22 pt at 2x.
pub const TEMPLATE_SIZE: u32 = 44;

/// Amber attention dot on the colour icon.
const DOT_COLOR: [u8; 4] = [0xF5, 0xA5, 0x24, 0xFF];
/// Dark ring that separates the dot from the colour icon.
const RING_COLOR: [u8; 4] = [0x10, 0x12, 0x18, 0xFF];

/// The app's waveform as a black-on-transparent template image.
pub fn template_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let (x0, x1) = (0.10 * s, 0.90 * s);
    let amplitude = 0.20 * s;
    let half_width = 0.055 * s;
    // Three crests, matching the app icon.
    let periods = 2.5_f32;
    let samples = 240;
    let points: Vec<(f32, f32)> = (0..=samples)
        .map(|index| {
            let t = index as f32 / samples as f32;
            let x = x0 + t * (x1 - x0);
            let phase = t * periods * std::f32::consts::TAU;
            (x, s / 2.0 - amplitude * phase.sin())
        })
        .collect();
    let mut rgba = vec![0_u8; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
            let distance = points
                .windows(2)
                .map(|pair| segment_distance((cx, cy), pair[0], pair[1]))
                .fold(f32::INFINITY, f32::min);
            let alpha = coverage(half_width - distance);
            let offset = ((py * size + px) * 4) as usize;
            rgba[offset + 3] = (alpha * 255.0).round() as u8;
        }
    }
    rgba
}

/// Draw the attention dot in the bottom-right corner.
///
/// A template image is monochrome, so the dot is cut out of the waveform with
/// a transparent ring and filled black; the colour icon gets an amber dot on a
/// dark ring.
pub fn add_badge(rgba: &mut [u8], width: u32, height: u32, template: bool) {
    let size = width.min(height) as f32;
    let radius = 0.19 * size;
    let ring = 0.07 * size;
    let pad = 0.03 * size;
    let cx = width as f32 - pad - ring - radius;
    let cy = height as f32 - pad - ring - radius;
    for py in 0..height {
        for px in 0..width {
            let distance = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
            let ring_cover = coverage(radius + ring - distance);
            if ring_cover <= 0.0 {
                continue;
            }
            let dot_cover = coverage(radius - distance);
            let offset = ((py * width + px) * 4) as usize;
            let pixel = &mut rgba[offset..offset + 4];
            if template {
                // Clear the ring, then lay the dot on the cleared area.
                let kept = f32::from(pixel[3]) * (1.0 - ring_cover);
                pixel[..3].fill(0);
                pixel[3] = (kept + 255.0 * dot_cover).min(255.0).round() as u8;
            } else {
                blend(pixel, RING_COLOR, ring_cover);
                blend(pixel, DOT_COLOR, dot_cover);
            }
        }
    }
}

/// Antialiasing coverage for a signed distance inside an edge, in pixels.
fn coverage(inside: f32) -> f32 {
    (inside + 0.5).clamp(0.0, 1.0)
}

fn blend(pixel: &mut [u8], color: [u8; 4], amount: f32) {
    if amount <= 0.0 {
        return;
    }
    for channel in 0..4 {
        let base = f32::from(pixel[channel]);
        let top = f32::from(color[channel]);
        pixel[channel] = (base + (top - base) * amount).round() as u8;
    }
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

    fn alpha(rgba: &[u8], size: u32, x: u32, y: u32) -> u8 {
        rgba[((y * size + x) * 4 + 3) as usize]
    }

    #[test]
    fn template_is_a_transparent_black_waveform() {
        let rgba = template_rgba(TEMPLATE_SIZE);
        assert_eq!(rgba.len(), (TEMPLATE_SIZE * TEMPLATE_SIZE * 4) as usize);
        // Corners are empty; the wave crosses the vertical centre at x = 10%.
        assert_eq!(alpha(&rgba, TEMPLATE_SIZE, 0, 0), 0);
        assert_eq!(alpha(&rgba, TEMPLATE_SIZE, 43, 43), 0);
        assert!(alpha(&rgba, TEMPLATE_SIZE, 4, 22) > 200);
        // Template colour is black; only alpha carries the shape.
        assert!(rgba.chunks(4).all(|pixel| pixel[..3] == [0, 0, 0]));
    }

    #[test]
    fn colour_badge_paints_the_bottom_right_and_leaves_the_rest() {
        let size = 64;
        let mut rgba = vec![200_u8; (size * size * 4) as usize];
        add_badge(&mut rgba, size, size, false);
        let centre = (size as f32 - 0.03 * 64.0 - 0.07 * 64.0 - 0.19 * 64.0) as u32;
        let offset = ((centre * size + centre) * 4) as usize;
        assert_eq!(&rgba[offset..offset + 4], &DOT_COLOR);
        assert_eq!(&rgba[0..4], &[200, 200, 200, 200]);
    }

    #[test]
    fn template_badge_cuts_a_ring_around_a_solid_dot() {
        let size = TEMPLATE_SIZE;
        let mut rgba = vec![0_u8; (size * size * 4) as usize];
        for pixel in rgba.chunks_mut(4) {
            pixel[3] = 255;
        }
        add_badge(&mut rgba, size, size, true);
        let s = size as f32;
        let centre = s - 0.03 * s - 0.07 * s - 0.19 * s;
        let ring_x = (centre + 0.19 * s + 0.035 * s) as u32;
        assert_eq!(alpha(&rgba, size, centre as u32, centre as u32), 255);
        assert!(alpha(&rgba, size, ring_x, centre as u32) < 64);
        assert_eq!(alpha(&rgba, size, 0, 0), 255);
    }
}
