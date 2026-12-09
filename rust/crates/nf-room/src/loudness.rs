//! Loudness match for level-matched A/B compares.
//!
//! Estimates the K-weighted (ITU-R BS.1770) loudness of pink noise played
//! through a predicted magnitude response, so two responses can be played at
//! equal loudness. No audio is needed: pink noise carries equal power per unit
//! of ln(frequency), so loudness is an integral over ln(f).

/// Lowest frequency included in the loudness integral, in Hz.
pub const LOUDNESS_MIN_HZ: f64 = 20.0;
/// Highest frequency included in the loudness integral, in Hz.
pub const LOUDNESS_MAX_HZ: f64 = 20_000.0;

/// BS.1770 stage 1 (high shelf) at 48 kHz: numerator, then denominator.
const SHELF_B: [f64; 3] = [
    1.535_124_859_586_97,
    -2.691_696_189_406_38,
    1.198_392_810_852_85,
];
const SHELF_A: [f64; 3] = [1.0, -1.690_659_293_182_41, 0.732_480_774_215_85];
/// BS.1770 stage 2 (RLB high-pass) at 48 kHz.
const HIGHPASS_B: [f64; 3] = [1.0, -2.0, 1.0];
const HIGHPASS_A: [f64; 3] = [1.0, -1.990_047_454_833_98, 0.990_072_250_366_21];
const K_SAMPLE_RATE: f64 = 48_000.0;

/// Errors from the loudness estimate.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LoudnessError {
    #[error("frequency and response lengths differ ({frequencies} vs {responses})")]
    LengthMismatch {
        frequencies: usize,
        responses: usize,
    },
    #[error("frequencies must be finite, positive and strictly increasing")]
    BadFrequencies,
    #[error("response values must be finite")]
    BadResponse,
    #[error("need at least 2 points between 20 Hz and 20 kHz")]
    TooFewPoints,
}

fn biquad_power(b: [f64; 3], a: [f64; 3], frequency_hz: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * frequency_hz / K_SAMPLE_RATE;
    // z^-1 = e^{-jw}, z^-2 = e^{-2jw}
    let (s1, c1) = (-w).sin_cos();
    let (s2, c2) = (-2.0 * w).sin_cos();
    let num_re = b[0] + b[1] * c1 + b[2] * c2;
    let num_im = b[1] * s1 + b[2] * s2;
    let den_re = a[0] + a[1] * c1 + a[2] * c2;
    let den_im = a[1] * s1 + a[2] * s2;
    (num_re * num_re + num_im * num_im) / (den_re * den_re + den_im * den_im)
}

/// K-weighting gain in dB at `frequency_hz` (both BS.1770 stages).
pub fn k_weighting_db(frequency_hz: f64) -> f64 {
    let power = biquad_power(SHELF_B, SHELF_A, frequency_hz)
        * biquad_power(HIGHPASS_B, HIGHPASS_A, frequency_hz);
    10.0 * power.log10()
}

/// K-weighted loudness in dB of pink noise through `response_db`, sampled at
/// `frequencies_hz`. Only points between 20 Hz and 20 kHz count. The value is
/// relative: compare two results, never read it as LUFS.
pub fn pink_loudness_db(frequencies_hz: &[f64], response_db: &[f64]) -> Result<f64, LoudnessError> {
    if frequencies_hz.len() != response_db.len() {
        return Err(LoudnessError::LengthMismatch {
            frequencies: frequencies_hz.len(),
            responses: response_db.len(),
        });
    }
    let mut previous = 0.0;
    for &hz in frequencies_hz {
        if !hz.is_finite() || hz <= previous {
            return Err(LoudnessError::BadFrequencies);
        }
        previous = hz;
    }
    if response_db.iter().any(|db| !db.is_finite()) {
        return Err(LoudnessError::BadResponse);
    }
    let points: Vec<(f64, f64)> = frequencies_hz
        .iter()
        .zip(response_db)
        .filter(|(hz, _)| (LOUDNESS_MIN_HZ..=LOUDNESS_MAX_HZ).contains(*hz))
        .map(|(hz, db)| {
            let weight = 10f64.powf((k_weighting_db(*hz) + db) / 10.0);
            (hz.ln(), weight)
        })
        .collect();
    if points.len() < 2 {
        return Err(LoudnessError::TooFewPoints);
    }
    let mut area = 0.0;
    for pair in points.windows(2) {
        area += 0.5 * (pair[0].1 + pair[1].1) * (pair[1].0 - pair[0].0);
    }
    let span = points[points.len() - 1].0 - points[0].0;
    Ok(10.0 * (area / span).log10())
}

/// Gain in dB to add to response `a` so it plays as loud as response `b`.
/// Both responses share `frequencies_hz`.
pub fn loudness_offset_db(
    frequencies_hz: &[f64],
    a_db: &[f64],
    b_db: &[f64],
) -> Result<f64, LoudnessError> {
    Ok(pink_loudness_db(frequencies_hz, b_db)? - pink_loudness_db(frequencies_hz, a_db)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(count: usize) -> Vec<f64> {
        (0..count)
            .map(|index| 20.0 * 1_000f64.powf(index as f64 / (count - 1) as f64))
            .collect()
    }

    #[test]
    fn k_weighting_matches_bs1770() {
        for (hz, expected) in [
            (20.0, -13.2754),
            (100.0, -1.1335),
            (1_000.0, 0.6977),
            (2_000.0, 3.0713),
            (10_000.0, 4.0419),
        ] {
            let got = k_weighting_db(hz);
            assert!((got - expected).abs() < 0.05, "{hz} Hz: {got}");
        }
    }

    #[test]
    fn a_uniform_gain_is_the_offset() {
        let frequencies = grid(192);
        let flat = vec![0.0; frequencies.len()];
        let louder = vec![3.0; frequencies.len()];
        let offset = loudness_offset_db(&frequencies, &flat, &louder).expect("offset");
        assert!((offset - 3.0).abs() < 1e-9, "{offset}");
        let none = loudness_offset_db(&frequencies, &flat, &flat).expect("offset");
        assert!(none.abs() < 1e-12);
    }

    #[test]
    fn treble_counts_more_than_bass() {
        let frequencies = grid(192);
        let flat = vec![0.0; frequencies.len()];
        let bass: Vec<f64> = frequencies
            .iter()
            .map(|hz| if *hz < 100.0 { 6.0 } else { 0.0 })
            .collect();
        let treble: Vec<f64> = frequencies
            .iter()
            .map(|hz| if *hz > 2_000.0 { 6.0 } else { 0.0 })
            .collect();
        let bass_offset = loudness_offset_db(&frequencies, &flat, &bass).expect("bass");
        let treble_offset = loudness_offset_db(&frequencies, &flat, &treble).expect("treble");
        assert!((bass_offset - 0.729).abs() < 0.05, "{bass_offset}");
        assert!((treble_offset - 4.417).abs() < 0.05, "{treble_offset}");
    }

    #[test]
    fn a_coarse_grid_agrees_with_a_dense_one_within_0_2_db() {
        let response = |hz: f64| 4.0 * (2.0 * hz.ln()).sin() + 2.0 * (5.0 * hz.ln()).cos();
        let offset_on = |count: usize| {
            let frequencies = grid(count);
            let flat = vec![0.0; frequencies.len()];
            let shaped: Vec<f64> = frequencies.iter().map(|hz| response(*hz)).collect();
            loudness_offset_db(&frequencies, &flat, &shaped).expect("offset")
        };
        let coarse = offset_on(192);
        let dense = offset_on(4_000);
        assert!((coarse - dense).abs() < 0.2, "{coarse} vs {dense}");
    }

    #[test]
    fn points_outside_20_hz_to_20_khz_are_ignored() {
        let mut frequencies = vec![10.0];
        frequencies.extend(grid(64));
        frequencies.push(22_000.0);
        let mut response = vec![30.0];
        response.extend(vec![0.0; 64]);
        response.push(30.0);
        let flat = vec![0.0; frequencies.len()];
        let offset = loudness_offset_db(&frequencies, &flat, &response).expect("offset");
        assert!(offset.abs() < 1e-12, "{offset}");
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(
            pink_loudness_db(&[100.0, 200.0], &[0.0]),
            Err(LoudnessError::LengthMismatch {
                frequencies: 2,
                responses: 1
            })
        );
        assert_eq!(
            pink_loudness_db(&[200.0, 100.0], &[0.0, 0.0]),
            Err(LoudnessError::BadFrequencies)
        );
        assert_eq!(
            pink_loudness_db(&[100.0, 200.0], &[0.0, f64::NAN]),
            Err(LoudnessError::BadResponse)
        );
        assert_eq!(
            pink_loudness_db(&[5.0, 25_000.0], &[0.0, 0.0]),
            Err(LoudnessError::TooFewPoints)
        );
    }
}
