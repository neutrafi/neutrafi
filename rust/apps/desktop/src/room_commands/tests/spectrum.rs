use super::*;
use nf_room::magnitude_spectrum;

fn point(hz: f64, db: f64) -> RoomPoint {
    RoomPoint { hz, db }
}

/// `count` log-spaced points from 20 Hz to 20 kHz with the given level in dB.
fn log_grid(count: usize, level: impl Fn(usize) -> f64) -> Vec<RoomPoint> {
    (0..count)
        .map(|index| {
            let hz = 20.0 * 1_000f64.powf(index as f64 / (count - 1) as f64);
            point(hz, level(index))
        })
        .collect()
}

#[test]
fn smoothed_spectrum_of_an_impulse_is_flat_and_covers_the_audio_band() {
    let mut impulse = vec![0.0; 4_096];
    impulse[0] = 1.0;
    let spectrum = magnitude_spectrum(&impulse, 48_000).expect("spectrum");
    let curve = smoothed_spectrum(&spectrum).expect("curve");
    assert_eq!(curve.len(), MAGNITUDE_POINTS);
    assert!(curve.first().unwrap().hz <= 20.5);
    assert!(curve.last().unwrap().hz >= 19_500.0);
    assert!(curve.windows(2).all(|pair| pair[1].hz > pair[0].hz));
    for point in &curve {
        assert!(point.db.is_finite());
        assert!(point.db.abs() < 0.5, "{} Hz at {} dB", point.hz, point.db);
    }
}

/// Half a second of a decaying, noise-like room response after a direct sound.
fn reverberant_ir(seed: u64) -> Vec<f64> {
    let mut state = seed;
    (0..24_000)
        .map(|index| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let noise = (state >> 33) as f64 / f64::from(1u32 << 30) - 1.0;
            let direct = if index == 480 { 1.0 } else { 0.0 };
            direct + 0.03 * noise * (-6.9 * index as f64 / 19_200.0).exp()
        })
        .collect()
}

/// Mean power of `ir` over the 1/6 octave around `hz`, from the defining DFT
/// sum at many closely spaced frequencies.
fn true_band_db(ir: &[f64], hz: f64) -> f64 {
    let (low, high) = (hz * 2f64.powf(-1.0 / 12.0), hz * 2f64.powf(1.0 / 12.0));
    let steps = (((high - low) / 2.0).ceil() as usize).max(16);
    let power: f64 = (0..steps)
        .map(|step| {
            let frequency = low + (high - low) * (step as f64 + 0.5) / steps as f64;
            let (sin, cos) = (std::f64::consts::TAU * frequency / 48_000.0).sin_cos();
            let (mut re, mut im) = (0.0, 0.0);
            for sample in ir.iter().rev() {
                (re, im) = (re * cos - im * sin + sample, re * sin + im * cos);
            }
            re * re + im * im
        })
        .sum();
    10.0 * (power / steps as f64).log10()
}

#[test]
fn the_smoothed_curve_is_the_sixth_octave_average_of_a_reverberant_room() {
    for seed in [1, 2, 3] {
        let ir = reverberant_ir(seed);
        let spectrum = magnitude_spectrum(&ir, 48_000).expect("spectrum");
        let curve = smoothed_spectrum(&spectrum).expect("curve");
        let reference =
            nf_room::reference_level_db(|hz| Some(true_band_db(&ir, hz))).expect("reference");
        for index in [12, 40, 70, 95, 110, 125, 140, 155, 170, 180] {
            let point = curve[index];
            let want = true_band_db(&ir, point.hz) - reference;
            assert!(
                (point.db - want).abs() < 0.3,
                "seed {seed}, {:.0} Hz: {:.2} dB, the room has {want:.2} dB",
                point.hz,
                point.db
            );
        }
    }
}

#[test]
fn interpolation_is_linear_in_log_frequency_and_refuses_outside_the_span() {
    let curve = vec![
        point(100.0, 0.0),
        point(1_000.0, 10.0),
        point(10_000.0, 0.0),
    ];
    let cases = [
        (100.0, Some(0.0)),
        (1_000.0, Some(10.0)),
        (10_000.0, Some(0.0)),
        (100.0 * 10f64.sqrt(), Some(5.0)),
        (5_000.0, Some(10.0 - 10.0 * 5f64.log10())),
        (50.0, None),
        (20_000.0, None),
        (0.0, None),
        (-100.0, None),
        (f64::NAN, None),
        (f64::INFINITY, None),
    ];
    for (hz, want) in cases {
        let got = interpolate_curve(&curve, hz);
        match (got, want) {
            (Some(got), Some(want)) => {
                assert!((got - want).abs() < 1e-9, "{hz} Hz: {got} != {want}");
            }
            (None, None) => {}
            other => panic!("{hz} Hz: got {other:?}"),
        }
    }
}

#[test]
fn interpolation_needs_at_least_two_points() {
    assert_eq!(interpolate_curve(&[], 100.0), None);
    assert_eq!(interpolate_curve(&[point(100.0, 3.0)], 100.0), None);
}

#[test]
fn zero_db_is_the_mean_level_from_500_hz_to_2_khz() {
    // A straight tilt keeps 0 dB at 1 kHz, the middle of the band.
    let mut tilt = vec![
        point(100.0, 3.0),
        point(1_000.0, 0.0),
        point(10_000.0, -3.0),
    ];
    normalize_curve(&mut tilt).expect("normalized");
    for (point, want) in tilt.iter().zip([3.0, 0.0, -3.0]) {
        assert!((point.db - want).abs() < 1e-9);
    }
    // A narrow dip at 1 kHz does not lift the rest of the curve by its depth.
    let dip = |hz: f64| -10.0 * (-(hz / 1_000.0).log2().powi(2) / 0.005).exp();
    let mut curve: Vec<RoomPoint> = nf_room::log_frequencies(20.0, 20_000.0, 960)
        .into_iter()
        .map(|hz| point(hz, 5.0 + dip(hz)))
        .collect();
    normalize_curve(&mut curve).expect("normalized");
    assert!((0.0..1.0).contains(&curve[0].db), "{} dB", curve[0].db);
    let settled = curve.clone();
    normalize_curve(&mut curve).expect("again");
    assert_eq!(curve, settled);
}

#[test]
fn normalize_curve_refuses_a_reference_the_curve_does_not_cover() {
    for original in [
        vec![point(100.0, 1.0), point(900.0, 2.0)],
        vec![point(1_100.0, 1.0), point(9_000.0, 2.0)],
    ] {
        let mut curve = original.clone();
        let error = normalize_curve(&mut curve).expect_err("refused");
        let value = serde_json::to_value(&error).expect("serialize");
        assert_eq!(value["code"], "room.import.analysis");
        assert_eq!(
            value["message"],
            "response does not cover the 1000 Hz reference"
        );
        assert_eq!(curve, original, "curve must not change on refusal");
    }
}

#[test]
fn a_flat_curve_has_no_modes() {
    assert!(detect_modes(&log_grid(MAGNITUDE_POINTS, |_| 0.0)).is_empty());
}

#[test]
fn a_clear_low_peak_is_reported_with_its_prominence() {
    let curve = log_grid(
        MAGNITUDE_POINTS,
        |index| if index == 40 { 6.0 } else { 0.0 },
    );
    let peak_hz = curve[40].hz;
    let modes = detect_modes(&curve);
    assert_eq!(modes.len(), 1);
    assert!((modes[0].hz - peak_hz).abs() < 1e-9);
    assert!((modes[0].gain_db - 6.0).abs() < 1e-9);
    assert!((0.5..=12.0).contains(&modes[0].q), "q {}", modes[0].q);
}

#[test]
fn peaks_below_1_5_db_prominence_or_above_300_hz_are_not_modes() {
    let shallow = log_grid(
        MAGNITUDE_POINTS,
        |index| if index == 40 { 1.4 } else { 0.0 },
    );
    assert!(detect_modes(&shallow).is_empty());

    let high = log_grid(
        MAGNITUDE_POINTS,
        |index| if index == 120 { 9.0 } else { 0.0 },
    );
    assert!(high[120].hz > 300.0);
    assert!(detect_modes(&high).is_empty());
}

#[test]
fn modes_are_sorted_by_gain_and_capped_at_six() {
    let curve = log_grid(MAGNITUDE_POINTS, |index| {
        if index % 8 == 0 && (8..=72).contains(&index) {
            2.0 + index as f64 * 0.1
        } else {
            0.0
        }
    });
    let modes = detect_modes(&curve);
    assert_eq!(modes.len(), 6);
    assert!(modes
        .windows(2)
        .all(|pair| pair[0].gain_db >= pair[1].gain_db));
    assert!(
        (modes[0].gain_db - 9.2).abs() < 1e-9,
        "strongest is index 72"
    );
}

#[test]
fn curves_shorter_than_the_shoulder_window_have_no_modes() {
    let short = vec![point(50.0, 0.0), point(60.0, 9.0), point(70.0, 0.0)];
    assert!(detect_modes(&short).is_empty());
    assert!(detect_modes(&[]).is_empty());
}
