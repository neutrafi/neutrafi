//! Panel: which status notices fit the window, the profile label the picker
//! shows, and the header's text in compact and full layouts.

use super::draw::drawn_texts;
use super::*;
use crate::profile::{ProfileMode, ProfileRuntimeState, ProfileSelection};

const SYSTEMWIDE_TITLE: &str = "Systemwide correction is also active";
const MISMATCH_TITLE: &str = "Sample-rate mismatch";
const ERROR_TITLE: &str = "Profile load failed";

fn snapshot_with(mutate: impl FnOnce(&mut EditorSnapshot)) -> EditorSnapshot {
    let mut snapshot = EditorSnapshot::for_sample_rate(48_000);
    snapshot.status.state = ProfileRuntimeState::Loaded;
    snapshot.result_db.fill(-1.0);
    mutate(&mut snapshot);
    snapshot
}

fn panel_texts(
    state: &mut EditorState,
    snapshot: &EditorSnapshot,
    width: f32,
    height: f32,
    compact: bool,
) -> Vec<String> {
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    let theme = Theme::resolve(state.appearance);
    drawn_texts(width, height, |ui| {
        draw_panel_contents(ui, state, &setter, snapshot, &theme, compact);
    })
}

#[test]
fn profile_label_names_the_source_the_panel_is_using() {
    let cases: [(ProfileMode, Option<&str>, Option<&str>, &str); 7] = [
        (
            ProfileMode::StoredCorrection,
            None,
            None,
            "Stored correction",
        ),
        (
            ProfileMode::FollowActiveDesktop,
            None,
            None,
            "Neutrafi not connected",
        ),
        (
            ProfileMode::FollowActiveDesktop,
            Some("Studio room"),
            Some("studio-room"),
            "Studio room",
        ),
        (ProfileMode::Fixed, None, None, "Select profile"),
        (ProfileMode::Fixed, None, Some("studio-room"), "studio-room"),
        (
            ProfileMode::Fixed,
            Some("Open-back headphones"),
            Some("headphones"),
            "Open-back headphones",
        ),
        (ProfileMode::Fixed, Some("Studio room"), None, "Studio room"),
    ];
    for (mode, name, id, expected) in cases {
        let (state, _commands) = test_state();
        let snapshot = snapshot_with(|snapshot| {
            snapshot.status.selection = ProfileSelection {
                mode,
                profile_id: id.map(str::to_string),
            };
            snapshot.status.profile_name = name.map(str::to_string);
            snapshot.status.profile_id = id.map(str::to_string);
        });
        assert_eq!(
            current_profile_label(&state, &snapshot),
            expected,
            "{mode:?} {name:?} {id:?}"
        );
    }
}

#[test]
fn notices_that_do_not_fit_the_window_are_dropped_in_priority_order() {
    // (compact, load error, rate mismatch, systemwide) -> shown notices.
    // A profile load error beats a double correction, which beats a rate
    // mismatch. Compact keeps one notice; the full layout keeps two.
    let cases = [
        (true, true, true, true, vec![ERROR_TITLE]),
        (true, false, true, true, vec![SYSTEMWIDE_TITLE]),
        (true, false, true, false, vec![MISMATCH_TITLE]),
        (true, true, false, true, vec![ERROR_TITLE]),
        // The full layout drops the rate mismatch first, then keeps error and double.
        (false, true, true, true, vec![ERROR_TITLE, SYSTEMWIDE_TITLE]),
        (
            false,
            false,
            true,
            true,
            vec![MISMATCH_TITLE, SYSTEMWIDE_TITLE],
        ),
        (false, true, true, false, vec![ERROR_TITLE, MISMATCH_TITLE]),
        (false, false, false, false, vec![]),
    ];
    for (compact, error, mismatch, systemwide, shown) in cases {
        let (mut state, _commands) = test_state();
        let snapshot = snapshot_with(|snapshot| {
            snapshot.status.state = if error {
                ProfileRuntimeState::Error
            } else {
                ProfileRuntimeState::Loaded
            };
            snapshot.status.detail = "bad correction file".to_string();
            snapshot.status.sample_rate_mismatch = mismatch;
            snapshot.status.systemwide_correction = systemwide;
        });
        let (width, height) = if compact {
            (600.0, 360.0)
        } else {
            (760.0, 480.0)
        };
        let texts = panel_texts(&mut state, &snapshot, width, height, compact);
        for title in [ERROR_TITLE, SYSTEMWIDE_TITLE, MISMATCH_TITLE] {
            assert_eq!(
                texts.iter().any(|text| text == title),
                shown.contains(&title),
                "{title} with compact={compact} error={error} mismatch={mismatch} systemwide={systemwide}: {texts:?}"
            );
        }
    }
}

#[test]
fn double_correction_notice_offers_the_disable_action_and_the_error_shows_its_detail() {
    let (mut state, _commands) = test_state();
    let snapshot = snapshot_with(|snapshot| {
        snapshot.status.systemwide_correction = true;
    });
    let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
    assert!(texts.iter().any(|text| text == "Disable systemwide"));

    let (mut state, _commands) = test_state();
    let snapshot = snapshot_with(|snapshot| {
        snapshot.status.state = ProfileRuntimeState::Error;
        snapshot.status.detail = "bad correction file".to_string();
    });
    let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
    assert!(texts.iter().any(|text| text == "bad correction file"));
}

#[test]
fn mismatch_notice_names_both_rates_in_whole_kilohertz() {
    let cases = [
        (
            Some(44_100),
            48_000,
            "Profile built at 44 kHz \u{00B7} host at 48 kHz.",
        ),
        (
            None,
            96_000,
            "Profile built at 96 kHz \u{00B7} host at 96 kHz.",
        ),
    ];
    for (designed, host, expected_start) in cases {
        let (mut state, _commands) = test_state();
        let snapshot = snapshot_with(|snapshot| {
            snapshot.sample_rate = host;
            snapshot.status.designed_sample_rate = designed;
            snapshot.status.sample_rate_mismatch = true;
        });
        let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
        assert!(
            texts.iter().any(|text| text.starts_with(expected_start)),
            "{expected_start}: {texts:?}"
        );
    }
}

#[test]
fn header_shows_the_brand_and_the_correction_state_in_full_layout() {
    let (mut state, _commands) = test_state();
    let snapshot = snapshot_with(|snapshot| {
        snapshot.status.selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        };
        snapshot.status.profile_name = Some("Studio room".to_string());
        snapshot.status.profile_id = Some("studio-room".to_string());
    });
    let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
    for expected in [
        "Neutrafi",
        "Monitor Correction",
        "Hold to bypass",
        "Studio room",
    ] {
        assert!(texts.iter().any(|text| text == expected), "{expected}");
    }
    let correction = if state.params.correction_enabled.value() {
        "Correction on"
    } else {
        "Correction off"
    };
    assert!(texts.iter().any(|text| text == correction), "{correction}");
    assert!(texts.iter().any(|text| text == "0.0 ms \u{00B7} 48.0 k"));
}

#[test]
fn header_shortens_to_the_correction_tag_in_compact_layout() {
    let (mut state, _commands) = test_state();
    let snapshot = snapshot_with(|_| {});
    let texts = panel_texts(&mut state, &snapshot, 600.0, 360.0, true);
    assert!(texts.iter().any(|text| text == "Correction"));
    assert!(texts.iter().any(|text| text == "Hold to bypass"));
    assert!(!texts.iter().any(|text| text == "Neutrafi"));
    assert!(!texts.iter().any(|text| text == "Monitor Correction"));
}

#[test]
fn follow_desktop_label_says_desktop_active_only_while_connected() {
    let (mut state, _commands) = test_state();
    state.ipc = IpcClient::for_test(IpcSnapshot {
        connected: true,
        status: None,
        last_error: None,
        disable_error: None,
    });
    let snapshot = snapshot_with(|snapshot| {
        snapshot.status.selection = ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        };
    });
    assert_eq!(current_profile_label(&state, &snapshot), "Desktop active");
}

#[test]
fn no_desktop_profile_shows_a_neutral_hint_not_a_red_error() {
    let (mut state, _commands) = test_state();
    let snapshot = snapshot_with(|snapshot| {
        snapshot.status.state = ProfileRuntimeState::NoProfile;
        snapshot.status.detail = crate::profile::NO_PROFILE_HINT.to_string();
    });
    let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
    assert!(
        texts.iter().any(|text| text == "No desktop profile"),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text == "Open Neutrafi to use its profiles."),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|text| text == ERROR_TITLE), "{texts:?}");
}

#[test]
fn a_failed_user_action_is_shown_in_the_editor() {
    let (mut state, _commands) = test_state();
    *state.action_notice.lock().expect("notice") = Some((
        "Profile not changed",
        "Could not store the profile choice".to_string(),
    ));
    let snapshot = snapshot_with(|_| {});
    let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
    assert!(
        texts.iter().any(|text| text == "Profile not changed"),
        "{texts:?}"
    );
}

#[test]
fn an_open_editor_keeps_drawing_while_the_host_is_stopped() {
    let (mut state, _commands) = test_state();
    let snapshot = snapshot_with(|_| {});
    let setter = ParamSetter::new(&DummyGui);
    let ctx = egui::Context::default();
    let mut delay = std::time::Duration::ZERO;
    // Long frames, so that every opening animation is over at the end.
    for second in 0..10 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 480.0))),
            time: Some(f64::from(second)),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| draw_panel(ui, &mut state, &setter, &snapshot));
        delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        output.drop_without_applying_deltas();
    }
    assert_eq!(delay, std::time::Duration::from_millis(250));
}

#[test]
fn a_bypass_the_host_ended_is_no_longer_held() {
    let (mut state, _commands) = test_state();
    // Latched here, then switched off with the host's own bypass button.
    state.held_bypass = true;
    state.bypass_hold.latched = true;
    let snapshot = snapshot_with(|_| {});
    let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
    assert!(!texts.iter().any(|text| text == "Bypassed"), "{texts:?}");
    assert!(!state.held_bypass);
    assert!(!state.bypass_hold.latched);
}

#[test]
fn a_switched_off_plugin_does_not_say_that_correction_is_active() {
    let (mut state, _commands) = test_state();
    Arc::get_mut(&mut state.params)
        .expect("unique params")
        .correction_enabled = nice_plug::prelude::BoolParam::new("Correction enabled", false);
    let snapshot = snapshot_with(|_| {});
    let texts = panel_texts(&mut state, &snapshot, 600.0, 360.0, true);
    assert!(
        texts.iter().any(|text| text == "Correction off"),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|text| text.contains("Correction active")));
}

#[test]
fn double_correction_warns_only_while_the_plugin_changes_the_sound() {
    use nice_plug::prelude::BoolParam;

    let warns = |correction: bool, bypass: bool, result_db: f32| {
        let (mut state, _commands) = test_state();
        let params = Arc::get_mut(&mut state.params).expect("unique params");
        params.correction_enabled = BoolParam::new("Correction enabled", correction);
        params.bypass = BoolParam::new("Bypass", bypass);
        let snapshot = snapshot_with(|snapshot| {
            snapshot.status.systemwide_correction = true;
            snapshot.result_db.fill(result_db);
        });
        panel_texts(&mut state, &snapshot, 760.0, 480.0, false)
            .iter()
            .any(|text| text == SYSTEMWIDE_TITLE)
    };
    assert!(warns(true, false, -3.0));
    assert!(!warns(false, false, -3.0), "the plugin's switch is off");
    assert!(!warns(true, true, -3.0), "the plugin is bypassed");
    assert!(!warns(true, false, 0.0), "a new plugin plays nothing yet");
}

#[test]
fn a_refused_disable_says_so() {
    let (mut state, _commands) = test_state();
    state.ipc = IpcClient::for_test(IpcSnapshot {
        connected: true,
        status: Some(IpcStatus {
            systemwide_correction_active: true,
            active_profile_id: None,
        }),
        last_error: None,
        disable_error: Some("the audio engine is busy".to_string()),
    });
    let snapshot = snapshot_with(|_| {});
    let texts = panel_texts(&mut state, &snapshot, 760.0, 480.0, false);
    assert!(
        texts
            .iter()
            .any(|text| text.contains("the audio engine is busy")),
        "{texts:?}"
    );
}
