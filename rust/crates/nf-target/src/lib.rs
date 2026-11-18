//! Neutrafi's authored **Preference** target curve.
//!
//! This crate deliberately contains no published Harman, AutoEq or third-party
//! curve points. The curve is generated at runtime from Neutrafi's own
//! parametric stages, following the product decision in
//! `the licence policy` §A:
//!
//! | Stage | Filter | Frequency | Q | Default |
//! |---|---|---:|---:|---:|
//! | Bass | low shelf | 105 Hz | 0.707 | +6 dB |
//! | Tilt | high shelf | 1 kHz | 0.5 | −6 dB at 20 kHz |
//! | Treble | high shelf | 10 kHz | 0.707 | 0 dB |
//! | Ear gain | broad bell | 3 kHz | 0.9 | +4 dB, fixed placeholder |
//!
//! The complete curve is normalised to 0 dB at 1 kHz. The tilt stage is
//! calibrated so that its own response at 20 kHz relative to 1 kHz equals
//! [`TargetParams::tilt_db_at_20k`]. The summed curve at 20 kHz also includes
//! the (small) tail of the ear-gain stage and any treble shelf, so it is not
//! exactly equal to the tilt value; the documented tilt endpoint refers to the
//! tilt stage.
//!
//! **Acoustic validation pending.** The +4 dB ear-gain stage is a placeholder
//! for preference research; one target cannot be lab-accurate across 711, 5128
//! and KEMAR rigs. UI copy must call the result "preference, not lab-accurate".
//! The magnitude is configurable through [`TargetShape`] for future rig-specific
//! baselines; the default matches the product brief.
//!
//! The sliders are validated in the ranges used by the UI:
//! bass −6…+12 dB, tilt −12…+6 dB at 20 kHz, treble −6…+6 dB.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Bass shelving frequency.
pub const BASS_SHELF_HZ: f64 = 105.0;
/// Bass shelf Q. A broad shelf keeps the transition smooth.
pub const BASS_SHELF_Q: f64 = 0.707;
/// Tilt shelf frequency (the 0 dB anchor of the tilt stage before normalisation).
pub const TILT_SHELF_HZ: f64 = 1_000.0;
/// Tilt shelf Q.
pub const TILT_SHELF_Q: f64 = 0.5;
/// Treble shelving frequency.
pub const TREBLE_SHELF_HZ: f64 = 10_000.0;
/// Treble shelf Q.
pub const TREBLE_SHELF_Q: f64 = 0.707;
/// Centre of the fixed ear-gain placeholder.
pub const EAR_GAIN_HZ: f64 = 3_000.0;
/// Ear-gain bell Q.
pub const EAR_GAIN_Q: f64 = 0.9;
/// Default ear-gain magnitude, pending acoustic validation.
pub const EAR_GAIN_DB: f64 = 4.0;
/// Lower bound for a configurable ear-gain magnitude.
pub const MIN_EAR_GAIN_DB: f64 = 0.0;
/// Upper bound for a configurable ear-gain magnitude.
pub const MAX_EAR_GAIN_DB: f64 = 12.0;

/// Curve normalisation anchor.
pub const REFERENCE_HZ: f64 = 1_000.0;
/// Frequency at which the tilt parameter is specified.
pub const TILT_REFERENCE_HZ: f64 = 20_000.0;

/// Lowest frequency the target is defined for.
pub const MIN_FREQ_HZ: f64 = 20.0;
/// Highest frequency the target is defined for.
pub const MAX_FREQ_HZ: f64 = 20_000.0;

/// Bass slider lower bound.
pub const MIN_BASS_DB: f64 = -6.0;
/// Bass slider upper bound.
pub const MAX_BASS_DB: f64 = 12.0;
/// Tilt slider lower bound (a downward tilt at 20 kHz).
pub const MIN_TILT_DB: f64 = -12.0;
/// Tilt slider upper bound.
pub const MAX_TILT_DB: f64 = 6.0;
/// Treble slider lower bound.
pub const MIN_TREBLE_DB: f64 = -6.0;
/// Treble slider upper bound.
pub const MAX_TREBLE_DB: f64 = 6.0;

/// Validation failure for a target parameter set.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TargetError {
    #[error("{field} must be finite (got {value})")]
    NotFinite { field: &'static str, value: f64 },
    #[error("{field} must be between {min} and {max} dB (got {value})")]
    OutOfRange {
        field: &'static str,
        value: f64,
        min: f64,
        max: f64,
    },
}

/// The three user-facing preference sliders.
///
/// Stored in a Profile document as `tone.target.params`. All values are in dB.
/// Defaults are the **Preference** preset: bass +6, tilt −6, treble 0.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetParams {
    /// Low-shelf gain at 105 Hz.
    #[serde(default = "default_bass_db")]
    pub bass_db: f64,
    /// High-shelf tilt at 20 kHz, anchored at 1 kHz.
    #[serde(default = "default_tilt_db")]
    pub tilt_db_at_20k: f64,
    /// High-shelf gain at 10 kHz.
    #[serde(default = "default_treble_db")]
    pub treble_db: f64,
}

fn default_bass_db() -> f64 {
    6.0
}

fn default_tilt_db() -> f64 {
    -6.0
}

fn default_treble_db() -> f64 {
    0.0
}

impl Default for TargetParams {
    fn default() -> Self {
        Self {
            bass_db: default_bass_db(),
            tilt_db_at_20k: default_tilt_db(),
            treble_db: default_treble_db(),
        }
    }
}

impl TargetParams {
    /// Validate all three sliders against the published product ranges.
    pub fn validate(&self) -> Result<(), TargetError> {
        validate_range("bass_db", self.bass_db, MIN_BASS_DB, MAX_BASS_DB)?;
        validate_range(
            "tilt_db_at_20k",
            self.tilt_db_at_20k,
            MIN_TILT_DB,
            MAX_TILT_DB,
        )?;
        validate_range("treble_db", self.treble_db, MIN_TREBLE_DB, MAX_TREBLE_DB)
    }

    /// Clamp every slider into its supported range. The curve functions use
    /// this so an out-of-range value from a stale UI cannot produce a wild
    /// response; call [`TargetParams::validate`] when an error is preferable.
    pub fn clamped(&self) -> Self {
        Self {
            bass_db: clamp_finite(self.bass_db, MIN_BASS_DB, MAX_BASS_DB),
            tilt_db_at_20k: clamp_finite(self.tilt_db_at_20k, MIN_TILT_DB, MAX_TILT_DB),
            treble_db: clamp_finite(self.treble_db, MIN_TREBLE_DB, MAX_TREBLE_DB),
        }
    }
}

/// Named presets exposed by the target card picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TargetPreset {
    /// The default Neutrafi curve.
    #[default]
    Preference,
    /// A literal 0 dB curve, including no ear-gain placeholder.
    Flat,
    /// A softer version of the default tilt.
    GentleTilt,
    /// More low-frequency shelf than the default.
    BassForward,
}

impl TargetPreset {
    /// Slider values for this preset.
    pub fn params(self) -> TargetParams {
        match self {
            Self::Preference => TargetParams::default(),
            Self::Flat => TargetParams {
                bass_db: 0.0,
                tilt_db_at_20k: 0.0,
                treble_db: 0.0,
            },
            Self::GentleTilt => TargetParams {
                bass_db: 3.0,
                tilt_db_at_20k: -3.0,
                treble_db: 0.0,
            },
            Self::BassForward => TargetParams {
                bass_db: 9.0,
                tilt_db_at_20k: -6.0,
                treble_db: 0.0,
            },
        }
    }

    /// Shape for this preset. Only [`TargetPreset::Flat`] disables the
    /// ear-gain placeholder; the other presets keep the documented default.
    pub fn shape(self) -> TargetShape {
        match self {
            Self::Flat => TargetShape { ear_gain_db: 0.0 },
            Self::Preference | Self::GentleTilt | Self::BassForward => TargetShape::default(),
        }
    }

    /// Human label for UI copy. Kept here so CLI and UI agree.
    pub fn label(self) -> &'static str {
        match self {
            Self::Preference => "Preference",
            Self::Flat => "Flat",
            Self::GentleTilt => "Gentle tilt",
            Self::BassForward => "Bass-forward",
        }
    }

    /// Convenience: this preset's response at one frequency.
    pub fn response_db(self, frequency_hz: f64) -> f64 {
        response_db_with_shape(&self.params(), &self.shape(), frequency_hz)
    }
}

/// Shape parameters outside the three sliders.
///
/// The ear-gain magnitude is configurable for future rig-specific validation;
/// it is not exposed as a user slider in v1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetShape {
    /// Gain of the broad 3 kHz ear-gain bell in dB.
    #[serde(default = "default_ear_gain_db")]
    pub ear_gain_db: f64,
}

fn default_ear_gain_db() -> f64 {
    EAR_GAIN_DB
}

impl Default for TargetShape {
    fn default() -> Self {
        Self {
            ear_gain_db: default_ear_gain_db(),
        }
    }
}

impl TargetShape {
    /// Validate the ear-gain magnitude.
    pub fn validate(&self) -> Result<(), TargetError> {
        validate_range(
            "ear_gain_db",
            self.ear_gain_db,
            MIN_EAR_GAIN_DB,
            MAX_EAR_GAIN_DB,
        )
    }

    /// Clamp the ear-gain magnitude into its supported range.
    pub fn clamped(&self) -> Self {
        Self {
            ear_gain_db: clamp_finite(self.ear_gain_db, MIN_EAR_GAIN_DB, MAX_EAR_GAIN_DB),
        }
    }
}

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
    let tilt = high_shelf_db(frequency, TILT_SHELF_HZ, tilt_gain_db, TILT_SHELF_Q)
        - high_shelf_db(REFERENCE_HZ, TILT_SHELF_HZ, tilt_gain_db, TILT_SHELF_Q);

    let treble = high_shelf_db(frequency, TREBLE_SHELF_HZ, params.treble_db, TREBLE_SHELF_Q)
        - high_shelf_db(
            REFERENCE_HZ,
            TREBLE_SHELF_HZ,
            params.treble_db,
            TREBLE_SHELF_Q,
        );

    let ear = peaking_db(frequency, EAR_GAIN_HZ, shape.ear_gain_db, EAR_GAIN_Q)
        - peaking_db(REFERENCE_HZ, EAR_GAIN_HZ, shape.ear_gain_db, EAR_GAIN_Q);

    bass + tilt + treble + ear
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

fn validate_range(field: &'static str, value: f64, min: f64, max: f64) -> Result<(), TargetError> {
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

fn clamp_finite(value: f64, min: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn params(bass: f64, tilt: f64, treble: f64) -> TargetParams {
        TargetParams {
            bass_db: bass,
            tilt_db_at_20k: tilt,
            treble_db: treble,
        }
    }

    #[test]
    fn default_curve_is_zero_at_one_khz_and_has_the_documented_shape() {
        let p = TargetParams::default();
        assert!(response_db(&p, REFERENCE_HZ).abs() < 1e-9);
        let bass = response_db(&p, 20.0);
        assert!(bass > 10.0, "default 20 Hz response {bass}");
        let presence = response_db(&p, 3_000.0);
        let without_ear = response_db_with_shape(&p, &TargetShape { ear_gain_db: 0.0 }, 3_000.0);
        assert!(
            presence - without_ear > 3.0,
            "ear-gain contribution at 3 kHz: {presence} vs {without_ear}"
        );
        let high = response_db(&p, 20_000.0);
        assert!(
            (-7.0..=-5.5).contains(&high),
            "default 20 kHz response {high}"
        );
    }

    #[test]
    fn every_preset_is_zero_at_one_khz() {
        for preset in [
            TargetPreset::Preference,
            TargetPreset::Flat,
            TargetPreset::GentleTilt,
            TargetPreset::BassForward,
        ] {
            let value = preset.response_db(REFERENCE_HZ);
            assert!(value.abs() < 1e-9, "{preset:?} 1 kHz response {value}");
        }
    }

    #[test]
    fn flat_preset_is_literally_flat() {
        for frequency in [20.0, 100.0, 1_000.0, 3_000.0, 10_000.0, 20_000.0] {
            let value = TargetPreset::Flat.response_db(frequency);
            assert!(value.abs() < 1e-9, "flat {frequency} Hz response {value}");
        }
    }

    #[test]
    fn tilt_stage_hits_its_20k_parameter() {
        for tilt in [MIN_TILT_DB, -9.0, -6.0, -3.0, 0.0, 3.0, MAX_TILT_DB] {
            let p = params(0.0, tilt, 0.0);
            let shape = TargetShape { ear_gain_db: 0.0 };
            let value = response_db_with_shape(&p, &shape, TILT_REFERENCE_HZ);
            assert!(
                (value - tilt).abs() < 0.01,
                "tilt {tilt} produced {value} at 20 kHz"
            );
        }
    }

    #[test]
    fn ear_gain_magnitude_is_configurable() {
        let p = TargetParams {
            bass_db: 0.0,
            tilt_db_at_20k: 0.0,
            treble_db: 0.0,
        };
        let off = response_db_with_shape(&p, &TargetShape { ear_gain_db: 0.0 }, 3_000.0);
        let default = response_db_with_shape(&p, &TargetShape::default(), 3_000.0);
        let hot = response_db_with_shape(&p, &TargetShape { ear_gain_db: 8.0 }, 3_000.0);
        assert!(off.abs() < 1e-9);
        assert!(default > off + 3.0);
        assert!(hot > default + 3.0);
    }

    #[test]
    fn sample_preserves_length_and_order() {
        let points = [20.0, 100.0, 1_000.0, 20_000.0];
        let values = sample(&TargetParams::default(), &points);
        assert_eq!(values.len(), points.len());
        assert!(values[1] > values[2]);
        assert!(values[2] > values[3]);
        assert!(values.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn slider_ranges_are_enforced() {
        TargetParams::default().validate().unwrap();
        params(MIN_BASS_DB, MIN_TILT_DB, MIN_TREBLE_DB)
            .validate()
            .unwrap();
        params(MAX_BASS_DB, MAX_TILT_DB, MAX_TREBLE_DB)
            .validate()
            .unwrap();

        assert!(params(MAX_BASS_DB + 0.1, 0.0, 0.0).validate().is_err());
        assert!(params(MIN_BASS_DB - 0.1, 0.0, 0.0).validate().is_err());
        assert!(params(0.0, MAX_TILT_DB + 0.1, 0.0).validate().is_err());
        assert!(params(0.0, MIN_TILT_DB - 0.1, 0.0).validate().is_err());
        assert!(params(0.0, 0.0, MAX_TREBLE_DB + 0.1).validate().is_err());
        assert!(params(0.0, 0.0, MIN_TREBLE_DB - 0.1).validate().is_err());
        assert!(params(f64::NAN, 0.0, 0.0).validate().is_err());
        assert!(params(0.0, f64::INFINITY, 0.0).validate().is_err());
    }

    #[test]
    fn clamped_params_stay_in_range_and_non_finite_becomes_zero() {
        let clamped = params(99.0, -99.0, f64::NAN).clamped();
        assert_eq!(clamped.bass_db, MAX_BASS_DB);
        assert_eq!(clamped.tilt_db_at_20k, MIN_TILT_DB);
        assert_eq!(clamped.treble_db, 0.0);
        clamped.validate().unwrap();
    }

    #[test]
    fn non_finite_frequency_is_safe() {
        assert_eq!(response_db(&TargetParams::default(), f64::NAN), 0.0);
        assert_eq!(response_db(&TargetParams::default(), f64::INFINITY), 0.0);
    }

    #[test]
    fn presets_are_labelled_and_distinct() {
        assert_eq!(TargetPreset::default(), TargetPreset::Preference);
        assert_eq!(TargetPreset::Preference.label(), "Preference");
        assert!(
            TargetPreset::BassForward.response_db(20.0)
                > TargetPreset::GentleTilt.response_db(20.0)
        );
        assert!(
            TargetPreset::GentleTilt.response_db(20_000.0)
                > TargetPreset::Preference.response_db(20_000.0)
        );
    }

    proptest! {
        #[test]
        fn curve_is_zero_at_the_reference_for_any_slider_position(
            bass in -6.0f64..12.0,
            tilt in -12.0f64..6.0,
            treble in -6.0f64..6.0,
        ) {
            let value = response_db(&params(bass, tilt, treble), REFERENCE_HZ);
            prop_assert!(value.abs() < 1e-9, "1 kHz response {value}");
        }

        #[test]
        fn bass_shelf_is_monotonic(
            bass_a in -6.0f64..12.0,
            bass_b in -6.0f64..12.0,
            tilt in -12.0f64..6.0,
            treble in -6.0f64..6.0,
        ) {
            let (low, high) = if bass_a <= bass_b { (bass_a, bass_b) } else { (bass_b, bass_a) };
            let a = response_db(&params(low, tilt, treble), 20.0);
            let b = response_db(&params(high, tilt, treble), 20.0);
            prop_assert!(b >= a - 1e-9, "bass {low}->{high}: {a} then {b}");
        }

        #[test]
        fn tilt_shelf_is_monotonic(
            tilt_a in -12.0f64..6.0,
            tilt_b in -12.0f64..6.0,
            bass in -6.0f64..12.0,
            treble in -6.0f64..6.0,
        ) {
            let (low, high) = if tilt_a <= tilt_b { (tilt_a, tilt_b) } else { (tilt_b, tilt_a) };
            let a = response_db(&params(bass, low, treble), 20_000.0);
            let b = response_db(&params(bass, high, treble), 20_000.0);
            prop_assert!(b >= a - 1e-9, "tilt {low}->{high}: {a} then {b}");
        }

        #[test]
        fn treble_shelf_is_monotonic(
            treble_a in -6.0f64..6.0,
            treble_b in -6.0f64..6.0,
            bass in -6.0f64..12.0,
            tilt in -12.0f64..6.0,
        ) {
            let (low, high) = if treble_a <= treble_b { (treble_a, treble_b) } else { (treble_b, treble_a) };
            let a = response_db(&params(bass, tilt, low), 20_000.0);
            let b = response_db(&params(bass, tilt, high), 20_000.0);
            prop_assert!(b >= a - 1e-9, "treble {low}->{high}: {a} then {b}");
        }

        #[test]
        fn response_is_finite_across_the_band(
            bass in -6.0f64..12.0,
            tilt in -12.0f64..6.0,
            treble in -6.0f64..6.0,
            frequency in 1.0f64..20_000.0,
        ) {
            let value = response_db(&params(bass, tilt, treble), frequency);
            prop_assert!(value.is_finite());
            prop_assert!(value.abs() < 30.0, "implausible response {value}");
        }
    }
}
