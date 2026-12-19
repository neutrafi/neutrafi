use super::*;
use std::f64::consts::PI;

fn impulse_at(len: usize, index: usize, amplitude: f64) -> Vec<f64> {
    let mut ir = vec![0.0; len];
    ir[index] = amplitude;
    ir
}

#[test]
fn direct_detection_finds_peak_and_onset() {
    let mut ir = impulse_at(1_000, 120, 0.5);
    ir[300] = 0.05;
    let direct = detect_direct(&ir).unwrap();
    assert_eq!(direct.peak_index, 120);
    assert_eq!(direct.onset_index, 120);
    assert!((direct.peak_db - 20.0 * 0.5_f64.log10()).abs() < 1e-12);
}

#[test]
fn direct_detection_handles_fractional_peak() {
    let ir = [0.0, 0.2, 0.8, 0.4, 0.0];
    let direct = detect_direct(&ir).unwrap();
    assert_eq!(direct.peak_index, 2);
    // The interpolated peak is slightly to the left of sample 2.
    assert!(direct.delay_samples > 2.0 && direct.delay_samples < 2.2);
}

#[test]
fn silent_ir_has_no_direct_sound() {
    assert!(detect_direct(&[0.0; 32]).is_none());
    assert!(detect_direct(&[]).is_none());
}

#[test]
fn fractional_octave_smoothing_rejects_bad_input_and_is_finite() {
    let freqs = log_frequencies(20.0, 20_000.0, 100);
    let db: Vec<f64> = freqs.iter().map(|hz| (hz / 100.0).sin()).collect();
    for fraction in [3.0, 6.0, 48.0] {
        let smooth = fractional_octave_smoothing(&freqs, &db, fraction).unwrap();
        assert_eq!(smooth.len(), freqs.len());
        assert!(smooth.iter().all(|value| value.is_finite()));
    }
    assert!(fractional_octave_smoothing(&freqs, &db[..10], 3.0).is_err());
    assert!(fractional_octave_smoothing(&[100.0, 50.0], &[0.0, 0.0], 3.0).is_err());
    assert!(fractional_octave_smoothing(&[100.0, 200.0], &[0.0, f64::NAN], 3.0).is_err());
}

#[test]
fn smoothing_reduces_a_narrow_spike() {
    let freqs = log_frequencies(20.0, 20_000.0, 480);
    let mut db = vec![0.0; freqs.len()];
    let spike = freqs
        .iter()
        .enumerate()
        .min_by(|a, b| {
            (*a.1 - 1_000.0)
                .abs()
                .partial_cmp(&(*b.1 - 1_000.0).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, _)| index)
        .unwrap();
    db[spike] = 20.0;
    let smooth = fractional_octave_smoothing(&freqs, &db, 3.0).unwrap();
    let peak = smooth.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(peak < 10.0, "one-third-octave peak {peak}");
}

#[test]
fn rt60_of_a_synthetic_exponential_decay() {
    let fs = 48_000_u32;
    let rt60 = 0.4_f64;
    let len = (0.6 * f64::from(fs)) as usize;
    let decay = (-6.907755 / (rt60 * f64::from(fs)) * 1.0).exp();
    let mut ir = vec![0.0; len];
    let mut amplitude = 1.0;
    for (index, sample) in ir.iter_mut().enumerate() {
        *sample = amplitude * rand_pm_one(index);
        amplitude *= decay;
    }
    let result = rt60_from_ir(&ir, fs).unwrap();
    let measured = result.rt60_s.unwrap();
    assert!((measured - rt60).abs() / rt60 < 0.10, "measured {measured}");
}

// A deterministic pseudo-random sign avoids pulling in rand.
fn rand_pm_one(seed: usize) -> f64 {
    let mut value = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    value ^= value >> 33;
    if value & 1 == 0 {
        1.0
    } else {
        -1.0
    }
}

#[test]
fn windowing_keeps_the_direct_sound_and_rejects_the_tail() {
    let mut ir = impulse_at(2_000, 100, 0.5);
    ir[900] = 0.4;
    let windowed = window_direct_sound(&ir, 100, 200).unwrap();
    assert!((windowed[100] - 0.5).abs() < 0.3);
    assert_eq!(windowed[900], 0.0);
    assert_eq!(windowed[99], 0.0);
}

#[test]
fn fdw_rejects_late_high_frequency_energy() {
    let fs = 48_000_u32;
    let mut ir = vec![0.0; 4_800];
    // A broadband direct impulse and a late 8 kHz burst.
    ir[100] = 0.5;
    for offset in 0..24 {
        let t = offset as f64 / f64::from(fs);
        ir[2_000 + offset] = 0.2 * (2.0 * PI * 8_000.0 * t).sin();
    }
    let windowed = frequency_dependent_window(&ir, fs, 100, 4.0).unwrap();
    let direct_energy: f64 = windowed[100..150].iter().map(|s| s * s).sum();
    let late_energy: f64 = windowed[1_950..2_050].iter().map(|s| s * s).sum();
    assert!(
        late_energy < direct_energy * 1e-3,
        "late {late_energy} direct {direct_energy}"
    );
}

#[test]
fn magnitude_spectrum_has_expected_peak() {
    let fs = 48_000_u32;
    let len = 48_000;
    let ir: Vec<f64> = (0..len)
        .map(|n| (2.0 * PI * 1_000.0 * n as f64 / f64::from(fs)).sin())
        .collect();
    let spectrum = magnitude_spectrum(&ir, fs).unwrap();
    let peak = spectrum.peak_near(1_000.0, 10.0).unwrap();
    assert!((peak - 1_000.0).abs() < 1.0, "peak {peak}");
    assert!(spectrum.at(1_000.0).unwrap() > spectrum.at(500.0).unwrap());
}

#[test]
fn bad_analysis_inputs_return_errors() {
    assert!(magnitude_spectrum(&[], 48_000).is_err());
    assert!(magnitude_spectrum(&[0.1], 0).is_err());
    assert!(window_direct_sound(&[], 0, 10).is_err());
    assert!(window_direct_sound(&[0.0; 10], 0, 0).is_err());
    assert!(frequency_dependent_window(&[0.0; 10], 48_000, 0, 0.0).is_err());
    assert!(frequency_dependent_window(&[0.0; 10], 48_000, 20, 4.0).is_err());
    assert!(rt60_bands(&[0.0; 10], 48_000, &[1_000.0]).is_ok());
    assert!(rt60_bands(&[], 48_000, &[1_000.0]).is_err());
    assert!(fractional_octave_smoothing(&[], &[], 3.0)
        .unwrap()
        .is_empty());
}

fn delta_ir() -> Vec<f64> {
    let mut ir = vec![0.0; 96_000];
    ir[480] = 1.0;
    ir
}

#[test]
fn band_snr_is_capped_for_a_clean_ir() {
    let snr = band_snr(&delta_ir(), 48_000).expect("snr");
    assert_eq!((snr.low_db, snr.mid_db, snr.high_db), (120.0, 120.0, 120.0));
    assert!(snr.passes());
}

#[test]
fn band_snr_follows_white_noise() {
    // Noise 10.9 dB below the IR's RMS puts about 17 dB in every band.
    let ir = crate::image_source::add_white_noise(&delta_ir(), 10.9, 7).expect("noise");
    let snr = band_snr(&ir, 48_000).expect("snr");
    assert!(snr.low_db > 15.0 && snr.low_db < 19.5, "low {}", snr.low_db);
    assert!((snr.mid_db - 17.0).abs() < 1.0, "mid {}", snr.mid_db);
    assert!((snr.high_db - 17.0).abs() < 1.0, "high {}", snr.high_db);
    assert!(snr.bass_fails());
    assert!(!snr.passes());
}

#[test]
fn mains_hum_fails_only_the_bass() {
    let mut ir = delta_ir();
    for (n, sample) in ir.iter_mut().enumerate() {
        *sample += 0.01 * (2.0 * std::f64::consts::PI * 50.0 * n as f64 / 48_000.0).sin();
    }
    let snr = band_snr(&ir, 48_000).expect("snr");
    assert!(snr.low_db < 3.0, "low {}", snr.low_db);
    assert!(snr.mid_db >= 15.0, "mid {}", snr.mid_db);
    assert!(snr.high_db >= 10.0, "high {}", snr.high_db);
    assert!(snr.bass_fails());
}

#[test]
fn band_snr_rejects_short_or_broken_irs() {
    assert!(band_snr(&vec![1.0; 2_000], 48_000).is_none());
    let mut ir = delta_ir();
    ir[10] = f64::NAN;
    assert!(band_snr(&ir, 48_000).is_none());
    assert!(band_snr(&delta_ir(), 1_000).is_none());
}
