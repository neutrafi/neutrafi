//! Magnitude spectrum, fractional-octave smoothing and log grids through the
//! public analysis API: validation errors, accessors and interpolation.

use nf_room::analysis::{
    fractional_octave_smoothing, log_frequencies, magnitude_spectrum, reference_level_db,
    AnalysisError,
};

const RATE: u32 = 48_000;

/// A unit impulse gives a flat 0 dB magnitude on every bin except DC, which
/// the analysis zeroes (reported as -200 dB).
fn flat() -> nf_room::analysis::MagnitudeSpectrum {
    magnitude_spectrum(&[1.0], RATE).expect("impulse spectrum")
}

#[test]
fn bad_inputs_are_rejected_with_their_own_error() {
    assert!(matches!(
        magnitude_spectrum(&[], RATE),
        Err(AnalysisError::EmptyImpulseResponse)
    ));
    for rate in [0, 7_999, 384_001] {
        assert!(
            matches!(
                magnitude_spectrum(&[1.0], rate),
                Err(AnalysisError::InvalidSampleRate(got)) if got == rate
            ),
            "rate {rate}"
        );
    }
    assert!(magnitude_spectrum(&[1.0], 8_000).is_ok());
    assert!(magnitude_spectrum(&[1.0], 384_000).is_ok());
}

#[test]
fn spectrum_accessors_describe_the_padded_grid() {
    let spectrum = flat();
    assert_eq!(spectrum.sample_rate(), RATE);
    assert_eq!(spectrum.fft_size(), 2048);
    assert_eq!(spectrum.len(), 1025);
    assert!(!spectrum.is_empty());
    assert_eq!(spectrum.bin_frequency(1), Some(RATE as f64 / 2048.0));
    assert_eq!(spectrum.bin_frequency(1025), None);
    assert_eq!(spectrum.bin_db(0), Some(-200.0));
    assert_eq!(spectrum.bin_db(7), Some(0.0));
    assert_eq!(spectrum.bin_db(1025), None);
}

#[test]
fn interpolation_is_linear_between_bins_and_bounded_by_nyquist() {
    let spectrum = flat();
    let half_bin = RATE as f64 / 2048.0 / 2.0;
    let midway = spectrum.at(half_bin).expect("inside the band");
    assert!((midway - (-100.0)).abs() < 1e-6, "midway {midway}");
    assert_eq!(spectrum.at(1_000.0), Some(0.0));
    assert_eq!(spectrum.at(24_000.0), Some(0.0));
    for hz in [f64::NAN, f64::INFINITY, -1.0, 24_000.5] {
        assert_eq!(spectrum.at(hz), None, "{hz} Hz");
    }
}

#[test]
fn peak_search_rejects_bad_windows_and_returns_the_first_flat_bin() {
    let spectrum = flat();
    for (center, tolerance) in [(f64::NAN, 10.0), (1_000.0, 0.0), (1_000.0, -5.0)] {
        assert_eq!(spectrum.peak_near(center, tolerance), None);
    }
    assert_eq!(spectrum.peak_near(30_000.0, 10.0), None);
    // Every bin in the window is equally loud, so the first one wins and the
    // parabolic step (zero curvature) leaves it where it is.
    let first_in_window = spectrum.peak_near(1_000.0, 100.0).expect("peak");
    assert!((first_in_window - 39.0 * 48_000.0 / 2048.0).abs() < 1e-9);
}

#[test]
fn log_curve_clips_to_nyquist_and_rejects_degenerate_ranges() {
    let spectrum = flat();
    let curve = spectrum.log_curve(100.0, 1_000.0, 10);
    assert_eq!(curve.len(), 10);
    assert!((curve[0].0 - 100.0).abs() < 1e-9);
    assert!((curve[9].0 - 1_000.0).abs() < 1e-6);
    assert!(curve.iter().all(|(_, db)| db.abs() < 1e-9));

    let clipped = spectrum.log_curve(100.0, 100_000.0, 4);
    assert!(clipped.last().unwrap().0 <= 24_000.0 * 0.999 + 1e-9);

    let degenerate = [
        (100.0, 1_000.0, 1),
        (0.0, 1_000.0, 8),
        (f64::NAN, 1_000.0, 8),
        (1_000.0, 1_000.0, 8),
        (1_000.0, 100.0, 8),
    ];
    for (low, high, points) in degenerate {
        assert!(
            spectrum.log_curve(low, high, points).is_empty(),
            "{low}..{high} x{points}"
        );
    }
}

#[test]
fn normalised_curve_shifts_by_the_reference_level() {
    let spectrum = flat();
    let relative = spectrum
        .normalized_log_curve(100.0, 1_000.0, 5, 1_000.0)
        .expect("reference inside band");
    assert!(relative.iter().all(|(_, db)| db.abs() < 1e-9));

    // 0 Hz sits on the zeroed DC bin, so the reference is -200 dB.
    let against_dc = spectrum
        .normalized_log_curve(100.0, 1_000.0, 5, 0.0)
        .expect("DC reference");
    assert!(against_dc.iter().all(|(_, db)| (db - 200.0).abs() < 1e-9));

    assert!(spectrum
        .normalized_log_curve(100.0, 1_000.0, 5, 30_000.0)
        .is_none());
    assert!(spectrum
        .normalized_log_curve(1_000.0, 100.0, 5, 500.0)
        .is_none());
}

#[test]
fn smoothing_validates_its_inputs_in_order() {
    let freqs = [100.0, 200.0, 400.0];
    let db = [-3.0, -3.0, -3.0];
    let cases: Vec<(Vec<f64>, Vec<f64>, f64, AnalysisError)> = vec![
        (
            vec![100.0, 200.0],
            vec![0.0],
            3.0,
            AnalysisError::MismatchedLengths {
                frequencies: 2,
                values: 1,
            },
        ),
        (
            freqs.to_vec(),
            db.to_vec(),
            0.5,
            AnalysisError::InvalidFraction(0.5),
        ),
        (
            freqs.to_vec(),
            db.to_vec(),
            49.0,
            AnalysisError::InvalidFraction(49.0),
        ),
        (
            freqs.to_vec(),
            db.to_vec(),
            f64::NAN,
            AnalysisError::InvalidFraction(f64::NAN),
        ),
        (
            vec![100.0, 100.0],
            vec![0.0, 0.0],
            3.0,
            AnalysisError::NonIncreasingFrequencies,
        ),
        (
            vec![0.0, 100.0],
            vec![0.0, 0.0],
            3.0,
            AnalysisError::NonIncreasingFrequencies,
        ),
        (
            freqs.to_vec(),
            vec![-3.0, f64::NAN, -3.0],
            3.0,
            AnalysisError::NonFiniteValue,
        ),
    ];
    for (f, values, fraction, expected) in cases {
        let got = fractional_octave_smoothing(&f, &values, fraction).unwrap_err();
        assert_eq!(got.to_string(), expected.to_string(), "fraction {fraction}");
    }
}

#[test]
fn smoothing_keeps_a_constant_response_constant_and_accepts_empty_input() {
    assert_eq!(fractional_octave_smoothing(&[], &[], 3.0), Ok(Vec::new()));
    let smoothed = fractional_octave_smoothing(&[100.0, 200.0, 400.0], &[-3.0, -3.0, -3.0], 3.0)
        .expect("smoothed");
    assert_eq!(smoothed.len(), 3);
    assert!(
        smoothed.iter().all(|db| (db + 3.0).abs() < 1e-9),
        "{smoothed:?}"
    );
}

#[test]
fn log_frequencies_span_the_range_with_geometric_steps() {
    let grid = log_frequencies(100.0, 1_000.0, 3);
    assert_eq!(grid.len(), 3);
    assert!((grid[0] - 100.0).abs() < 1e-9);
    assert!((grid[1] - 316.227_766).abs() < 1e-5);
    assert!((grid[2] - 1_000.0).abs() < 1e-6);
    for (min, max, points) in [
        (100.0, 1_000.0, 1),
        (0.0, 1_000.0, 8),
        (100.0, 100.0, 8),
        (f64::INFINITY, 1.0, 8),
    ] {
        assert!(
            log_frequencies(min, max, points).is_empty(),
            "{min}..{max} x{points}"
        );
    }
}

#[test]
fn the_reference_is_the_mean_level_from_500_hz_to_2_khz() {
    let tilt = reference_level_db(|hz| Some(3.0 - (hz / 1_000.0).log2())).expect("tilt");
    assert!((tilt - 3.0).abs() < 1e-9, "{tilt}");
    // Half of the band counts for half, whatever lies outside it.
    let step = reference_level_db(|hz| Some(if hz < 999.0 { 4.0 } else { 0.0 })).expect("step");
    assert!((step - 2.0).abs() < 0.1, "{step}");
    let outside = reference_level_db(|hz| Some(if hz < 499.0 || hz > 2_001.0 { 9.0 } else { 0.0 }));
    assert_eq!(outside, Some(0.0));
    // Only the part that was measured counts, and nothing gives nothing.
    let covered = reference_level_db(|hz| (hz > 1_500.0).then_some(6.0)).expect("covered");
    assert!((covered - 6.0).abs() < 1e-9);
    assert_eq!(reference_level_db(|_| None), None);
}
