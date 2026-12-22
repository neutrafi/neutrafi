//! Schroeder decay and RT60 through the public API: silent, empty and flat
//! responses, rejected rates and band centres, and a known exponential decay.

use nf_room::analysis::{rt60_bands, rt60_from_ir, schroeder_edc_db, AnalysisError};

const RATE: u32 = 8_000;

/// Energy falls by `0.999^2` per sample, so the EDC falls linearly in dB and
/// the ideal 60 dB decay time is `60 / (10 * log10(0.999^2) * -1 * RATE)`.
fn exponential(len: usize) -> Vec<f64> {
    (0..len).map(|n| 0.999_f64.powi(n as i32)).collect()
}

fn ideal_rt60_seconds() -> f64 {
    let db_per_sample = -10.0 * (0.999_f64 * 0.999).log10();
    60.0 / (db_per_sample * f64::from(RATE))
}

#[test]
fn edc_handles_empty_silent_and_impulsive_responses() {
    assert!(schroeder_edc_db(&[]).is_empty());
    assert_eq!(schroeder_edc_db(&[0.0, 0.0, 0.0]), vec![-200.0; 3]);
    assert_eq!(
        schroeder_edc_db(&[1.0, 0.0, 0.0]),
        vec![0.0, -200.0, -200.0]
    );
    let curve = schroeder_edc_db(&[1.0, 0.5]);
    assert_eq!(curve[0], 0.0);
    assert!(
        (curve[1] - 10.0 * (0.25_f64 / 1.25).log10()).abs() < 1e-9,
        "{curve:?}"
    );
}

#[test]
fn edc_of_non_finite_energy_is_treated_as_silent() {
    assert_eq!(schroeder_edc_db(&[f64::NAN, 1.0]), vec![-200.0, -200.0]);
}

#[test]
fn rt60_refuses_empty_or_out_of_range_input() {
    assert_eq!(rt60_from_ir(&[], RATE), None);
    assert_eq!(rt60_from_ir(&exponential(100), 7_999), None);
    assert_eq!(rt60_from_ir(&exponential(100), 384_001), None);
}

#[test]
fn a_flat_decay_never_crosses_minus_five_db() {
    // The EDC of a single late impulse is 0 dB everywhere: nothing to fit.
    assert_eq!(rt60_from_ir(&[0.0, 0.0, 1.0], RATE), None);
    assert_eq!(rt60_from_ir(&[1.0], RATE), None);
}

#[test]
fn exponential_decay_gives_the_ideal_sixty_db_time() {
    let result = rt60_from_ir(&exponential(20_000), RATE).expect("decay fits");
    let ideal = ideal_rt60_seconds();
    let t30 = result.t30_s.expect("t30 reached");
    let t20 = result.t20_s.expect("t20 reached");
    assert!((t30 - ideal).abs() / ideal < 5e-3, "t30 {t30} vs {ideal}");
    assert!((t20 - ideal).abs() / ideal < 5e-3, "t20 {t20} vs {ideal}");
    assert_eq!(result.rt60_s, result.t30_s, "T30 is preferred");
}

#[test]
fn a_decay_too_short_for_t30_falls_back_to_t20() {
    // 0.995 per sample reaches -25 dB but not -35 dB within 300 samples.
    let ir: Vec<f64> = (0..300).map(|n| 0.995_f64.powi(n)).collect();
    let result = rt60_from_ir(&ir, RATE).expect("t20 fits");
    let t20 = result.t20_s.expect("t20 reached");
    assert!(t20 > 0.05 && t20 < 0.1, "t20 {t20}");
    assert_eq!(result.t30_s, None);
    assert_eq!(result.rt60_s, Some(t20));
}

#[test]
fn band_analysis_validates_each_input_before_filtering() {
    assert!(matches!(
        rt60_bands(&[], RATE, &[1_000.0]),
        Err(AnalysisError::EmptyImpulseResponse)
    ));
    assert!(matches!(
        rt60_bands(&exponential(64), 7_999, &[1_000.0]),
        Err(AnalysisError::InvalidSampleRate(7_999))
    ));
    for centre in [0.0, -250.0, f64::NAN, 4_000.0, 1_000_000.0] {
        match rt60_bands(&exponential(64), RATE, &[500.0, centre]) {
            Err(AnalysisError::InvalidFrequency(got)) => {
                assert!(got == centre || (got.is_nan() && centre.is_nan()));
            }
            other => panic!("centre {centre}: {other:?}"),
        }
    }
}

#[test]
fn band_analysis_returns_one_entry_per_centre_in_order() {
    let bands = rt60_bands(&exponential(20_000), RATE, &[500.0, 1_000.0]).expect("bands");
    let centres: Vec<f64> = bands.iter().map(|band| band.center_hz).collect();
    assert_eq!(centres, vec![500.0, 1_000.0]);
    assert!(rt60_bands(&exponential(64), RATE, &[]).unwrap().is_empty());
}

/// Noise that falls by 60 dB in `rt60_s`, after 5 ms of silence.
fn decaying_noise(rt60_s: f64) -> Vec<f64> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut noise = vec![0.0; 240];
    noise.extend((0..48_000).map(|index| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let sample = state as f64 / u64::MAX as f64 - 0.5;
        sample * 10_f64.powf(-3.0 * f64::from(index) / 48_000.0 / rt60_s)
    }));
    noise
}

#[test]
fn each_band_reads_the_decay_of_the_room_and_not_of_the_filter() {
    let centers = [63.0, 125.0, 250.0, 500.0, 1_000.0, 4_000.0];
    for rt60_s in [0.3, 0.8] {
        for band in rt60_bands(&decaying_noise(rt60_s), 48_000, &centers).expect("bands") {
            let measured = band.rt60_s.expect("a decay");
            assert!(
                (measured / rt60_s - 1.0).abs() < 0.35,
                "{} Hz reads {measured:.2} s in a room of {rt60_s} s",
                band.center_hz
            );
        }
    }
    let mut click = vec![0.0; 48_000];
    click[240] = 1.0;
    for band in rt60_bands(&click, 48_000, &centers).expect("bands") {
        assert!(band.rt60_s.is_some_and(|rt60_s| rt60_s < 0.15));
    }
}
