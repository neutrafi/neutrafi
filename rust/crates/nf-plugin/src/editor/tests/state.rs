//! Editor state: window-size rounding and restore, the profile choice the
//! panel stores, and appearance changes applied to the egui context.

use super::*;
use crate::editor::state::{restored_window_size, rounded_logical_size};

#[test]
fn logical_size_rounds_to_whole_pixels_and_clamps_bad_values() {
    let cases = [
        ((899.6, 600.4), (900, 600)),
        ((0.5, 1.5), (1, 2)),
        ((-3.0, 0.4), (0, 0)),
        ((f64::NAN, 10.0), (0, 10)),
        ((1.0e12, 0.0), (u32::MAX, 0)),
    ];
    for ((width, height), expected) in cases {
        assert_eq!(
            rounded_logical_size(width, height),
            expected,
            "{width}x{height}"
        );
    }
}

#[test]
fn window_restores_only_when_the_saved_size_differs() {
    let cases = [
        ((900, 600), (760, 480), Some(Vec2::new(900.0, 600.0))),
        ((900, 600), (900, 500), Some(Vec2::new(900.0, 600.0))),
        ((0, 0), (760, 480), Some(Vec2::ZERO)),
        ((900, 600), (900, 600), None),
    ];
    for (saved, current, expected) in cases {
        assert_eq!(
            restored_window_size(saved, current),
            expected,
            "saved {saved:?} current {current:?}"
        );
    }
}

#[test]
fn profile_choice_stores_the_matching_selection() {
    let cases = [
        (ProfileChoice::Stored, ProfileMode::StoredCorrection, None),
        (
            ProfileChoice::FollowDesktop,
            ProfileMode::FollowActiveDesktop,
            None,
        ),
        (
            ProfileChoice::Fixed("studio-room".to_string()),
            ProfileMode::Fixed,
            Some("studio-room"),
        ),
    ];
    for (choice, mode, profile_id) in cases {
        let (mut state, _commands) = test_state();
        state.apply_profile_choice(choice);
        let stored = state.params.profile_selection();
        assert_eq!(stored.mode, mode);
        assert_eq!(stored.profile_id.as_deref(), profile_id);
    }
}

#[test]
fn rejected_profile_id_leaves_the_stored_selection_unchanged() {
    for id in ["", "bad id", "profile/../x", &"a".repeat(200)] {
        let (mut state, _commands) = test_state();
        state.apply_profile_choice(ProfileChoice::FollowDesktop);
        state.apply_profile_choice(ProfileChoice::Fixed(id.to_string()));
        let stored = state.params.profile_selection();
        assert_eq!(stored.mode, ProfileMode::FollowActiveDesktop, "id {id:?}");
        assert_eq!(stored.profile_id, None, "id {id:?}");
    }
}

#[test]
fn profile_choice_is_stored_even_when_the_worker_is_not_running() {
    let (mut state, commands) = test_state();
    // Dropping the receiver makes the worker reload fail; the choice must
    // still be stored for the next activation.
    drop(commands);
    state.apply_profile_choice(ProfileChoice::Fixed("headphones".to_string()));
    let stored = state.params.profile_selection();
    assert_eq!(stored.mode, ProfileMode::Fixed);
    assert_eq!(stored.profile_id.as_deref(), Some("headphones"));
}

#[test]
fn appearance_is_clamped_and_applied_on_the_next_frame() {
    let cases = [(250.0, 100.0), (-4.0, 0.0), (f32::NAN, 0.0), (42.5, 42.5)];
    for (contrast, expected) in cases {
        let (mut state, _commands) = test_state();
        let ctx = egui::Context::default();
        let requested = AppearanceSettings {
            theme: ThemeMode::Light,
            contrast,
            ..AppearanceSettings::default()
        };
        state.set_appearance(requested);
        assert_eq!(state.appearance.contrast, expected, "contrast {contrast}");
        assert_eq!(state.params.appearance().contrast, expected);
        assert_ne!(state.applied_appearance, state.appearance);

        state.apply_style_if_needed(&ctx);
        assert_eq!(state.applied_appearance, state.appearance);
        assert_eq!(state.appearance.theme, ThemeMode::Light);
    }
}

#[test]
fn style_follows_the_light_or_dark_theme_with_the_editor_type_scale() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let (state, _commands) = test_state();
        let appearance = AppearanceSettings {
            theme: mode,
            ..AppearanceSettings::default()
        };
        let theme = Theme::resolve(appearance);
        let mut state = state;
        state.appearance = appearance;
        let ctx = egui::Context::default();
        state.apply_style(&ctx);

        let style = ctx.style_of(egui::Theme::Dark);
        assert_eq!(style.visuals.panel_fill, theme.base, "{mode:?}");
        assert_eq!(style.visuals.dark_mode, mode == ThemeMode::Dark, "{mode:?}");
        assert_eq!(
            style.text_styles[&egui::TextStyle::Body].size,
            12.0,
            "{mode:?}"
        );
        assert_eq!(
            style.text_styles[&egui::TextStyle::Monospace].family,
            FontFamily::Monospace
        );
        assert_eq!(style.spacing.item_spacing, Vec2::new(8.0, 5.0));
    }
}

#[cfg(windows)]
#[test]
fn windows_keeps_the_library_of_an_open_dialog() {
    assert!(crate::editor::state::keep_library_loaded());
}
