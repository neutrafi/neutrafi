use std::f64::consts::PI;

use super::{
    TargetError, BASS_SHELF_HZ, BASS_SHELF_Q, EAR_GAIN_GATE_END_HZ, EAR_GAIN_GATE_START_HZ,
    EAR_GAIN_HZ, EAR_GAIN_Q, MAX_FREQ_HZ, MIN_FREQ_HZ, REFERENCE_HZ, TILT_GATE_END_HZ,
    TILT_GATE_START_HZ, TILT_REFERENCE_HZ, TILT_SHELF_HZ, TILT_SHELF_Q, TREBLE_SHELF_HZ,
    TREBLE_SHELF_Q,
};
use crate::params::{TargetParams, TargetShape};

/// Magnitude response of the target curve in dB at `frequency_hz`.
///
/// The result is normalised to 0 dB at 1 kHz. Frequencies are clamped to
/// [`MIN_FREQ_HZ`]…[`MAX_FREQ_HZ`]; non-finite input returns 0 dB.
pub fn response_db(params: &TargetParams, frequency_hz: f64) -> f64 {
    response_db_with_shape(params, &TargetShape::default(), frequency_hz)
}

/// Magnitude response with an explicit [`TargetShape`].
pub fn response_db_with_shape(
    params: &TargetParams,
    shape: &TargetShape,
    frequency_hz: f64,
) -> f64 {
    if !frequency_hz.is_finite() {
        return 0.0;
    }
    let params = params.clamped();
    let shape = shape.clamped();
    let frequency = frequency_hz.clamp(MIN_FREQ_HZ, MAX_FREQ_HZ);
    let value = raw_response_db(&params, &shape, frequency);
    let reference = raw_response_db(&params, &shape, REFERENCE_HZ);
    value - reference
}

/// What a headphone should measure at an ear simulator, in dB relative to 1 kHz.
///
/// The ear's own response to sound from all directions, with +6 dB of bass and
/// a tilt of -3 dB at 20 kHz. Not a room target and not the Preference Target:
/// only the difference to a measured headphone uses it.
pub fn headphone_reference_db(frequency_hz: f64) -> f64 {
    let taste = TargetParams {
        bass_db: 6.0,
        tilt_db_at_20k: -3.0,
        treble_db: 0.0,
    };
    if !frequency_hz.is_finite() {
        return 0.0;
    }
    let frequency = frequency_hz.clamp(MIN_FREQ_HZ, MAX_FREQ_HZ);
    response_db_with_shape(&taste, &TargetShape { ear_gain_db: 0.0 }, frequency)
        + ear_response_db(frequency)
        - ear_response_db(REFERENCE_HZ)
}

/// Neutrafi's own filters for the resonances of the ear. From 30 Hz to 16 kHz
/// they stay within 0.7 dB of the diffuse-field response in ISO 11904-1.
fn ear_response_db(frequency: f64) -> f64 {
    high_shelf_db(frequency, 300.0, 1.5, 0.5)
        + peaking_db(frequency, 2_800.0, 13.0, 1.0)
        + peaking_db(frequency, 9_000.0, 8.5, 0.8)
        + high_shelf_db(frequency, 8_000.0, -6.0, 0.707)
}

/// Evaluate the curve at the supplied frequencies.
pub fn sample(params: &TargetParams, points: &[f64]) -> Vec<f64> {
    sample_with_shape(params, &TargetShape::default(), points)
}

/// Evaluate the curve with an explicit shape at the supplied frequencies.
pub fn sample_with_shape(params: &TargetParams, shape: &TargetShape, points: &[f64]) -> Vec<f64> {
    points
        .iter()
        .map(|point| response_db_with_shape(params, shape, *point))
        .collect()
}

fn raw_response_db(params: &TargetParams, shape: &TargetShape, frequency: f64) -> f64 {
    let bass = low_shelf_db(frequency, BASS_SHELF_HZ, params.bass_db, BASS_SHELF_Q)
        - low_shelf_db(REFERENCE_HZ, BASS_SHELF_HZ, params.bass_db, BASS_SHELF_Q);

    let tilt_gain_db = tilt_shelf_gain_db(params.tilt_db_at_20k);
    let tilt = smooth_gate(frequency, TILT_GATE_START_HZ, TILT_GATE_END_HZ)
        * (high_shelf_db(frequency, TILT_SHELF_HZ, tilt_gain_db, TILT_SHELF_Q)
            - high_shelf_db(REFERENCE_HZ, TILT_SHELF_HZ, tilt_gain_db, TILT_SHELF_Q));

    let treble = high_shelf_db(frequency, TREBLE_SHELF_HZ, params.treble_db, TREBLE_SHELF_Q)
        - high_shelf_db(
            REFERENCE_HZ,
            TREBLE_SHELF_HZ,
            params.treble_db,
            TREBLE_SHELF_Q,
        );

    let ear = smooth_gate(frequency, EAR_GAIN_GATE_START_HZ, EAR_GAIN_GATE_END_HZ)
        * (peaking_db(frequency, EAR_GAIN_HZ, shape.ear_gain_db, EAR_GAIN_Q)
            - peaking_db(REFERENCE_HZ, EAR_GAIN_HZ, shape.ear_gain_db, EAR_GAIN_Q));

    bass + tilt + treble + ear
}

/// Smooth 0→1 fade over `start`…`end` in log frequency.
///
/// Using log frequency keeps the transition perceptually even, and the
/// smoothstep has zero slope at both edges, so the gated stage never introduces
/// a kink in the curve. At and below `start` the weight is exactly 0; at and
/// above `end` it is exactly 1.
fn smooth_gate(frequency: f64, start: f64, end: f64) -> f64 {
    if frequency <= start {
        return 0.0;
    }
    if frequency >= end {
        return 1.0;
    }
    let position = (frequency / start).ln() / (end / start).ln();
    position * position * (3.0 - 2.0 * position)
}

/// A high-shelf's asymptotic gain is the requested tilt, but the shelf reaches
/// `gain / 2` at its centre. The stage is calibrated so its own response at
/// 20 kHz *relative to 1 kHz* equals the parameter exactly, independent of the
/// digital sample rate (the target is evaluated as an analogue magnitude).
fn tilt_shelf_gain_db(tilt_db_at_20k: f64) -> f64 {
    if tilt_db_at_20k == 0.0 {
        return 0.0;
    }
    let mut gain = 2.0 * tilt_db_at_20k;
    for _ in 0..8 {
        let delta = high_shelf_db(TILT_REFERENCE_HZ, TILT_SHELF_HZ, gain, TILT_SHELF_Q)
            - high_shelf_db(REFERENCE_HZ, TILT_SHELF_HZ, gain, TILT_SHELF_Q);
        if !delta.is_finite() || delta.abs() < f64::EPSILON {
            break;
        }
        let next = gain * (tilt_db_at_20k / delta);
        if !next.is_finite() || (next - gain).abs() < 1e-12 {
            gain = next;
            break;
        }
        gain = next;
    }
    gain
}

fn low_shelf_db(frequency: f64, center: f64, gain_db: f64, q: f64) -> f64 {
    if gain_db == 0.0 {
        return 0.0;
    }
    let a = 10.0_f64.powf(gain_db / 40.0);
    let sqrt_a = a.sqrt();
    let w0 = 2.0 * PI * center;
    let w = 2.0 * PI * frequency;
    let num_re = a * (a * w0 * w0 - w * w);
    let num_im = a * (sqrt_a / q) * w0 * w;
    let den_re = w0 * w0 - a * w * w;
    let den_im = (sqrt_a / q) * w0 * w;
    magnitude_db(num_re, num_im, den_re, den_im)
}

fn high_shelf_db(frequency: f64, center: f64, gain_db: f64, q: f64) -> f64 {
    if gain_db == 0.0 {
        return 0.0;
    }
    let a = 10.0_f64.powf(gain_db / 40.0);
    let sqrt_a = a.sqrt();
    let w0 = 2.0 * PI * center;
    let w = 2.0 * PI * frequency;
    let num_re = a * (w0 * w0 - a * w * w);
    let num_im = a * (sqrt_a / q) * w0 * w;
    let den_re = a * w0 * w0 - w * w;
    let den_im = (sqrt_a / q) * w0 * w;
    magnitude_db(num_re, num_im, den_re, den_im)
}

fn peaking_db(frequency: f64, center: f64, gain_db: f64, q: f64) -> f64 {
    if gain_db == 0.0 {
        return 0.0;
    }
    let a = 10.0_f64.powf(gain_db / 40.0);
    let w0 = 2.0 * PI * center;
    let w = 2.0 * PI * frequency;
    let num_re = w0 * w0 - w * w;
    let num_im = (a / q) * w0 * w;
    let den_re = w0 * w0 - w * w;
    let den_im = (1.0 / (a * q)) * w0 * w;
    magnitude_db(num_re, num_im, den_re, den_im)
}

fn magnitude_db(num_re: f64, num_im: f64, den_re: f64, den_im: f64) -> f64 {
    let num = (num_re * num_re + num_im * num_im).sqrt();
    let den = (den_re * den_re + den_im * den_im).sqrt();
    if !num.is_finite() || !den.is_finite() || den <= f64::MIN_POSITIVE {
        return 0.0;
    }
    20.0 * (num / den).log10()
}

pub(crate) fn validate_range(
    field: &'static str,
    value: f64,
    min: f64,
    max: f64,
) -> Result<(), TargetError> {
    if !value.is_finite() {
        return Err(TargetError::NotFinite { field, value });
    }
    if value < min || value > max {
        return Err(TargetError::OutOfRange {
            field,
            value,
            min,
            max,
        });
    }
    Ok(())
}

pub(crate) fn clamp_finite(value: f64, min: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        0.0
    }
}
