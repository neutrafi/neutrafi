//! Control columns: responsive widths, the target and monitor columns' mode
//! dependent controls, the output meter, and the clip indicator.

use std::sync::Arc;

use nice_plug::prelude::EnumParam;

use super::draw::drawn_texts;
use super::*;
use crate::params::LatencyMode;
use crate::target::TargetMode;

const PREFERENCE_NOTE: &str = "Using the target stored in the desktop profile.";

#[test]
fn decay_holds_rising_peaks_and_falls_ten_percent_per_frame() {
    let cases = [
        (0.0, 0.5, 0.5),
        (0.5, 0.9, 0.9),
        (1.0, 0.2, 0.9),
        (0.0, 0.0, 0.0),
        (-6.0, -9.0, -5.4),
        (0.8, 0.0, 0.72),
    ];
    for (held, current, expected) in cases {
        let actual = decay(held, current);
        assert!(
            (actual - expected).abs() < 1e-4,
            "decay({held}, {current}) = {actual}, expected {expected}"
        );
    }
}

#[test]
fn control_columns_clamp_the_output_column_and_keep_the_target_share() {
    let cases = [
        (300.0, false, 150.0),
        (600.0, false, 162.0),
        (600.0, true, 162.0),
        (1100.0, false, 190.0),
    ];
    for (available, compact, output) in cases {
        let columns = control_columns(available, compact);
        assert!((columns.output - output).abs() < 0.01, "{available}");
        assert!((columns.target - (columns.target + columns.monitor) * 0.54).abs() < 0.01);
        assert_eq!(columns.gap, if compact { 10.0 } else { 14.0 });
    }
}

#[test]
fn target_column_shows_only_the_controls_its_mode_uses() {
    let cases: [(TargetMode, &[&str], &[&str]); 4] = [
        (
            TargetMode::Profile,
            &["TARGET", PREFERENCE_NOTE],
            &["Bass", "Tilt", "Treble"],
        ),
        (
            TargetMode::Preference,
            &["Bass", "Tilt"],
            &["Treble", PREFERENCE_NOTE],
        ),
        (
            TargetMode::Flat,
            &["TARGET"],
            &["Bass", "Tilt", "Treble", PREFERENCE_NOTE],
        ),
        (
            TargetMode::Custom,
            &["Bass", "Tilt", "Treble"],
            &[PREFERENCE_NOTE],
        ),
    ];
    for (mode, present, absent) in cases {
        let (mut state, _commands) = test_state();
        Arc::get_mut(&mut state.params)
            .expect("unique params")
            .target_mode = EnumParam::new("Target", mode);
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let theme = Theme::resolve(state.appearance);
        let texts = drawn_texts(400.0, 300.0, |ui| {
            draw_target_column(ui, &mut state, &setter, &EditorSnapshot::default(), &theme);
        });
        for expected in present {
            assert!(
                texts.iter().any(|text| text.contains(expected)),
                "{mode:?} should show {expected:?}: {texts:?}"
            );
        }
        for unexpected in absent {
            assert!(
                !texts.iter().any(|text| text.contains(unexpected)),
                "{mode:?} should not show {unexpected:?}: {texts:?}"
            );
        }
    }
}

#[test]
fn the_target_column_names_the_app_while_the_plugin_follows_it() {
    let (mut state, _commands) = test_state();
    let mut snapshot = EditorSnapshot::default();
    snapshot.status.selection.mode = ProfileMode::FollowActiveDesktop;
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    let theme = Theme::resolve(state.appearance);
    let texts = drawn_texts(400.0, 300.0, |ui| {
        draw_target_column(ui, &mut state, &setter, &snapshot, &theme);
    });
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Using the Target set in Neutrafi.")),
        "{texts:?}"
    );
}

#[test]
fn a_room_profile_offers_no_target_and_says_why() {
    let (mut state, _commands) = test_state();
    Arc::get_mut(&mut state.params)
        .expect("unique params")
        .target_mode = EnumParam::new("Target", TargetMode::Custom);
    let snapshot = EditorSnapshot {
        room: true,
        target_label: "Room".to_string(),
        ..EditorSnapshot::default()
    };
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    let theme = Theme::resolve(state.appearance);
    let texts = drawn_texts(400.0, 300.0, |ui| {
        draw_target_column(ui, &mut state, &setter, &snapshot, &theme);
    });
    let shows = |wanted: &str| texts.iter().any(|text| text.contains(wanted));
    assert!(shows("Room") && shows("holds its own Target"), "{texts:?}");
    for unexpected in ["Bass", "Tilt", "Treble", "Preference", "Custom", "Flat"] {
        assert!(!shows(unexpected), "shows {unexpected:?}: {texts:?}");
    }
}

#[test]
fn monitor_column_flags_latency_modes_that_are_not_built_yet() {
    for mode in [
        LatencyMode::ZeroLatency,
        LatencyMode::Balanced,
        LatencyMode::LinearPhase,
    ] {
        let (mut state, _commands) = test_state();
        Arc::get_mut(&mut state.params)
            .expect("unique params")
            .latency_mode = EnumParam::new("Latency", mode);
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let theme = Theme::resolve(state.appearance);
        let texts = drawn_texts(220.0, 200.0, |ui| {
            draw_monitor_column(ui, &mut state, &setter, &theme);
        });
        assert!(texts.iter().any(|text| text == "MONITOR"));
        assert!(texts.iter().any(|text| text == "LATENCY"));
        let reserved = texts
            .iter()
            .any(|text| text == "Not available yet. Zero latency is used.");
        assert_eq!(reserved, !mode.is_implemented(), "{mode:?}");
    }
}

#[test]
fn output_column_reports_the_clip_latch_and_offers_reset_only_when_clipped() {
    let cases = [(0.4, 0.2, false), (1.2, 0.1, true), (0.1, 1.5, true)];
    for (left, right, clipped) in cases {
        let (mut state, _commands) = test_state();
        state.meter.record(left, right);
        let dummy = DummyGui;
        let setter = ParamSetter::new(&dummy);
        let theme = Theme::resolve(state.appearance);
        let snapshot = EditorSnapshot::default();
        let texts = drawn_texts(240.0, 300.0, |ui| {
            draw_output_column(ui, &mut state, &setter, &snapshot, &theme, false);
        });
        assert!(texts.iter().any(|text| text == "OUTPUT TRIM"));
        assert!(texts.iter().any(|text| text == "HEADROOM"));
        assert!(texts.iter().any(|text| text == "Auto"));
        let expected_state = if clipped { "CLIP" } else { "OK" };
        assert!(texts.iter().any(|text| text == expected_state), "{texts:?}");
        assert_eq!(texts.iter().any(|text| text == "Reset"), clipped);
        assert_eq!(state.meter.is_clipped(), clipped);
    }
}

#[test]
fn meter_bars_follow_the_peaks_and_fall_back_between_frames() {
    let (mut state, _commands) = test_state();
    let theme = Theme::resolve(state.appearance);
    state.meter.record(0.5, 0.25);
    drawn_texts(60.0, 120.0, |ui| draw_meter(ui, &mut state, &theme, 100.0));
    assert_eq!((state.meter_l, state.meter_r), (0.5, 0.25));

    state.meter.record_silence();
    drawn_texts(60.0, 120.0, |ui| draw_meter(ui, &mut state, &theme, 100.0));
    assert!((state.meter_l - 0.45).abs() < 1e-6, "{}", state.meter_l);
    assert!((state.meter_r - 0.225).abs() < 1e-6, "{}", state.meter_r);
}

#[test]
fn arrow_keys_step_the_output_trim_within_its_range() {
    assert_eq!(keyed_trim(0.0, 1.0), 0.5);
    assert_eq!(keyed_trim(0.0, -1.0), -0.5);
    assert_eq!(keyed_trim(11.9, 1.0), 12.0);
    assert_eq!(keyed_trim(-23.9, -1.0), -24.0);
    assert_eq!(keyed_trim(3.0, 0.0), 3.0);
}
