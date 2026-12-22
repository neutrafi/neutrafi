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

#[test]
fn a_target_plays_at_its_own_level() {
    for (bass_db, tilt_db_at_20k) in [(6.0, -6.0), (9.0, 0.0), (0.0, -9.0)] {
        let target = TargetSettings {
            mode: TargetMode::Preference,
            bass_db,
            tilt_db_at_20k,
            ..TargetSettings::default()
        };
        for frequency_hz in GRAPHIC_FREQUENCIES_HZ {
            let wanted = target.response_db(None, f64::from(frequency_hz)) as f32;
            let played = stored_response_db(&GlobalEq::default(), target, frequency_hz);
            assert!(
                (played - wanted).abs() < 0.1,
                "bass {bass_db}, tilt {tilt_db_at_20k}: {frequency_hz} Hz should play {wanted} dB, played {played} dB"
            );
        }
    }
}
