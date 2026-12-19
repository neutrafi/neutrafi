//! Target curves through the public API: custom-curve limits and sampling,
//! the room target's validation messages, the preset and shape labels and
//! validation, the tilt solver, and the QA windows and adaptive-slope fit.

use nf_target::curve_file::{parse_curve_text, CurveFileError, CurvePoint, CustomCurve};
use nf_target::room::{fit_adaptive_slope, qa_window_db, QaWindow, RoomTarget};
use nf_target::{
    response_db, response_db_with_shape, sample, sample_with_shape, TargetError, TargetParams,
    TargetPreset, TargetShape,
};

fn point(hz: f64, db: f64) -> CurvePoint {
    CurvePoint { hz, db }
}

fn curve_points(count: usize) -> Vec<CurvePoint> {
    (0..count)
        .map(|index| point(20.0 + index as f64, 0.0))
        .collect()
}

#[test]
fn custom_curve_refuses_too_few_or_too_many_points() {
    assert_eq!(
        CustomCurve::new(vec![point(100.0, 0.0)]),
        Err(CurveFileError::TooFewPoints(1))
    );
    assert_eq!(
        CustomCurve::new(curve_points(513)),
        Err(CurveFileError::TooManyPoints(513))
    );
    assert!(CustomCurve::new(curve_points(512)).is_ok());
}

#[test]
fn stored_curves_are_validated_without_being_renormalised() {
    let empty = CustomCurve { points: Vec::new() };
    assert_eq!(empty.validate(), Err(CurveFileError::TooFewPoints(0)));

    let long = CustomCurve {
        points: curve_points(513),
    };
    assert_eq!(long.validate(), Err(CurveFileError::TooManyPoints(513)));

    let descending = CustomCurve {
        points: vec![point(1_000.0, 0.0), point(500.0, 1.0)],
    };
    assert_eq!(
        descending.validate(),
        Err(CurveFileError::DuplicateFrequency(500.0))
    );
}

#[test]
fn an_empty_curve_responds_flat() {
    let empty = CustomCurve { points: Vec::new() };
    assert_eq!(empty.response_db(1_000.0), 0.0);
}

#[test]
fn curve_points_outside_the_supported_range_are_rejected() {
    let cases = [
        point(9.0, 0.0),
        point(24_001.0, 0.0),
        point(1_000.0, 30.5),
        point(1_000.0, f64::NAN),
        point(f64::INFINITY, 0.0),
    ];
    for bad in cases {
        let result = CustomCurve::new(vec![bad, point(2_000.0, 0.0)]);
        assert!(
            matches!(result, Err(CurveFileError::OutOfRange { .. })),
            "{bad:?}: {result:?}"
        );
    }
    // The range limits themselves are accepted.
    assert!(CustomCurve::new(vec![point(10.0, -30.0), point(24_000.0, -30.0)]).is_ok());
    // Normalising to 0 dB at 1 kHz can push a valid point out of range again.
    let shifted = CustomCurve::new(vec![point(100.0, 30.0), point(1_000.0, -30.0)]);
    assert!(
        matches!(shifted, Err(CurveFileError::OutOfRange { hz, .. }) if hz == 100.0),
        "{shifted:?}"
    );
}

#[test]
fn custom_curve_normalises_to_zero_at_one_khz_and_interpolates() {
    let curve = CustomCurve::new(vec![
        point(100.0, 4.0),
        point(1_000.0, 2.0),
        point(10_000.0, -2.0),
    ])
    .expect("curve");
    // 1 kHz was 2 dB, so the whole curve is shifted down by 2 dB.
    assert!(curve.response_db(1_000.0).abs() < 1e-12);
    assert!((curve.points[0].db - 2.0).abs() < 1e-12);
    // Log-midpoint of 1 kHz and 10 kHz sits halfway between 0 and -4 dB.
    assert!((curve.response_db(3_162.277_660_168_379_5) + 2.0).abs() < 1e-9);
    // Beyond either end the curve is flat at the end value.
    assert_eq!(curve.response_db(5.0), curve.points[0].db);
    assert_eq!(curve.response_db(20_000.0), curve.points[2].db);
}

#[test]
fn text_import_skips_comments_and_refuses_bad_rows() {
    let text = "\u{feff}# REW export\n\n20 0\n1000 0\n20000 0\n";
    let curve = parse_curve_text(text).expect("curve text");
    assert_eq!(curve.points.len(), 3);

    let error = parse_curve_text("20 0\nnot a pair\n").expect_err("bad row");
    assert!(
        matches!(error, CurveFileError::Line { line: 2, .. }),
        "{error:?}"
    );

    let mut text = String::new();
    for index in 0..=512 {
        text.push_str(&format!("{} 0\n", 20 + index));
    }
    assert_eq!(
        parse_curve_text(&text),
        Err(CurveFileError::TooManyPoints(513))
    );
}

#[test]
fn rew_text_round_trips_through_the_parser() {
    let curve = CustomCurve::new(vec![
        point(50.0, -1.0),
        point(1_000.0, 0.0),
        point(8_000.0, 2.5),
    ])
    .expect("curve");
    let text = curve.to_rew_text();
    let back = parse_curve_text(&text).expect("round trip");
    assert_eq!(back.points.len(), curve.points.len());
    for (a, b) in back.points.iter().zip(&curve.points) {
        assert!((a.hz - b.hz).abs() < 1e-6);
        assert!((a.db - b.db).abs() < 1e-6);
    }
}

#[test]
fn preset_and_shape_labels_and_shape_validation() {
    let labels = [
        (TargetPreset::Preference, "Preference"),
        (TargetPreset::Flat, "Flat"),
        (TargetPreset::GentleTilt, "Gentle tilt"),
        (TargetPreset::BassForward, "Bass-forward"),
    ];
    for (preset, label) in labels {
        assert_eq!(preset.label(), label);
    }
    assert_eq!(TargetPreset::default(), TargetPreset::Preference);

    assert!(TargetShape { ear_gain_db: 0.0 }.validate().is_ok());
    assert!(TargetShape { ear_gain_db: 12.0 }.validate().is_ok());
    for bad in [-0.5, 12.5, f64::NAN] {
        assert!(
            TargetShape { ear_gain_db: bad }.validate().is_err(),
            "ear gain {bad}"
        );
    }
    assert_eq!(
        TargetShape { ear_gain_db: 40.0 }.clamped().ear_gain_db,
        12.0
    );
    assert_eq!(TargetShape { ear_gain_db: -3.0 }.clamped().ear_gain_db, 0.0);
    assert_eq!(
        TargetShape {
            ear_gain_db: f64::NAN
        }
        .clamped()
        .ear_gain_db,
        0.0
    );
}

#[test]
fn tilt_solver_handles_a_zero_and_a_vanishing_tilt() {
    let zero_tilt = TargetParams {
        bass_db: 0.0,
        tilt_db_at_20k: 0.0,
        treble_db: 0.0,
    };
    let baseline = response_db(&zero_tilt, 20_000.0);

    // A tilt far below f64 resolution must not divide by zero or go non-finite,
    // and it must read the same as no tilt at all.
    let vanishing = TargetParams {
        bass_db: 0.0,
        tilt_db_at_20k: 1.0e-300,
        treble_db: 0.0,
    };
    let value = response_db(&vanishing, 20_000.0);
    assert!(value.is_finite(), "{value}");
    assert!((value - baseline).abs() < 1e-9, "{value} vs {baseline}");
}

#[test]
fn a_non_finite_frequency_gives_a_zero_response_and_sampling_follows() {
    let params = TargetPreset::GentleTilt.params();
    assert_eq!(response_db(&params, f64::NAN), 0.0);

    // An absurdly high frequency stays finite: the shelves reach their limit.
    assert!(response_db(&params, 1.0e300).is_finite());

    let points = [100.0, 1_000.0, 10_000.0];
    let sampled = sample(&params, &points);
    assert_eq!(sampled.len(), 3);
    for (value, frequency) in sampled.iter().zip(points) {
        assert!((value - response_db(&params, frequency)).abs() < 1e-12);
    }

    let shape = TargetShape { ear_gain_db: 0.0 };
    let shaped = sample_with_shape(&params, &shape, &points);
    let direct: Vec<f64> = points
        .iter()
        .map(|frequency| response_db_with_shape(&params, &shape, *frequency))
        .collect();
    assert_eq!(shaped, direct);
}

#[test]
fn target_params_validate_each_slider_range() {
    let ok = TargetParams {
        bass_db: 12.0,
        tilt_db_at_20k: -12.0,
        treble_db: -6.0,
    };
    assert!(ok.validate().is_ok());
    let bad = [
        TargetParams {
            bass_db: 12.5,
            ..ok
        },
        TargetParams {
            tilt_db_at_20k: 6.5,
            ..ok
        },
        TargetParams {
            treble_db: f64::NAN,
            ..ok
        },
    ];
    for params in bad {
        assert!(params.validate().is_err(), "{params:?}");
    }
    let clamped = TargetParams {
        bass_db: 40.0,
        tilt_db_at_20k: -40.0,
        treble_db: 40.0,
    }
    .clamped();
    assert_eq!(clamped.bass_db, 12.0);
    assert_eq!(clamped.tilt_db_at_20k, -12.0);
    assert_eq!(clamped.treble_db, 6.0);
}

#[test]
fn room_target_refuses_non_finite_and_out_of_range_night_and_slope() {
    let base = RoomTarget::default();
    assert!(base.validate().is_ok());

    let night_nan = RoomTarget {
        night_amount: f64::NAN,
        ..base.clone()
    };
    assert!(matches!(
        night_nan.validate(),
        Err(TargetError::NotFinite {
            field: "nightAmount",
            ..
        })
    ));

    let night_high = RoomTarget {
        night_amount: 1.5,
        ..base.clone()
    };
    assert!(matches!(
        night_high.validate(),
        Err(TargetError::OutOfRange {
            field: "nightAmount",
            ..
        })
    ));

    let slope_nan = RoomTarget {
        adaptive_slope_db_per_oct: f64::INFINITY,
        ..base.clone()
    };
    assert!(matches!(
        slope_nan.validate(),
        Err(TargetError::NotFinite {
            field: "adaptiveSlopeDbPerOct",
            ..
        })
    ));

    let slope_steep = RoomTarget {
        adaptive_slope_db_per_oct: -2.0,
        ..base
    };
    assert!(matches!(
        slope_steep.validate(),
        Err(TargetError::OutOfRange {
            field: "adaptiveSlopeDbPerOct",
            ..
        })
    ));
}

#[test]
fn qa_windows_widen_above_their_reference_bands() {
    // ITU-R BS.1116 falls 1.5 dB per octave above 2 kHz.
    let (lower, upper) = qa_window_db(QaWindow::ItuBs1116, 4_000.0).expect("in range");
    assert!((lower - (-3.0 - 1.5)).abs() < 1e-9, "{lower}");
    assert_eq!(upper, 3.0);
    // EBU Tech 3276 falls 1 dB per octave above 2 kHz.
    let (lower, _) = qa_window_db(QaWindow::EbuTech3276, 4_000.0).expect("in range");
    assert!((lower - (-3.0 - 1.0)).abs() < 1e-9, "{lower}");
    // At or below 2 kHz the EBU window is flat at -3 dB.
    let (lower, _) = qa_window_db(QaWindow::EbuTech3276, 1_000.0).expect("in range");
    assert_eq!(lower, -3.0);
    // Below 250 Hz the ITU window falls 2 dB per octave.
    let (lower, _) = qa_window_db(QaWindow::ItuBs1116, 125.0).expect("in range");
    assert!((lower - (-3.0 - 2.0)).abs() < 1e-9, "{lower}");
    // Outside 50 Hz to 16 kHz there is no window.
    assert!(qa_window_db(QaWindow::EbuTech3276, 49.9).is_none());
    assert!(qa_window_db(QaWindow::ItuBs1116, 16_001.0).is_none());
    assert!(qa_window_db(QaWindow::ItuBs1116, f64::NAN).is_none());
}

#[test]
fn adaptive_slope_fit_needs_spread_across_the_band() {
    // Two points cannot define a slope: the documented default is used.
    assert_eq!(fit_adaptive_slope(&[(1_000.0, 0.0), (2_000.0, -1.0)]), -0.7);
    // Three points all at one frequency have no spread in log-frequency.
    assert_eq!(
        fit_adaptive_slope(&[(1_000.0, 0.0), (1_000.0, 1.0), (1_000.0, 2.0)]),
        -0.7
    );
    // Non-finite and out-of-band points do not count.
    assert_eq!(
        fit_adaptive_slope(&[(100.0, 0.0), (f64::NAN, 1.0), (16_000.0, 2.0)]),
        -0.7
    );
    // A clean line of -0.5 dB per octave is recovered.
    let line: Vec<(f64, f64)> = [500.0_f64, 1_000.0, 2_000.0, 4_000.0]
        .iter()
        .map(|hz| (*hz, -0.5 * (hz / 1_000.0).log2()))
        .collect();
    assert!((fit_adaptive_slope(&line) + 0.5).abs() < 1e-9);
    // A steep measured line is clamped to the allowed slope range.
    let steep: Vec<(f64, f64)> = [500.0_f64, 1_000.0, 2_000.0]
        .iter()
        .map(|hz| (*hz, -5.0 * (hz / 1_000.0).log2()))
        .collect();
    assert_eq!(fit_adaptive_slope(&steep), -1.2);
}
