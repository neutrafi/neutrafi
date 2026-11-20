//! Coefficient precision for the graphic (fixed-frequency) bands.
//!
//! Every path that turns a graphic correction into filters (the plugin's
//! Correction and tone banks, the desktop Correction stage and `EqEngine`)
//! goes through `BiquadCoeffs::new`, so this check covers all of them.

use nf_eq::{BiquadCoeffs, FilterKind, GRAPHIC_FREQUENCIES_HZ};
use std::f64::consts::PI;

/// Independent f64 RBJ peaking magnitude, written out without `BiquadCoeffs`.
fn reference_peaking_db(f0: f64, gain_db: f64, q: f64, sample_rate: f64, f: f64) -> f64 {
    let w0 = 2.0 * PI * f0 / sample_rate;
    let alpha = w0.sin() / (2.0 * q);
    let a = 10f64.powf(gain_db / 40.0);
    let numerator = [1.0 + alpha * a, -2.0 * w0.cos(), 1.0 - alpha * a];
    let denominator = [1.0 + alpha / a, -2.0 * w0.cos(), 1.0 - alpha / a];
    let w = 2.0 * PI * f / sample_rate;
    let evaluate = |c: &[f64; 3]| {
        let re = c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos();
        let im = -(c[1] * w.sin() + c[2] * (2.0 * w).sin());
        (re * re + im * im).sqrt()
    };
    20.0 * (evaluate(&numerator) / evaluate(&denominator)).log10()
}

/// Every ISO graphic centre, at +/-6 dB, must match the RBJ design within
/// 0.01 dB from 20 Hz to 20 kHz. Before the f64 design and state, the 31 Hz
/// band was off by 0.017 to 0.034 dB depending on the sample rate.
#[test]
fn graphic_centres_match_the_rbj_design_within_a_hundredth_of_a_db() {
    for sample_rate in [44_100.0_f32, 48_000.0, 96_000.0] {
        let mut worst = 0.0_f64;
        for (index, centre) in GRAPHIC_FREQUENCIES_HZ.iter().enumerate() {
            let gain = if index % 2 == 0 { 6.0_f32 } else { -6.0 };
            let coeffs = BiquadCoeffs::new(FilterKind::Peaking, sample_rate, *centre, gain, 1.0);
            let mut frequency = 20.0_f64;
            while frequency <= 20_000.0 {
                let got = f64::from(coeffs.response_db(frequency as f32, sample_rate));
                let want = reference_peaking_db(
                    f64::from(*centre),
                    f64::from(gain),
                    1.0,
                    f64::from(sample_rate),
                    frequency,
                );
                worst = worst.max((got - want).abs());
                frequency *= 1.005;
            }
        }
        assert!(
            worst < 0.01,
            "{sample_rate} Hz: worst deviation {worst:.5} dB from the RBJ design"
        );
    }
}
