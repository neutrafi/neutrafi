use super::*;
use proptest::prelude::*;

fn params(bass: f64, tilt: f64, treble: f64) -> TargetParams {
    TargetParams {
        bass_db: bass,
        tilt_db_at_20k: tilt,
        treble_db: treble,
    }
}

#[test]
fn default_curve_is_zero_at_one_khz_and_has_the_documented_shape() {
    let p = TargetParams::default();
    assert!(response_db(&p, REFERENCE_HZ).abs() < 1e-9);
    let bass = response_db(&p, 20.0);
    assert!(
        (bass - 6.0).abs() < 0.5,
        "default 20 Hz response {bass} should be the +6 dB bass shelf"
    );
    let presence = response_db(&p, 3_000.0);
    let without_ear = response_db_with_shape(&p, &TargetShape { ear_gain_db: 0.0 }, 3_000.0);
    assert!(
        presence - without_ear > 3.0,
        "ear-gain contribution at 3 kHz: {presence} vs {without_ear}"
    );
    let high = response_db(&p, 20_000.0);
    assert!(
        (-7.0..=-5.5).contains(&high),
        "default 20 kHz response {high}"
    );
}

#[test]
fn tilt_does_not_lift_the_bass() {
    // Below 500 Hz the tilt must be inaudible: only the bass shelf and the
    // (rolled-off) ear-gain bell may contribute there. Compare the same
    // parameters with the tilt off so every other stage cancels out.
    for frequency in [20.0, 50.0, 100.0, 200.0, 400.0, 499.0] {
        for tilt in [MIN_TILT_DB, -6.0, MAX_TILT_DB] {
            let with = response_db(&params(0.0, tilt, 0.0), frequency);
            let without = response_db(&params(0.0, 0.0, 0.0), frequency);
            assert!(
                (with - without).abs() < 0.3,
                "tilt {tilt} changed {frequency} Hz by {} dB",
                with - without
            );
        }
    }
}

#[test]
fn tilt_fades_in_above_one_khz() {
    let no_ear = TargetShape { ear_gain_db: 0.0 };
    let tilted = params(0.0, -6.0, 0.0);
    let flat = params(0.0, 0.0, 0.0);
    for frequency in [REFERENCE_HZ, 1_200.0, 2_000.0, 3_000.0] {
        let with = response_db_with_shape(&tilted, &no_ear, frequency);
        let without = response_db_with_shape(&flat, &no_ear, frequency);
        assert!(
            without.abs() < 1e-9,
            "the untilted reference should be flat at {frequency} Hz, got {without}"
        );
        assert!(
            with <= 1e-9,
            "the tilt should only attenuate above 1 kHz, got {with} at {frequency} Hz"
        );
    }
    let high = response_db_with_shape(&tilted, &no_ear, TILT_REFERENCE_HZ);
    assert!((high + 6.0).abs() < 0.01, "full tilt at 20 kHz, got {high}");
}

#[test]
fn every_preset_is_zero_at_one_khz() {
    for preset in [
        TargetPreset::Preference,
        TargetPreset::Flat,
        TargetPreset::GentleTilt,
        TargetPreset::BassForward,
    ] {
        let value = preset.response_db(REFERENCE_HZ);
        assert!(value.abs() < 1e-9, "{preset:?} 1 kHz response {value}");
    }
}

#[test]
fn flat_preset_is_literally_flat() {
    for frequency in [20.0, 100.0, 1_000.0, 3_000.0, 10_000.0, 20_000.0] {
        let value = TargetPreset::Flat.response_db(frequency);
        assert!(value.abs() < 1e-9, "flat {frequency} Hz response {value}");
    }
}

#[test]
fn tilt_stage_hits_its_20k_parameter() {
    for tilt in [MIN_TILT_DB, -9.0, -6.0, -3.0, 0.0, 3.0, MAX_TILT_DB] {
        let p = params(0.0, tilt, 0.0);
        let shape = TargetShape { ear_gain_db: 0.0 };
        let value = response_db_with_shape(&p, &shape, TILT_REFERENCE_HZ);
        assert!(
            (value - tilt).abs() < 0.01,
            "tilt {tilt} produced {value} at 20 kHz"
        );
    }
}

#[test]
fn ear_gain_magnitude_is_configurable() {
    let p = TargetParams {
        bass_db: 0.0,
        tilt_db_at_20k: 0.0,
        treble_db: 0.0,
    };
    let off = response_db_with_shape(&p, &TargetShape { ear_gain_db: 0.0 }, 3_000.0);
    let default = response_db_with_shape(&p, &TargetShape::default(), 3_000.0);
    let hot = response_db_with_shape(&p, &TargetShape { ear_gain_db: 8.0 }, 3_000.0);
    assert!(off.abs() < 1e-9);
    assert!(default > off + 3.0);
    assert!(hot > default + 3.0);
}

#[test]
fn headphone_reference_has_the_resonances_of_the_ear() {
    assert!(headphone_reference_db(REFERENCE_HZ).abs() < 1e-9);
    // The ear alone: the reference without its bass and tilt.
    let taste = params(6.0, -3.0, 0.0);
    let ear = |hz| {
        headphone_reference_db(hz)
            - response_db_with_shape(&taste, &TargetShape { ear_gain_db: 0.0 }, hz)
    };
    for (hz, expected) in [
        (100.0, -3.6),
        (500.0, -2.1),
        (2_000.0, 6.9),
        (3_000.0, 11.8),
        (8_000.0, 5.0),
        (16_000.0, -3.0),
    ] {
        assert!((ear(hz) - expected).abs() < 0.2, "{hz} Hz: {}", ear(hz));
    }
    assert_eq!(headphone_reference_db(f64::NAN), 0.0);
    assert_eq!(
        headphone_reference_db(24_000.0),
        headphone_reference_db(20_000.0)
    );
}

#[test]
fn sample_preserves_length_and_order() {
    let points = [20.0, 100.0, 1_000.0, 20_000.0];
    let values = sample(&TargetParams::default(), &points);
    assert_eq!(values.len(), points.len());
    assert!(values[1] > values[2]);
    assert!(values[2] > values[3]);
    assert!(values.iter().all(|value| value.is_finite()));
}

#[test]
fn slider_ranges_are_enforced() {
    TargetParams::default().validate().unwrap();
    params(MIN_BASS_DB, MIN_TILT_DB, MIN_TREBLE_DB)
        .validate()
        .unwrap();
    params(MAX_BASS_DB, MAX_TILT_DB, MAX_TREBLE_DB)
        .validate()
        .unwrap();

    assert!(params(MAX_BASS_DB + 0.1, 0.0, 0.0).validate().is_err());
    assert!(params(MIN_BASS_DB - 0.1, 0.0, 0.0).validate().is_err());
    assert!(params(0.0, MAX_TILT_DB + 0.1, 0.0).validate().is_err());
    assert!(params(0.0, MIN_TILT_DB - 0.1, 0.0).validate().is_err());
    assert!(params(0.0, 0.0, MAX_TREBLE_DB + 0.1).validate().is_err());
    assert!(params(0.0, 0.0, MIN_TREBLE_DB - 0.1).validate().is_err());
    assert!(params(f64::NAN, 0.0, 0.0).validate().is_err());
    assert!(params(0.0, f64::INFINITY, 0.0).validate().is_err());
}

#[test]
fn clamped_params_stay_in_range_and_non_finite_becomes_zero() {
    let clamped = params(99.0, -99.0, f64::NAN).clamped();
    assert_eq!(clamped.bass_db, MAX_BASS_DB);
    assert_eq!(clamped.tilt_db_at_20k, MIN_TILT_DB);
    assert_eq!(clamped.treble_db, 0.0);
    clamped.validate().unwrap();
}

#[test]
fn non_finite_frequency_is_safe() {
    assert_eq!(response_db(&TargetParams::default(), f64::NAN), 0.0);
    assert_eq!(response_db(&TargetParams::default(), f64::INFINITY), 0.0);
}

#[test]
fn presets_are_labelled_and_distinct() {
    assert_eq!(TargetPreset::default(), TargetPreset::Preference);
    assert_eq!(TargetPreset::Preference.label(), "Preference");
    assert!(
        TargetPreset::BassForward.response_db(20.0) > TargetPreset::GentleTilt.response_db(20.0)
    );
    assert!(
        TargetPreset::GentleTilt.response_db(20_000.0)
            > TargetPreset::Preference.response_db(20_000.0)
    );
}

proptest! {
    #[test]
    fn curve_is_zero_at_the_reference_for_any_slider_position(
        bass in -6.0f64..12.0,
        tilt in -12.0f64..6.0,
        treble in -6.0f64..6.0,
    ) {
        let value = response_db(&params(bass, tilt, treble), REFERENCE_HZ);
        prop_assert!(value.abs() < 1e-9, "1 kHz response {value}");
    }

    #[test]
    fn bass_shelf_is_monotonic(
        bass_a in -6.0f64..12.0,
        bass_b in -6.0f64..12.0,
        tilt in -12.0f64..6.0,
        treble in -6.0f64..6.0,
    ) {
        let (low, high) = if bass_a <= bass_b { (bass_a, bass_b) } else { (bass_b, bass_a) };
        let a = response_db(&params(low, tilt, treble), 20.0);
        let b = response_db(&params(high, tilt, treble), 20.0);
        prop_assert!(b >= a - 1e-9, "bass {low}->{high}: {a} then {b}");
    }

    #[test]
    fn tilt_shelf_is_monotonic(
        tilt_a in -12.0f64..6.0,
        tilt_b in -12.0f64..6.0,
        bass in -6.0f64..12.0,
        treble in -6.0f64..6.0,
    ) {
        let (low, high) = if tilt_a <= tilt_b { (tilt_a, tilt_b) } else { (tilt_b, tilt_a) };
        let a = response_db(&params(bass, low, treble), 20_000.0);
        let b = response_db(&params(bass, high, treble), 20_000.0);
        prop_assert!(b >= a - 1e-9, "tilt {low}->{high}: {a} then {b}");
    }

    #[test]
    fn treble_shelf_is_monotonic(
        treble_a in -6.0f64..6.0,
        treble_b in -6.0f64..6.0,
        bass in -6.0f64..12.0,
        tilt in -12.0f64..6.0,
    ) {
        let (low, high) = if treble_a <= treble_b { (treble_a, treble_b) } else { (treble_b, treble_a) };
        let a = response_db(&params(bass, tilt, low), 20_000.0);
        let b = response_db(&params(bass, tilt, high), 20_000.0);
        prop_assert!(b >= a - 1e-9, "treble {low}->{high}: {a} then {b}");
    }

    #[test]
    fn response_is_finite_across_the_band(
        bass in -6.0f64..12.0,
        tilt in -12.0f64..6.0,
        treble in -6.0f64..6.0,
        frequency in 1.0f64..20_000.0,
    ) {
        let value = response_db(&params(bass, tilt, treble), frequency);
        prop_assert!(value.is_finite());
        prop_assert!(value.abs() < 30.0, "implausible response {value}");
    }
}
