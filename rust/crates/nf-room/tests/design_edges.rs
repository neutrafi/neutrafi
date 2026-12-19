//! IIR design guards and metrics through the public API: rejected caps and
//! requests, band validation, pole stability, deviation maths and a bump
//! that the designer must pull back toward the target.

use nf_room::design::{
    band_poles_inside_unit_circle, design_filter, deviation_metrics, predicted_correction_db,
    DesignError, DesignRequest, FilterCaps, RoomBand,
};

const RATE: u32 = 48_000;

fn log_grid(points: usize) -> Vec<f64> {
    (0..points)
        .map(|index| {
            let t = index as f64 / (points - 1) as f64;
            20.0 * (20_000.0_f64 / 20.0).powf(t)
        })
        .collect()
}

fn band(frequency_hz: f64, gain_db: f64, q: f64) -> RoomBand {
    RoomBand {
        frequency_hz,
        gain_db,
        q,
    }
}

#[test]
fn every_cap_outside_its_range_is_refused() {
    let frequencies = log_grid(32);
    let flat = vec![0.0; 32];
    let base = FilterCaps::default();
    let cases: Vec<(&str, FilterCaps)> = vec![
        (
            "boost above 24",
            FilterCaps {
                max_boost_db: 25.0,
                ..base
            },
        ),
        (
            "boost NaN",
            FilterCaps {
                max_boost_db: f64::NAN,
                ..base
            },
        ),
        (
            "cut negative",
            FilterCaps {
                max_cut_db: -1.0,
                ..base
            },
        ),
        (
            "no bands",
            FilterCaps {
                max_bands: 0,
                ..base
            },
        ),
        (
            "too many bands",
            FilterCaps {
                max_bands: 17,
                ..base
            },
        ),
        (
            "min frequency zero",
            FilterCaps {
                min_frequency_hz: 0.0,
                ..base
            },
        ),
        (
            "max below min",
            FilterCaps {
                min_frequency_hz: 500.0,
                max_frequency_hz: 400.0,
                ..base
            },
        ),
        (
            "negative null depth",
            FilterCaps {
                null_depth_db: -0.5,
                ..base
            },
        ),
        (
            "zero null width",
            FilterCaps {
                null_width_octaves: 0.0,
                ..base
            },
        ),
        (
            "q below 0.1",
            FilterCaps {
                max_q: 0.05,
                ..base
            },
        ),
        (
            "q above 18",
            FilterCaps {
                max_q: 18.5,
                ..base
            },
        ),
    ];
    for (name, caps) in cases {
        let mut request = DesignRequest::new(&frequencies, &flat, &flat, RATE);
        request.caps = caps;
        assert!(
            matches!(design_filter(&request), Err(DesignError::InvalidCaps)),
            "{name}"
        );
    }
}

#[test]
fn request_shape_is_checked_after_the_caps() {
    let frequencies = log_grid(32);
    let flat = vec![0.0; 32];
    let short = vec![0.0; 7];
    let rate_error = DesignRequest::new(&frequencies, &flat, &flat, 7_999);
    assert!(matches!(
        design_filter(&rate_error),
        Err(DesignError::InvalidSampleRate(7_999))
    ));
    let mismatch = DesignRequest::new(&frequencies, &short, &flat, RATE);
    assert!(matches!(
        design_filter(&mismatch),
        Err(DesignError::MismatchedLengths {
            frequencies: 32,
            measured: 7,
            target: 32
        })
    ));
    let few = log_grid(7);
    let zeros = vec![0.0; 7];
    let too_few = DesignRequest::new(&few, &zeros, &zeros, RATE);
    assert!(matches!(
        design_filter(&too_few),
        Err(DesignError::TooFewPoints(7))
    ));
}

#[test]
fn non_finite_or_unordered_points_are_refused() {
    let frequencies = log_grid(32);
    let flat = vec![0.0; 32];
    let mut nan = flat.clone();
    nan[5] = f64::NAN;
    let request = DesignRequest::new(&frequencies, &nan, &flat, RATE);
    assert!(matches!(
        design_filter(&request),
        Err(DesignError::NonFiniteResponse)
    ));

    let mut reversed = frequencies.clone();
    reversed.swap(3, 4);
    let request = DesignRequest::new(&reversed, &flat, &flat, RATE);
    assert!(matches!(
        design_filter(&request),
        Err(DesignError::NonIncreasingFrequencies)
    ));
}

#[test]
fn points_outside_the_usable_band_do_not_count() {
    // Only 5 of 32 points sit between 20 Hz and 10 kHz once everything below
    // 20 Hz is dropped, so the designer must refuse.
    let frequencies: Vec<f64> = (0..32).map(|index| 1.0 + index as f64 * 0.5).collect();
    let flat = vec![0.0; 32];
    let request = DesignRequest::new(&frequencies, &flat, &flat, RATE);
    assert!(matches!(
        design_filter(&request),
        Err(DesignError::TooFewPoints(0))
    ));
}

#[test]
fn a_bump_is_pulled_back_toward_the_target_by_stable_bands() {
    let frequencies = log_grid(96);
    let target = vec![0.0; 96];
    let measured: Vec<f64> = frequencies
        .iter()
        .map(|hz| 6.0 * (-(hz / 1_000.0).log2().powi(2) / 0.5).exp())
        .collect();
    let request = DesignRequest::new(&frequencies, &measured, &target, RATE);
    let design = design_filter(&request).expect("design");
    assert!(!design.bands.is_empty());
    // Only points inside 20 Hz to 10 kHz are designed on, so the outputs
    // cover that subset of the grid.
    let usable = frequencies.iter().filter(|hz| **hz <= 10_000.0).count();
    assert_eq!(design.predicted_db.len(), usable);
    assert_eq!(design.correction_db.len(), usable);
    for band in &design.bands {
        assert!(
            band.gain_db <= 6.0 + 1e-9 && band.gain_db >= -12.0 - 1e-9,
            "{band:?}"
        );
        assert!(band_poles_inside_unit_circle(band, RATE), "{band:?}");
    }
    let before = deviation_metrics(&frequencies, &measured, &target).unwrap();
    assert!(
        design.deviation.max_abs_db < before.max_abs_db,
        "max {} vs {}",
        design.deviation.max_abs_db,
        before.max_abs_db
    );
}

#[test]
fn predicted_correction_is_flat_for_no_bands_or_zero_gain() {
    let frequencies = log_grid(16);
    let flat = predicted_correction_db(&[], RATE, &frequencies).unwrap();
    assert!(flat.iter().all(|value| *value == 0.0));
    let zero = predicted_correction_db(&[band(1_000.0, 0.0, 1.0)], RATE, &frequencies).unwrap();
    assert!(zero.iter().all(|value| value.abs() < 1e-9));
}

#[test]
fn a_peaking_band_reads_its_gain_at_its_centre() {
    let frequencies = [250.0, 1_000.0, 4_000.0];
    let response = predicted_correction_db(&[band(1_000.0, 6.0, 1.0)], RATE, &frequencies).unwrap();
    assert!((response[1] - 6.0).abs() < 0.05, "{response:?}");
    assert!(
        response[0].abs() < 1.0 && response[2].abs() < 1.0,
        "{response:?}"
    );
}

#[test]
fn predicted_correction_rejects_bad_rates_points_and_bands() {
    let frequencies = log_grid(8);
    assert!(matches!(
        predicted_correction_db(&[], 7_999, &frequencies),
        Err(DesignError::InvalidSampleRate(7_999))
    ));
    assert!(matches!(
        predicted_correction_db(&[], RATE, &[0.0, 100.0]),
        Err(DesignError::NonIncreasingFrequencies)
    ));
    let bad = [
        band(0.0, 1.0, 1.0),
        band(1_000.0, f64::NAN, 1.0),
        band(1_000.0, 1.0, 0.0),
        band(f64::INFINITY, 1.0, 1.0),
    ];
    for bad_band in bad {
        assert!(
            matches!(
                predicted_correction_db(&[bad_band], RATE, &frequencies),
                Err(DesignError::InvalidBand)
            ),
            "{bad_band:?}"
        );
    }
}

#[test]
fn stability_check_refuses_bad_rates_and_inputs() {
    let good = band(1_000.0, 6.0, 4.0);
    assert!(band_poles_inside_unit_circle(&good, RATE));
    assert!(!band_poles_inside_unit_circle(&good, 7_999));
    assert!(!band_poles_inside_unit_circle(
        &band(1_000.0, 6.0, -1.0),
        RATE
    ));
    assert!(!band_poles_inside_unit_circle(
        &band(f64::NAN, 6.0, 4.0),
        RATE
    ));
    assert!(!band_poles_inside_unit_circle(
        &band(1_000.0, f64::INFINITY, 4.0),
        RATE
    ));
}

#[test]
fn deviation_metrics_report_the_offset_and_refuse_bad_shapes() {
    let frequencies = log_grid(64);
    let target = vec![0.0; 64];
    let offset = vec![3.0; 64];
    let metrics = deviation_metrics(&frequencies, &offset, &target).unwrap();
    assert!((metrics.rms_20_200_db - 3.0).abs() < 1e-9);
    assert!((metrics.rms_200_10k_db - 3.0).abs() < 1e-9);
    assert!((metrics.rms_100_300_db - 3.0).abs() < 1e-9);
    assert!((metrics.max_abs_db - 3.0).abs() < 1e-9);

    let identical = deviation_metrics(&frequencies, &target, &target).unwrap();
    assert_eq!(identical.max_abs_db, 0.0);

    assert!(matches!(
        deviation_metrics(&frequencies, &offset[..63], &target),
        Err(DesignError::MismatchedLengths { .. })
    ));
    assert!(matches!(
        deviation_metrics(&[100.0], &[0.0], &[0.0]),
        Err(DesignError::TooFewPoints(1))
    ));
}

#[test]
fn rms_bands_without_points_read_zero() {
    // Every point is between 1 and 2 kHz, so the 20-200 Hz and 200 Hz-10 kHz
    // bands both average over the values inside 1-2 kHz only.
    let frequencies: Vec<f64> = (0..16).map(|index| 1_000.0 + 60.0 * index as f64).collect();
    let target = vec![0.0; 16];
    let offset = vec![-4.0; 16];
    let metrics = deviation_metrics(&frequencies, &offset, &target).unwrap();
    assert_eq!(metrics.rms_20_200_db, 0.0);
    assert!((metrics.rms_200_10k_db - 4.0).abs() < 1e-9);
    assert!((metrics.max_abs_db - 4.0).abs() < 1e-9);
}
