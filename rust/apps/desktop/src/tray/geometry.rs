//! Where the Home popover (macOS) or flyout (Windows) opens.
//!
//! Pure integer math in physical pixels so it can be tested without a
//! display. The tray hands us the icon's rectangle; the monitor gives its work
//! area (the screen minus the menu bar, Dock or taskbar).

/// An axis-aligned rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PxRect {
    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    fn center_x(&self) -> i32 {
        self.x + self.width / 2
    }

    fn center_y(&self) -> i32 {
        self.y + self.height / 2
    }
}

/// Gap between the icon and the popover edge.
pub const GAP: i32 = 6;
/// Smallest distance kept from a work-area edge (interface spec §0.4: 12 pt).
pub const MARGIN: i32 = 12;

/// Top-left corner for a `width` × `height` popover anchored to `icon`.
///
/// The popover opens below an icon in the top half of the screen (macOS menu
/// bar, a top taskbar) and above one in the bottom half (Windows taskbar). An
/// icon left or right of the work area (a vertical taskbar) opens the popover
/// beside it. The result is clamped into the work area, so the popover flips
/// and slides instead of going off screen. Edges away from the icon keep
/// `margin`; the edge facing the icon may touch the work area so the popover
/// stays attached to the menu bar or taskbar.
pub fn popover_origin(
    icon: PxRect,
    work: PxRect,
    width: i32,
    height: i32,
    gap: i32,
    margin: i32,
) -> (i32, i32) {
    let left_of_work = icon.right() <= work.x;
    let right_of_work = icon.x >= work.right();
    if left_of_work || right_of_work {
        let (x, margins) = if left_of_work {
            (icon.right() + gap, (0, margin))
        } else {
            (icon.x - width - gap, (margin, 0))
        };
        let y = icon.center_y() - height / 2;
        return (
            clamp_span(x, width, work.x, work.right(), margins),
            clamp_span(y, height, work.y, work.bottom(), (margin, margin)),
        );
    }
    let below = icon.center_y() < work.center_y();
    let (y, margins) = if below {
        (icon.bottom() + gap, (0, margin))
    } else {
        (icon.y - height - gap, (margin, 0))
    };
    let x = icon.center_x() - width / 2;
    (
        clamp_span(x, width, work.x, work.right(), (margin, margin)),
        clamp_span(y, height, work.y, work.bottom(), margins),
    )
}

/// Keep `[start, start + len)` inside `[lo + margins.0, hi - margins.1)`. A
/// span larger than the room left pins to the low edge so the top/left stays
/// visible.
fn clamp_span(start: i32, len: i32, lo: i32, hi: i32, margins: (i32, i32)) -> i32 {
    let min = lo + margins.0;
    let max = hi - margins.1 - len;
    if max < min {
        return lo.max(min.min(hi - len));
    }
    start.clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: i32 = 720; // 360 pt at 2x
    const H: i32 = 1040; // 520 pt at 2x

    fn rect(x: i32, y: i32, width: i32, height: i32) -> PxRect {
        PxRect {
            x,
            y,
            width,
            height,
        }
    }

    // A 2x 1512x982 pt MacBook screen: 48 px menu bar on top.
    fn mac_work() -> PxRect {
        rect(0, 48, 3024, 1916)
    }

    #[test]
    fn mac_menu_bar_icon_opens_centered_below_the_icon() {
        let icon = rect(2000, 0, 44, 48);
        let (x, y) = popover_origin(icon, mac_work(), W, H, GAP, MARGIN);
        assert_eq!(x, 2022 - W / 2);
        assert_eq!(y, 48 + GAP);
    }

    #[test]
    fn icon_near_the_right_edge_slides_left_inside_the_margin() {
        let icon = rect(2960, 0, 44, 48);
        let (x, _) = popover_origin(icon, mac_work(), W, H, GAP, MARGIN);
        assert_eq!(x, 3024 - MARGIN - W);
    }

    #[test]
    fn icon_near_the_left_edge_slides_right_inside_the_margin() {
        let icon = rect(4, 0, 44, 48);
        let (x, _) = popover_origin(icon, mac_work(), W, H, GAP, MARGIN);
        assert_eq!(x, MARGIN);
    }

    #[test]
    fn windows_bottom_taskbar_opens_above_the_icon() {
        // 1920x1080 at 1x with a 48 px taskbar at the bottom.
        let work = rect(0, 0, 1920, 1032);
        let icon = rect(1700, 1040, 32, 32);
        let (x, y) = popover_origin(icon, work, 360, 560, GAP, MARGIN);
        assert_eq!(x, 1716 - 180);
        // Sits directly on the taskbar edge of the work area.
        assert_eq!(y, 1032 - 560);
    }

    #[test]
    fn windows_overflow_icon_near_the_corner_is_clamped_on_both_axes() {
        let work = rect(0, 0, 1920, 1032);
        let icon = rect(1900, 1040, 20, 32);
        let (x, y) = popover_origin(icon, work, 360, 560, GAP, MARGIN);
        assert_eq!(x, 1920 - MARGIN - 360);
        assert_eq!(y, 1032 - 560);
    }

    #[test]
    fn top_taskbar_flips_the_popover_below() {
        let work = rect(0, 40, 1920, 1040);
        let icon = rect(1700, 4, 32, 32);
        let (_, y) = popover_origin(icon, work, 360, 560, GAP, MARGIN);
        assert_eq!(y, 36 + GAP);
    }

    #[test]
    fn vertical_taskbar_opens_beside_the_icon() {
        // Taskbar on the right: work area ends at 1872.
        let work = rect(0, 0, 1872, 1080);
        let icon = rect(1880, 900, 32, 32);
        let (x, y) = popover_origin(icon, work, 360, 560, GAP, MARGIN);
        assert_eq!(x, 1872 - 360);
        assert_eq!(y, 1080 - MARGIN - 560);

        // Taskbar on the left: work area starts at 48.
        let work = rect(48, 0, 1872, 1080);
        let icon = rect(8, 100, 32, 32);
        let (x, y) = popover_origin(icon, work, 360, 560, GAP, MARGIN);
        assert_eq!(x, 48);
        assert_eq!(y, MARGIN);
    }

    #[test]
    fn secondary_monitor_offsets_are_respected() {
        // A monitor left of the primary one, at negative coordinates.
        let work = rect(-1920, 25, 1920, 1055);
        let icon = rect(-300, 0, 30, 25);
        let (x, y) = popover_origin(icon, work, 360, 520, GAP, MARGIN);
        assert_eq!(x, -285 - 180);
        assert_eq!(y, 25 + GAP);
    }

    #[test]
    fn a_popover_taller_than_the_screen_keeps_its_top_visible() {
        let work = rect(0, 25, 800, 500);
        let icon = rect(400, 0, 30, 25);
        let (_, y) = popover_origin(icon, work, 360, 1040, GAP, MARGIN);
        assert_eq!(y, 25);
    }
}
