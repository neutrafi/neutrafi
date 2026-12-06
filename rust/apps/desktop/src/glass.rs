//! Native window glass behind the translucent UI: macOS vibrancy, and Mica
//! (falling back to Acrylic) on Windows. Linux has no material, so the page
//! paints solid there. The page side is `data-glass` in `ui/src/lib/theme.ts`.

use tauri::window::{Effect, EffectState, EffectsBuilder};
use tauri::WebviewWindow;

/// Which window is being dressed. Picks the macOS material.
#[derive(Clone, Copy)]
pub enum Glass {
    Main,
    Popover,
    Osd,
}

/// Corner radius of the popover's glass, logical px (28-liquid-glass drawPopover).
pub const POPOVER_RADIUS: f64 = 26.0;
/// Corner radius of the OSD's glass, logical px (`--nf-radius-osd`).
pub const OSD_RADIUS: f64 = 32.0;

/// Apply the material for `glass`. A window that refuses it keeps solid paint.
pub fn apply(window: &WebviewWindow, glass: Glass) {
    #[cfg(target_os = "macos")]
    {
        let (material, radius) = match glass {
            // Sidebar is the see-through material (Music, Finder sidebars);
            // UnderWindowBackground is nearly opaque. The page sets how much
            // of it shows (Settings › Appearance › Transparency).
            Glass::Main => (Effect::Sidebar, 12.0),
            // 28-liquid-glass drawPopover: 26 px corners.
            Glass::Popover => (Effect::Popover, POPOVER_RADIUS),
            Glass::Osd => (Effect::HudWindow, OSD_RADIUS),
        };
        report(
            window.set_effects(
                EffectsBuilder::new()
                    .effect(material)
                    .state(EffectState::Active)
                    .radius(radius)
                    .build(),
            ),
        );
    }
    #[cfg(target_os = "windows")]
    {
        let radius = if matches!(glass, Glass::Osd) {
            OSD_RADIUS
        } else {
            8.0
        };
        // Mica needs Windows 11; Acrylic covers Windows 10.
        if window
            .set_effects(
                EffectsBuilder::new()
                    .effect(Effect::Mica)
                    .radius(radius)
                    .build(),
            )
            .is_err()
        {
            report(
                window.set_effects(
                    EffectsBuilder::new()
                        .effect(Effect::Acrylic)
                        .radius(radius)
                        .build(),
                ),
            );
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (window, glass);
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn report(result: tauri::Result<()>) {
    if let Err(error) = result {
        eprintln!("Could not apply window glass: {error}");
    }
}
