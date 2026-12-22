//! Peak-to-floor and band SNR through the public API: rejected inputs, a
//! known noise floor, the 120 dB cap and the pass thresholds.

use nf_room::add_white_noise;
use nf_room::analysis::{band_snr, estimate_snr_db, BandSnr, BAND_SNR_MIN_DB};
use nf_room::sweep::{Sweep, SweepSpec};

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
fn peak_snr_compares_the_peak_with_the_noise_power_before_it() {
    // White noise of RMS 0.01 under a peak of 1: 40 dB.
    let noise = add_white_noise(&[1.0; 48_000], 40.0, 7).expect("noise");
    let mut ir: Vec<f64> = noise.iter().map(|sample| sample - 1.0).collect();
    ir[47_000] = 1.0;
    let snr = estimate_snr_db(&ir, 48_000, 47_000).expect("snr");
    assert!((snr - 40.0).abs() < 0.3, "{snr}");
    // A single loud click in the quiet part does not count as noise.
    ir[1_000] = 0.9;
    let clicked = estimate_snr_db(&ir, 48_000, 47_000).expect("snr");
    assert!((clicked - snr).abs() < 0.01, "{clicked}");
}

#[test]
fn a_sweep_in_noise_as_loud_as_itself_stays_far_above_20_db() {
    // The loopback check refuses under 20 dB. A 5 s sweep lifts its impulse
    // response about 48 dB above the noise of the recording, so no usable
    // recording comes near that limit.
    let sweep = Sweep::new(SweepSpec::default()).expect("sweep");
    let mut played = vec![0.0; 24_000];
    played.extend_from_slice(sweep.samples());
    played.extend_from_slice(&[0.0; 24_000]);
    let recording = add_white_noise(&played, 0.0, 3).expect("noise");
    let deconvolution = sweep.deconvolve(&recording).expect("deconvolve");
    let snr = estimate_snr_db(deconvolution.aligned(), 48_000, 24_000).expect("snr");
    assert!((snr - 48.4).abs() < 1.5, "{snr}");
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
