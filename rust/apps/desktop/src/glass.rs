//! Native window glass behind the translucent UI: macOS vibrancy, and Mica
//! (falling back to Acrylic) on Windows. Linux has no material, so the page
//! paints solid there. The page side is `data-glass` in `ui/src/lib/theme.ts`.

#[cfg(target_os = "macos")]
use tauri::window::EffectState;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use tauri::window::{Effect, EffectsBuilder};
use tauri::WebviewWindow;

/// Which window is being dressed. Picks the macOS material.
#[derive(Clone, Copy)]
pub enum Glass {
    Main,
    Popover,
    Osd,
}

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
            Glass::Popover => (Effect::Popover, 26.0),
            Glass::Osd => (Effect::HudWindow, 32.0),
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
            32.0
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
        tracing::warn!("Could not apply window glass: {error}");
    }
}
