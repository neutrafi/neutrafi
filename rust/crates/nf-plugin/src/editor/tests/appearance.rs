//! Appearance window and the systemwide help window: what each draws for the
//! current accent, theme and desktop connection.

use super::draw::settled_texts;
use super::*;
use crate::ipc::IpcSnapshot;

const DEFAULT_TAG: &str = "Default";
const CLOSE_BUTTON: &str = "Close";
const DISABLE_BUTTON: &str = "Disable systemwide";

/// Draw the appearance window (if `show`) and return its labels.
fn appearance_labels(state: &mut EditorState) -> Vec<String> {
    settled_texts(760.0, 480.0, |ui| {
        let ctx = ui.ctx().clone();
        draw_appearance_window(&ctx, state);
    })
}

fn systemwide_labels(state: &mut EditorState) -> Vec<String> {
    settled_texts(760.0, 480.0, |ui| {
        let ctx = ui.ctx().clone();
        draw_systemwide_help(&ctx, state);
    })
}

#[test]
fn appearance_window_shows_the_current_accent_and_marks_only_the_default() {
    for accent in AccentPreset::ALL {
        let (mut state, _commands) = test_state();
        state.show_appearance = true;
        state.appearance = AppearanceSettings {
            accent,
            ..AppearanceSettings::default()
        };
        let labels = appearance_labels(&mut state);
        assert!(
            labels.iter().any(|text| text == accent.label()),
            "{accent:?}"
        );
        assert_eq!(
            labels.iter().any(|text| text == DEFAULT_TAG),
            accent == AccentPreset::default(),
            "{accent:?}: {labels:?}"
        );
        assert!(state.show_appearance, "the window stays open with no click");
    }
}

#[test]
fn appearance_window_offers_both_themes_and_the_contrast_range() {
    let (mut state, _commands) = test_state();
    state.show_appearance = true;
    let labels = appearance_labels(&mut state);
    for expected in ["ACCENT", "CONTRAST", "THEME", "Light", "Dark"] {
        assert!(
            labels.iter().any(|text| text == expected),
            "{expected}: {labels:?}"
        );
    }
    assert!(labels.iter().any(|text| text.contains("High Contrast Pro")));
}

#[test]
fn appearance_window_draws_nothing_while_it_is_closed() {
    let (mut state, _commands) = test_state();
    state.show_appearance = false;
    let labels = appearance_labels(&mut state);
    assert!(!labels.iter().any(|text| text == "ACCENT"));
    assert!(!state.show_appearance);
}

#[test]
fn systemwide_help_offers_the_disable_action_only_while_connected() {
    let cases = [(false, CLOSE_BUTTON, false), (true, DISABLE_BUTTON, true)];
    for (connected, button, offered) in cases {
        let (mut state, _commands) = test_state();
        state.show_systemwide_help = true;
        state.ipc = IpcClient::for_test(IpcSnapshot {
            connected,
            status: None,
            last_error: None,
            disable_error: None,
        });
        let labels = systemwide_labels(&mut state);
        assert!(
            labels.iter().any(|text| text == button),
            "{connected}: {labels:?}"
        );
        assert_eq!(
            labels.iter().any(|text| text == DISABLE_BUTTON),
            offered,
            "connected={connected}"
        );
        assert!(labels
            .iter()
            .any(|text| text.starts_with("Neutrafi is reporting")));
    }
}

#[test]
fn systemwide_help_explains_the_manual_fix_when_the_desktop_is_not_connected() {
    let (mut state, _commands) = test_state();
    state.show_systemwide_help = true;
    let labels = systemwide_labels(&mut state);
    assert!(labels
        .iter()
        .any(|text| text.starts_with("Open the desktop app and turn Neutrafi off")));
    assert!(labels
        .iter()
        .any(|text| text.starts_with("The desktop app does not have the local control endpoint")));
    assert!(state.show_systemwide_help);
}
