use super::*;
use nf_eq::{FilterKind, ParametricBand};

fn error_pair(error: &CommandError) -> (String, String) {
    let value = serde_json::to_value(error).expect("serialize");
    (
        value["code"].as_str().expect("code").to_string(),
        value["message"].as_str().expect("message").to_string(),
    )
}

fn with_eq(eq: GlobalEq) -> OutputSound {
    OutputSound {
        eq,
        ..OutputSound::default()
    }
}

#[test]
fn offload_returns_the_task_value_and_maps_its_error() {
    let value = tauri::async_runtime::block_on(offload(|| Ok::<_, CommandError>(7_u32)));
    assert_eq!(value.expect("value"), 7);

    let failed = tauri::async_runtime::block_on(offload(|| {
        Err::<u32, _>(CommandError::new("io", "disk gone"))
    }));
    let (code, message) = error_pair(&failed.expect_err("error"));
    assert_eq!((code.as_str(), message.as_str()), ("io", "disk gone"));
}

#[test]
fn the_tray_follows_an_eq_that_begins_or_ends_and_no_drag() {
    let mut control = CorrectionControl::default();
    control.switch(true).expect("on");
    let band = |gain_db| {
        let mut eq = GlobalEq::default();
        eq.parametric.bands = vec![ParametricBand {
            gain_db,
            ..ParametricBand::default()
        }];
        eq
    };
    let mut set = |eq| names_another_sound(&mut control, |control| control.set_eq(eq));
    assert!(set(band(3.0)), "Nothing to change becomes EQ only");
    assert!(!set(band(3.5)), "a drag");
    assert!(set(GlobalEq::default()), "a reset");
}

#[test]
fn ui_state_refuses_settings_outside_the_documented_limits() {
    let bad_preamp = GlobalEq {
        preamp_db: f32::NAN,
        ..GlobalEq::default()
    };
    let mut bad_band = GlobalEq::default();
    bad_band.parametric.bands.push(ParametricBand {
        frequency_hz: 30_000.0,
        ..ParametricBand::default()
    });
    for settings in [bad_preamp, bad_band] {
        let error = ui_state(String::new(), with_eq(settings), 0.0).expect_err("refused");
        let (code, _) = error_pair(&error);
        assert_eq!(code, "eq.invalid");
    }
}

#[test]
fn ui_state_reports_bands_and_a_response_curve_for_the_settings() {
    let mut settings = GlobalEq::default();
    settings.parametric.bands.push(ParametricBand {
        kind: FilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: 6.0,
        q: 1.0,
        ..ParametricBand::default()
    });
    let state = ui_state(String::new(), with_eq(settings), -6.0).expect("ui state");
    assert_eq!(state.band_count, 1);
    assert_eq!(state.graphic_band_count, GRAPHIC_BAND_COUNT);
    assert_eq!(state.sample_rate, SAMPLE_RATE);
    assert_eq!(state.response.len(), RESPONSE_POINTS);
    assert_eq!(state.suggested_preamp_db, -6.0);
    assert!(state.stage_count >= 1);
    let peak = state
        .response
        .iter()
        .min_by(|a, b| (a.hz - 1_000.0).abs().total_cmp(&(b.hz - 1_000.0).abs()))
        .expect("points");
    assert!(
        (peak.db - 6.0).abs() < 0.5,
        "response at {} Hz was {} dB",
        peak.hz,
        peak.db
    );
    let far = state
        .response
        .iter()
        .min_by(|a, b| (a.hz - 20.0).abs().total_cmp(&(b.hz - 20.0).abs()))
        .expect("points");
    assert!(far.db.abs() < 0.5, "far response was {} dB", far.db);
}

#[test]
fn ui_state_gives_each_side_its_own_curve_when_they_differ() {
    let band = |channel, gain_db| ParametricBand {
        gain_db,
        channel,
        ..ParametricBand::default()
    };
    let mut settings = GlobalEq::default();
    settings.parametric.bands = vec![band(nf_eq::Channel::Both, 6.0)];
    let state = ui_state(String::new(), with_eq(settings.clone()), 0.0).expect("ui state");
    assert!(state.response_right.is_none(), "one curve for both sides");

    settings.parametric.bands = vec![
        band(nf_eq::Channel::Left, 6.0),
        band(nf_eq::Channel::Right, -3.0),
    ];
    let state = ui_state(String::new(), with_eq(settings), 0.0).expect("ui state");
    let at_1_khz = |points: &[ResponsePoint]| {
        points
            .iter()
            .min_by(|a, b| (a.hz - 1_000.0).abs().total_cmp(&(b.hz - 1_000.0).abs()))
            .expect("points")
            .db
    };
    let right = state.response_right.expect("two curves");
    assert!((at_1_khz(&state.response) - 6.0).abs() < 0.1);
    assert!((at_1_khz(&right) + 3.0).abs() < 0.1);
}
