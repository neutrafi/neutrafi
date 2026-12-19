use super::{DesignError, DeviationMetrics, RoomBand};
use crate::analysis::fractional_octave_smoothing;
use nf_eq::{BiquadCoeffs, FilterKind};

/// Evaluate the summed peaking response of `bands` at `frequencies_hz`.
pub fn predicted_correction_db(
    bands: &[RoomBand],
    sample_rate: u32,
    frequencies_hz: &[f64],
) -> Result<Vec<f64>, DesignError> {
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(DesignError::InvalidSampleRate(sample_rate));
    }
    if frequencies_hz
        .iter()
        .any(|hz| !hz.is_finite() || *hz <= 0.0)
    {
        return Err(DesignError::NonIncreasingFrequencies);
    }
    let mut response = vec![0.0; frequencies_hz.len()];
    for band in bands {
        if !band.frequency_hz.is_finite()
            || band.frequency_hz <= 0.0
            || !band.gain_db.is_finite()
            || !band.q.is_finite()
            || band.q <= 0.0
        {
            return Err(DesignError::InvalidBand);
        }
        let coefficients = BiquadCoeffs::new(
            FilterKind::Peaking,
            sample_rate as f32,
            band.frequency_hz as f32,
            band.gain_db as f32,
            band.q as f32,
        );
        for (slot, hz) in response.iter_mut().zip(frequencies_hz.iter()) {
            *slot += f64::from(coefficients.response_db(*hz as f32, sample_rate as f32));
        }
    }
    Ok(response)
}

/// Whether both poles of a designed peaking band lie strictly inside the unit
/// circle.
///
/// The denominator is `1 + a1 z^-1 + a2 z^-2`, so the poles solve
/// `z^2 + a1 z + a2 = 0`.
pub fn band_poles_inside_unit_circle(band: &RoomBand, sample_rate: u32) -> bool {
    if !(8_000..=384_000).contains(&sample_rate)
        || !band.frequency_hz.is_finite()
        || !band.q.is_finite()
        || !band.gain_db.is_finite()
        || band.q <= 0.0
    {
        return false;
    }
    let coefficients = BiquadCoeffs::new(
        FilterKind::Peaking,
        sample_rate as f32,
        band.frequency_hz as f32,
        band.gain_db as f32,
        band.q as f32,
    );
    let a1 = coefficients.a1;
    let a2 = coefficients.a2;
    let discriminant = a1 * a1 - 4.0 * a2;
    if discriminant >= 0.0 {
        let root = discriminant.sqrt();
        let first = (-a1 + root) / 2.0;
        let second = (-a1 - root) / 2.0;
        first.abs() < 1.0 && second.abs() < 1.0
    } else {
        // Complex-conjugate poles: |z|^2 = a2.
        a2 > 0.0 && a2 < 1.0
    }
}

/// Compute 1/3-octave RMS deviation metrics for an arbitrary response.
pub fn deviation_metrics(
    frequencies_hz: &[f64],
    response_db: &[f64],
    target_db: &[f64],
) -> Result<DeviationMetrics, DesignError> {
    if frequencies_hz.len() != response_db.len() || frequencies_hz.len() != target_db.len() {
        return Err(DesignError::MismatchedLengths {
            frequencies: frequencies_hz.len(),
            measured: response_db.len(),
            target: target_db.len(),
        });
    }
    if frequencies_hz.len() < 2 {
        return Err(DesignError::TooFewPoints(frequencies_hz.len()));
    }
    let smoothed_response = fractional_octave_smoothing(frequencies_hz, response_db, 3.0)?;
    let smoothed_target = fractional_octave_smoothing(frequencies_hz, target_db, 3.0)?;
    let difference: Vec<f64> = smoothed_response
        .iter()
        .zip(smoothed_target.iter())
        .map(|(response, target)| response - target)
        .collect();
    let rms_20_200 = rms_in_band(frequencies_hz, &difference, 20.0, 200.0);
    let rms_200_10k = rms_in_band(frequencies_hz, &difference, 200.0, 10_000.0);
    let rms_100_300 = rms_in_band(frequencies_hz, &difference, 100.0, 300.0);
    let max_abs_db = difference
        .iter()
        .map(|value| value.abs())
        .fold(0.0_f64, f64::max);
    Ok(DeviationMetrics {
        rms_20_200_db: rms_20_200,
        rms_200_10k_db: rms_200_10k,
        rms_100_300_db: rms_100_300,
        max_abs_db,
    })
}

fn rms_in_band(frequencies_hz: &[f64], values: &[f64], low_hz: f64, high_hz: f64) -> f64 {
    let mut sum = 0.0;
    let mut count = 0_usize;
    for (hz, value) in frequencies_hz.iter().zip(values.iter()) {
        if *hz >= low_hz && *hz <= high_hz && value.is_finite() {
            sum += value * value;
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        (sum / count as f64).sqrt()
    }
}
