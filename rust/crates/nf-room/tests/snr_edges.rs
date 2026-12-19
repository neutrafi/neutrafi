//! Peak-to-floor and band SNR through the public API: rejected inputs, a
//! known noise floor, the 120 dB cap and the pass thresholds.

use nf_room::analysis::{band_snr, estimate_snr_db, BandSnr, BAND_SNR_MIN_DB};

#[test]
fn peak_snr_refuses_empty_or_out_of_range_input() {
    assert_eq!(estimate_snr_db(&[], 48_000, 0), None);
    assert_eq!(estimate_snr_db(&[1.0; 64], 7_999, 32), None);
    assert_eq!(estimate_snr_db(&[1.0; 64], 384_001, 32), None);
}

#[test]
fn peak_snr_is_none_when_the_peak_window_is_silent() {
    let mut ir = vec![0.0; 400];
    ir[10] = 0.01;
    assert_eq!(estimate_snr_db(&ir, 8_000, 300), None);
}

#[test]
fn peak_snr_compares_the_peak_with_the_median_pre_arrival_power() {
    let mut ir = vec![0.01; 200];
    ir[100] = 1.0;
    // 10 log10(1.0 / 0.01^2) = 40 dB; the 16 ms window at 8 kHz starts at 84.
    let snr = estimate_snr_db(&ir, 8_000, 100).expect("snr");
    assert!((snr - 40.0).abs() < 1e-9, "{snr}");
}

#[test]
fn band_snr_needs_a_long_enough_response_and_finite_samples() {
    assert_eq!(
        band_snr(&[0.0; 4_000], 8_000),
        None,
        "window of 1000 is too short"
    );
    assert_eq!(band_snr(&[0.0; 8_000], 7_999), None);
    let mut ir = vec![0.0; 8_000];
    ir[3] = f64::NAN;
    assert_eq!(band_snr(&ir, 8_000), None);
}

#[test]
fn band_snr_is_none_for_silence_and_capped_when_the_tail_is_silent() {
    assert_eq!(band_snr(&vec![0.0; 8_000], 48_000), None);

    let mut ir = vec![0.0; 8_000];
    ir[0] = 1.0;
    let snr = band_snr(&ir, 48_000).expect("bands");
    assert_eq!(snr.low_db, 120.0);
    assert_eq!(snr.mid_db, 120.0);
    assert_eq!(snr.high_db, 120.0);
    assert!(snr.passes());
    assert!(!snr.bass_fails());
}

#[test]
fn pass_thresholds_are_inclusive_per_band() {
    assert_eq!(BAND_SNR_MIN_DB, [20.0, 15.0, 10.0]);
    let on_the_line = BandSnr {
        low_db: 20.0,
        mid_db: 15.0,
        high_db: 10.0,
    };
    assert!(on_the_line.passes());
    let bass_short = BandSnr {
        low_db: 19.9,
        ..on_the_line
    };
    assert!(!bass_short.passes());
    assert!(bass_short.bass_fails());
    let treble_short = BandSnr {
        high_db: 9.9,
        ..on_the_line
    };
    assert!(!treble_short.passes());
    assert!(!treble_short.bass_fails());
}
