//! What a stored correction plays when parts of it are switched off, and with a
//! target on top.

use super::*;

/// The stored correction `eq` as the plugin plays it at `frequency_hz`, in dB.
fn stored_response_db(eq: &GlobalEq, target: TargetSettings, frequency_hz: f32) -> f32 {
    let json = serde_json::to_string(eq).expect("stored correction");
    let banks = ProfileRuntime::new(ProfileSelection::default())
        .refresh_with_target(48_000, &json, None, target)
        .expect("valid stored correction");
    banks.eq.response_db(frequency_hz)
}

/// The target as the desktop's EQ plays it at `frequency_hz`, in dB.
fn desktop_target_db(target: TargetSettings, frequency_hz: f32) -> f32 {
    let filters = target.resolved(None).expect("a target").filters();
    nf_eq::EqEngine::with_target(48_000, 2, GlobalEq::default(), filters.to_vec())
        .expect("valid target")
        .channel_response_db(0, frequency_hz)
}

#[test]
fn switched_off_parts_of_a_stored_correction_stay_silent() {
    let mut eq = GlobalEq::default();
    eq.graphic.enabled = false;
    eq.graphic.bands_db[5] = 6.0;
    eq.parametric.enabled = false;
    eq.parametric.bands.push(ParametricBand {
        gain_db: 6.0,
        ..parametric_band()
    });

    let played = stored_response_db(&eq, TargetSettings::default(), 1_000.0);
    assert!(played.abs() < 0.01, "switched-off bands play {played} dB");
}

#[test]
fn a_target_plays_over_a_stored_correction_that_is_switched_off() {
    let mut eq = GlobalEq {
        enabled: false,
        preamp_db: -9.0,
        ..GlobalEq::default()
    };
    eq.graphic.bands_db[5] = 6.0;
    let target = TargetSettings {
        mode: TargetMode::Preference,
        ..TargetSettings::default()
    };

    let wanted = desktop_target_db(target, 62.0);
    let played = stored_response_db(&eq, target, 62.0);
    assert!(
        (played - wanted).abs() < 0.01,
        "the target plays {wanted} dB at 62 Hz on the desktop and {played} dB here"
    );
}

#[test]
fn a_target_plays_as_it_does_on_the_desktop() {
    for (mode, bass_db, tilt_db_at_20k, treble_db) in [
        (TargetMode::Preference, 6.0, -6.0, 0.0),
        (TargetMode::Preference, 9.0, 0.0, 0.0),
        (TargetMode::Custom, 0.0, -9.0, 4.0),
    ] {
        let target = TargetSettings {
            mode,
            bass_db,
            tilt_db_at_20k,
            treble_db,
        };
        for step in 0..=60 {
            let frequency_hz = 20.0 * 1_000.0_f32.powf(step as f32 / 60.0);
            let wanted = desktop_target_db(target, frequency_hz);
            let played = stored_response_db(&GlobalEq::default(), target, frequency_hz);
            assert!(
                (played - wanted).abs() < 0.01,
                "{target:?}: {frequency_hz} Hz plays {wanted} dB on the desktop and {played} dB here"
            );
        }
    }
}

#[test]
fn a_boost_that_headroom_already_cancels_is_not_offered_again() {
    let mut eq = GlobalEq::default();
    eq.parametric.bands.push(ParametricBand {
        gain_db: 6.0,
        ..parametric_band()
    });
    let json = serde_json::to_string(&eq).expect("stored correction");
    let mut runtime = ProfileRuntime::new(ProfileSelection::default());
    let banks = runtime
        .refresh(48_000, &json, None)
        .expect("valid stored correction");
    assert!(banks.applied_headroom().active_db < -5.9);

    let snapshot = runtime.editor_snapshot(48_000, Vec::new(), TargetSettings::default());
    assert!(
        snapshot.max_boost_db < 0.1,
        "Auto would cut {} dB that automatic headroom already cut",
        snapshot.max_boost_db
    );
}
