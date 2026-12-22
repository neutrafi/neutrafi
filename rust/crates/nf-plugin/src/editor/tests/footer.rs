//! Footer: the status text and tone for each runtime state, the status colours,
//! the latency readout, and the footer's drawn text.

use super::draw::drawn_texts;
use super::*;
use crate::profile::ProfileRuntimeState;

#[test]
fn footer_status_names_the_first_condition_that_applies() {
    // (state, systemwide, rate mismatch, bypassed) -> text, tone
    let cases: [(ProfileRuntimeState, bool, bool, bool, &str, FooterTone); 9] = [
        (
            ProfileRuntimeState::Loaded,
            false,
            false,
            true,
            "Bypassed \u{00B7} Original sound",
            FooterTone::Warning,
        ),
        (
            ProfileRuntimeState::Error,
            true,
            true,
            true,
            "Bypassed \u{00B7} Original sound",
            FooterTone::Warning,
        ),
        (
            ProfileRuntimeState::Loaded,
            true,
            false,
            false,
            "Double correction \u{00B7} warning",
            FooterTone::Warning,
        ),
        (
            ProfileRuntimeState::Loaded,
            false,
            true,
            false,
            "Rate mismatch \u{00B7} recomputed",
            FooterTone::Warning,
        ),
        (
            ProfileRuntimeState::Error,
            false,
            false,
            false,
            "Profile error \u{00B7} staying flat",
            FooterTone::Danger,
        ),
        (
            ProfileRuntimeState::Loading,
            false,
            false,
            false,
            "Loading profile\u{2026}",
            FooterTone::Idle,
        ),
        (
            ProfileRuntimeState::StoredCorrection,
            false,
            false,
            false,
            "On \u{00B7} Nothing to change",
            FooterTone::Active,
        ),
        (
            ProfileRuntimeState::Loaded,
            false,
            false,
            false,
            "On \u{00B7} Nothing to change",
            FooterTone::Active,
        ),
        (
            ProfileRuntimeState::NoProfile,
            false,
            false,
            false,
            "No desktop profile",
            FooterTone::Idle,
        ),
    ];
    for (state, systemwide, mismatch, bypassed, text, tone) in cases {
        let mut snapshot = EditorSnapshot::default();
        snapshot.status.state = state;
        snapshot.status.sample_rate_mismatch = mismatch;
        let (actual_text, actual_tone) =
            footer_status(&snapshot, "Den", systemwide, true, bypassed);
        assert_eq!(
            actual_text, text,
            "{state:?} systemwide={systemwide} mismatch={mismatch} bypassed={bypassed}"
        );
        assert_eq!(actual_tone, tone, "{state:?}");
    }
}

#[test]
fn the_status_names_what_the_plugin_plays() {
    let mut snapshot = EditorSnapshot::default();
    snapshot.status.state = ProfileRuntimeState::Loaded;
    let text = |snapshot: &EditorSnapshot, on| footer_status(snapshot, "Den", false, on, false).0;
    snapshot.corrects = true;
    assert_eq!(text(&snapshot, true), "On \u{00B7} Nothing to change");
    snapshot.result_db.fill(-3.0);
    assert_eq!(text(&snapshot, true), "On \u{00B7} Den");
    snapshot.corrects = false;
    assert_eq!(text(&snapshot, true), "On \u{00B7} Target only");
    assert_eq!(text(&snapshot, false), "Off \u{00B7} Original sound");
}

#[test]
fn a_long_profile_name_leaves_room_for_the_status_dot() {
    let (state, _commands) = test_state();
    let mut snapshot = EditorSnapshot::default();
    snapshot.status.selection.mode = ProfileMode::Fixed;
    snapshot.status.state = ProfileRuntimeState::Loaded;
    snapshot.status.profile_name = Some("Living room ".repeat(6));
    snapshot.corrects = true;
    snapshot.result_db.fill(-3.0);
    let theme = Theme::resolve(state.appearance);
    let mut used = 0.0;
    drawn_texts(600.0, 40.0, |ui| {
        draw_footer(ui, &state, &snapshot, false, &theme);
        used = ui.min_rect().width();
    });
    assert!(used <= 600.0, "the footer is {used} points wide");
}

#[test]
fn status_colours_follow_the_tone() {
    let theme = Theme::resolve(AppearanceSettings::default());
    let cases = [
        (FooterTone::Active, theme.text_secondary, theme.live),
        (FooterTone::Warning, theme.warning, theme.warning),
        (FooterTone::Danger, theme.danger, theme.danger),
        (
            FooterTone::Idle,
            theme.text_tertiary,
            theme.text.gamma_multiply(0.5),
        ),
    ];
    for (tone, text, dot) in cases {
        assert_eq!(status_color(tone, &theme), text, "{tone:?} text");
        assert_eq!(status_dot_color(tone, &theme), dot, "{tone:?} dot");
    }
}

#[test]
fn latency_text_converts_samples_to_milliseconds_and_clamps_zero_rate() {
    let cases = [
        (0, 48_000, "0.0 ms \u{00B7} 48.0 k"),
        (24, 48_000, "0.5 ms \u{00B7} 48.0 k"),
        (48, 48_000, "1.0 ms \u{00B7} 48.0 k"),
        (441, 44_100, "10.0 ms \u{00B7} 44.1 k"),
        // A zero rate is treated as 1 Hz rather than dividing by zero.
        (5, 0, "5000.0 ms \u{00B7} 0.0 k"),
        (0, 0, "0.0 ms \u{00B7} 0.0 k"),
    ];
    for (latency, rate, text) in cases {
        assert_eq!(latency_text(latency, rate), text, "{latency} at {rate}");
    }
}

#[test]
fn footer_fits_status_dot_and_latency_only_when_their_widths_fit() {
    // (available, status width, latency width, fits)
    let cases = [
        (300.0, 100.0, 50.0, true),
        // 100 + dot 7 + 50 + two 6 pt gaps = 169 pt, exactly the available width.
        (169.0, 100.0, 50.0, true),
        (168.0, 100.0, 50.0, false),
        (120.0, 100.0, 50.0, false),
    ];
    for (available, status, latency, fits) in cases {
        assert_eq!(
            footer_fits(available, status, latency),
            fits,
            "available {available}, status {status}, latency {latency}"
        );
    }
}

#[test]
fn footer_draws_the_format_line_the_status_and_the_latency() {
    let (mut state, _commands) = test_state();
    let mut snapshot = EditorSnapshot::for_sample_rate(44_100);
    snapshot.status.state = ProfileRuntimeState::Loaded;
    snapshot.latency_samples = 24;
    snapshot.corrects = true;
    let theme = Theme::resolve(state.appearance);

    let texts = drawn_texts(760.0, 40.0, |ui| {
        draw_footer(ui, &state, &snapshot, false, &theme);
    });
    assert!(texts
        .iter()
        .any(|text| text == "CLAP \u{00B7} VST3 \u{00B7} AU"));
    assert!(texts
        .iter()
        .any(|text| text == "44.1 kHz \u{00B7} AGPL-3.0 \u{00B7} local only"));
    assert!(texts
        .iter()
        .any(|text| text == "On \u{00B7} Stored correction"));
    assert!(texts.iter().any(|text| text == "0.5 ms \u{00B7} 44.1 k"));

    Arc::get_mut(&mut state.params)
        .expect("unique params")
        .bypass = nice_plug::prelude::BoolParam::new("Bypass", true);
    let texts = drawn_texts(760.0, 40.0, |ui| {
        draw_footer(ui, &state, &snapshot, false, &theme);
    });
    assert!(texts
        .iter()
        .any(|text| text == "Bypassed \u{00B7} Original sound"));
}

#[test]
fn a_profile_error_says_flat_only_when_nothing_plays() {
    let mut snapshot = EditorSnapshot::default();
    snapshot.status.state = ProfileRuntimeState::Error;
    snapshot.status.profile_id = Some("studio".to_string());
    let (text, tone) = footer_status(&snapshot, "Den", false, true, false);
    assert_eq!(text, "Profile error \u{00B7} last good kept");
    assert_eq!(tone, FooterTone::Danger);

    // A stored correction stays on when a file cannot be loaded.
    snapshot.status.profile_id = None;
    snapshot.result_db.fill(-1.0);
    let (text, _) = footer_status(&snapshot, "Den", false, true, false);
    assert_eq!(text, "Profile error \u{00B7} last good kept");
}

#[test]
fn footer_moves_the_latency_into_the_status_hover_when_the_footer_is_narrow() {
    let (state, _commands) = test_state();
    let mut snapshot = EditorSnapshot::for_sample_rate(44_100);
    snapshot.status.state = ProfileRuntimeState::Error;
    snapshot.status.profile_id = Some("studio".to_string());
    snapshot.latency_samples = 24;
    let theme = Theme::resolve(state.appearance);

    // At the 600 px minimum width the longest status leaves no room for the latency.
    let texts = drawn_texts(600.0, 40.0, |ui| {
        draw_footer(ui, &state, &snapshot, false, &theme);
    });
    assert!(texts
        .iter()
        .any(|text| text == "Profile error \u{00B7} last good kept"));
    assert!(!texts.iter().any(|text| text == "0.5 ms \u{00B7} 44.1 k"));
}
