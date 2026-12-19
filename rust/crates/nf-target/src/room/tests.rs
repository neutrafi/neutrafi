use super::*;
use crate::curve_file::CustomCurve;
use crate::TargetError;

const FREQS: [f64; 7] = [20.0, 30.0, 100.0, 1_000.0, 3_000.0, 10_000.0, 20_000.0];

fn assert_close(actual: f64, expected: f64, tol: f64, what: &str) {
    assert!(
        (actual - expected).abs() < tol,
        "{what}: {actual} vs {expected}"
    );
}

#[test]
fn presets_match_reference_values() {
    let rows: [(RoomTargetPreset, [f64; 7]); 11] = [
        (
            RoomTargetPreset::LivingRoomWarm,
            [6.80, 6.79, 5.72, 0.0, -1.92, -2.19, -2.19],
        ),
        (
            RoomTargetPreset::NaturalSlope,
            [5.64, 5.06, 3.32, 0.0, -1.58, -3.32, -4.32],
        ),
        (
            RoomTargetPreset::RoomAdaptive,
            [3.95, 3.54, 2.33, 0.0, -1.11, -2.33, -3.03],
        ),
        (
            RoomTargetPreset::ClassicHifi,
            [2.27, 2.27, 2.27, 0.0, -1.36, -2.86, -3.72],
        ),
        (
            RoomTargetPreset::StudioFlat,
            [0.00, 0.00, 0.00, 0.0, 0.00, 0.00, 0.00],
        ),
        (
            RoomTargetPreset::StudioReference,
            [1.00, 1.00, 0.87, 0.0, -1.36, -3.97, -6.97],
        ),
        (
            RoomTargetPreset::CinemaLarge,
            [0.00, 0.00, 0.00, 0.0, -1.75, -6.97, -9.97],
        ),
        (
            RoomTargetPreset::CinemaSmall,
            [0.00, 0.00, 0.00, 0.0, -0.88, -3.48, -4.98],
        ),
        (
            RoomTargetPreset::MovieImpact,
            [5.50, 5.49, 3.72, 0.0, -0.59, -2.43, -2.49],
        ),
        (
            RoomTargetPreset::Relaxed,
            [2.07, 2.06, 1.74, 0.0, -1.48, -2.83, -2.92],
        ),
        (
            RoomTargetPreset::TightBass,
            [-0.42, 1.33, 1.61, 0.0, -1.34, -3.66, -5.00],
        ),
    ];
    for (preset, expected) in rows {
        for (i, &f) in FREQS.iter().enumerate() {
            let value = preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, f);
            assert_close(value, expected[i], 0.05, &format!("{preset:?} at {f} Hz"));
        }
    }
}

#[test]
fn addons_match_reference_values() {
    let rows: [(RoomAddon, [f64; 7]); 2] = [
        (RoomAddon::Night, [4.78, 4.67, 3.33, 0.0, 0.06, 0.78, 1.16]),
        (
            RoomAddon::Dialogue,
            [-0.15, -0.15, -0.25, 0.0, 2.11, -0.15, -0.15],
        ),
    ];
    for (addon, expected) in rows {
        for (i, &f) in FREQS.iter().enumerate() {
            let value = addon_db(addon, f);
            assert_close(value, expected[i], 0.05, &format!("{addon:?} at {f} Hz"));
        }
    }
}

#[test]
fn everything_is_zero_at_1k_and_finite() {
    let presets = [
        RoomTargetPreset::LivingRoomWarm,
        RoomTargetPreset::NaturalSlope,
        RoomTargetPreset::RoomAdaptive,
        RoomTargetPreset::ClassicHifi,
        RoomTargetPreset::StudioFlat,
        RoomTargetPreset::StudioReference,
        RoomTargetPreset::CinemaLarge,
        RoomTargetPreset::CinemaSmall,
        RoomTargetPreset::MovieImpact,
        RoomTargetPreset::Relaxed,
        RoomTargetPreset::TightBass,
    ];
    let addons = [RoomAddon::Night, RoomAddon::Dialogue];
    let grid: Vec<f64> = (0..200)
        .map(|i| 10.0 * (24_000.0_f64 / 10.0).powf(i as f64 / 199.0))
        .collect();
    for preset in presets {
        let at_1k = preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, 1_000.0);
        assert!(at_1k.abs() < 1e-9, "{preset:?} 1 kHz {at_1k}");
        for &f in &grid {
            let value = preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, f);
            assert!(value.is_finite(), "{preset:?} at {f} Hz: {value}");
        }
        assert_eq!(preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, 0.0), 0.0);
        assert_eq!(preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, -5.0), 0.0);
        assert_eq!(preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, f64::NAN), 0.0);
    }
    for addon in addons {
        let at_1k = addon_db(addon, 1_000.0);
        assert!(at_1k.abs() < 1e-9, "{addon:?} 1 kHz {at_1k}");
        for &f in &grid {
            let value = addon_db(addon, f);
            assert!(value.is_finite(), "{addon:?} at {f} Hz: {value}");
        }
    }
}

#[test]
fn fine_tune_behaves() {
    let treble_up = FineTune {
        bass_db: 0.0,
        treble_db: 3.0,
    };
    let at_20k = fine_tune_db(treble_up, 20_000.0);
    assert_close(at_20k, 3.0, 1e-9, "treble at 20 kHz");
    let at_24k = fine_tune_db(treble_up, 24_000.0);
    assert_close(at_24k, 3.0, 1e-9, "treble at 24 kHz");
    for f in [20.0, 100.0, 1_000.0] {
        let value = fine_tune_db(treble_up, f);
        assert_close(value, 0.0, 1e-9, &format!("treble at {f} Hz"));
    }
    let bass_up = FineTune {
        bass_db: 6.0,
        treble_db: 0.0,
    };
    let at_1k = fine_tune_db(bass_up, 1_000.0);
    assert!(at_1k.abs() < 1e-9, "bass at 1 kHz {at_1k}");
    let at_20 = fine_tune_db(bass_up, 20.0);
    assert!(at_20 > 5.0, "bass at 20 Hz {at_20}");
}

#[test]
fn validation_rejects_bad_values() {
    let too_much_bass = FineTune {
        bass_db: 7.0,
        ..FineTune::default()
    };
    assert!(matches!(
        too_much_bass.validate(),
        Err(TargetError::OutOfRange { .. })
    ));
    let too_much_treble = FineTune {
        treble_db: -6.5,
        ..FineTune::default()
    };
    assert!(matches!(
        too_much_treble.validate(),
        Err(TargetError::OutOfRange { .. })
    ));
    let nan = FineTune {
        bass_db: f64::NAN,
        ..FineTune::default()
    };
    assert!(matches!(nan.validate(), Err(TargetError::NotFinite { .. })));

    RoomTarget::default().validate().unwrap();

    let loud_night = RoomTarget {
        night_amount: 1.5,
        ..RoomTarget::default()
    };
    assert!(loud_night.validate().is_err());
    let steep = RoomTarget {
        adaptive_slope_db_per_oct: -2.0,
        ..RoomTarget::default()
    };
    assert!(steep.validate().is_err());
}

#[test]
fn room_target_sums_its_parts() {
    let target = RoomTarget {
        preset: RoomTargetPreset::MovieImpact,
        fine_tune: FineTune {
            bass_db: 2.0,
            treble_db: -1.0,
        },
        night_amount: 0.5,
        dialogue: true,
        ..RoomTarget::default()
    };
    for f in [50.0, 5_000.0] {
        let expected = preset_db(target.preset, target.adaptive_slope_db_per_oct, f)
            + fine_tune_db(target.fine_tune, f)
            + 0.5 * addon_db(RoomAddon::Night, f)
            + addon_db(RoomAddon::Dialogue, f);
        let actual = target.response_db(f);
        assert_close(actual, expected, 1e-9, &format!("RoomTarget at {f} Hz"));
    }
}

fn custom_curve() -> CustomCurve {
    crate::curve_file::parse_curve_text("20 4\n1000 0\n20000 -6\n").expect("curve")
}

#[test]
fn custom_curve_replaces_the_card_and_keeps_the_add_ons() {
    let target = RoomTarget {
        preset: RoomTargetPreset::MovieImpact,
        fine_tune: FineTune {
            bass_db: 1.0,
            treble_db: 0.0,
        },
        dialogue: true,
        custom: Some(custom_curve()),
        ..RoomTarget::default()
    };
    for f in [20.0, 141.0, 1_000.0, 5_000.0, 20_000.0] {
        let expected = custom_curve().response_db(f)
            + fine_tune_db(target.fine_tune, f)
            + addon_db(RoomAddon::Dialogue, f);
        assert_close(target.response_db(f), expected, 1e-9, &format!("{f} Hz"));
    }
    assert_eq!(target.response_db(f64::NAN), 0.0);
}

#[test]
fn custom_curve_is_normalised_at_1_khz_after_editing() {
    let mut curve = custom_curve();
    for point in &mut curve.points {
        point.db += 2.0;
    }
    let target = RoomTarget {
        custom: Some(curve),
        ..RoomTarget::default()
    };
    assert_close(target.response_db(1_000.0), 0.0, 1e-9, "1 kHz");
    assert_close(target.response_db(20.0), 4.0, 1e-9, "20 Hz");
}

#[test]
fn custom_curve_is_validated() {
    let target = RoomTarget {
        custom: Some(custom_curve()),
        ..RoomTarget::default()
    };
    target.validate().unwrap();

    let mut bad = custom_curve();
    bad.points[0].db = 99.0;
    let invalid = RoomTarget {
        custom: Some(bad),
        ..RoomTarget::default()
    };
    assert!(matches!(
        invalid.validate(),
        Err(TargetError::CustomCurve(_))
    ));
}

#[test]
fn adaptive_slope_fit() {
    let freqs: Vec<f64> = (0..25)
        .map(|i| 300.0 * (12_000.0_f64 / 300.0).powf(i as f64 / 24.0))
        .collect();
    let with_slope = |slope: f64| -> Vec<(f64, f64)> {
        freqs
            .iter()
            .map(|&hz| (hz, slope * log2(hz / 1_000.0) + 3.0))
            .collect()
    };
    let fitted = fit_adaptive_slope(&with_slope(-0.8));
    assert_close(fitted, -0.8, 0.01, "fit of -0.8");
    let fitted = fit_adaptive_slope(&with_slope(-2.0));
    assert_close(fitted, -1.2, 0.01, "fit of -2.0 clamped");
    let fitted = fit_adaptive_slope(&with_slope(0.0));
    assert_close(fitted, -0.3, 0.01, "fit of 0.0 clamped");

    assert_eq!(fit_adaptive_slope(&[]), DEFAULT_ADAPTIVE_SLOPE);
    let two_points = [(400.0, 0.0), (600.0, -1.0), (40_000.0, -3.0)];
    assert_eq!(fit_adaptive_slope(&two_points), DEFAULT_ADAPTIVE_SLOPE);

    let mut with_nan = with_slope(-0.8);
    with_nan.push((f64::NAN, 10.0));
    with_nan.push((1_000.0, f64::NAN));
    let fitted = fit_adaptive_slope(&with_nan);
    assert_close(fitted, -0.8, 0.01, "fit ignoring NaN points");
}

#[test]
fn qa_windows() {
    let itu = qa_window_db(QaWindow::ItuBs1116, 1_000.0).unwrap();
    assert_close(itu.0, -3.0, 1e-9, "ITU lower at 1 kHz");
    assert_close(itu.1, 3.0, 1e-9, "ITU upper at 1 kHz");
    let itu_125 = qa_window_db(QaWindow::ItuBs1116, 125.0).unwrap();
    assert_close(itu_125.0, -5.0, 1e-9, "ITU lower at 125 Hz");
    assert!(qa_window_db(QaWindow::ItuBs1116, 40.0).is_none());
    assert!(qa_window_db(QaWindow::ItuBs1116, 17_000.0).is_none());
    let ebu_4k = qa_window_db(QaWindow::EbuTech3276, 4_000.0).unwrap();
    assert_close(ebu_4k.0, -4.0, 1e-9, "EBU lower at 4 kHz");
}

#[test]
fn catalog_is_complete() {
    let entries = catalog();
    assert_eq!(entries.len(), 15);
    for (i, a) in entries.iter().enumerate() {
        for b in &entries[i + 1..] {
            assert!(a.id != b.id, "duplicate catalog id {}", a.id);
        }
    }
    let defaults: Vec<&str> = entries
        .iter()
        .filter(|entry| entry.default)
        .map(|entry| entry.id)
        .collect();
    assert_eq!(defaults, vec!["livingRoomWarm"]);
    let expected = [
        ("livingRoomWarm", RoomTargetPreset::LivingRoomWarm),
        ("naturalSlope", RoomTargetPreset::NaturalSlope),
        ("roomAdaptive", RoomTargetPreset::RoomAdaptive),
        ("classicHifi", RoomTargetPreset::ClassicHifi),
        ("studioFlat", RoomTargetPreset::StudioFlat),
        ("studioReference", RoomTargetPreset::StudioReference),
        ("cinemaLarge", RoomTargetPreset::CinemaLarge),
        ("cinemaSmall", RoomTargetPreset::CinemaSmall),
        ("movieImpact", RoomTargetPreset::MovieImpact),
        ("relaxed", RoomTargetPreset::Relaxed),
        ("tightBass", RoomTargetPreset::TightBass),
    ];
    for (id, preset) in expected {
        assert!(
            preset_db(preset, DEFAULT_ADAPTIVE_SLOPE, 1_000.0).abs() < 1e-9,
            "sanity: {preset:?} exists"
        );
        let found = entries.iter().any(|entry| entry.id == id);
        assert!(found, "catalog entry for {id} ({preset:?}) missing");
    }
    assert!(entries.iter().any(|entry| entry.id == "night"));
    assert!(entries.iter().any(|entry| entry.id == "dialogue"));
    assert!(entries.iter().any(|entry| entry.id == "ituBs1116"));
    assert!(entries.iter().any(|entry| entry.id == "ebuTech3276"));
}
