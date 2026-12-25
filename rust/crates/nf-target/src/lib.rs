//! Neutrafi's authored **Preference** target curve.
//!
//! This crate deliberately contains no published Harman, AutoEq or third-party
//! curve points. The curve is generated at runtime from Neutrafi's own
//! parametric stages:
//!
//! | Stage | Filter | Frequency | Q | Default |
//! |---|---|---:|---:|---:|
//! | Bass | low shelf | 105 Hz | 0.707 | +6 dB |
//! | Tilt | high shelf, gated above 1 kHz | 1 kHz | 0.5 | −6 dB at 20 kHz |
//! | Treble | high shelf | 10 kHz | 0.707 | 0 dB |
//! | Ear gain | broad bell, rolled off below 1 kHz | 3 kHz | 0.9 | +4 dB, fixed placeholder |
//!
//! The complete curve is normalised to 0 dB at 1 kHz. The tilt stage is
//! calibrated so that its own response at 20 kHz relative to 1 kHz equals
//! [`TargetParams::tilt_db_at_20k`]. The summed curve at 20 kHz also includes
//! the (small) tail of the ear-gain stage and any treble shelf, so it is not
//! exactly equal to the tilt value; the documented tilt endpoint refers to the
//! tilt stage.
//!
//! The tilt stage only acts **above** the 1 kHz anchor. Its magnitude is faded
//! in with a smooth (log-frequency smoothstep) transition between
//! [`TILT_GATE_START_HZ`] and [`TILT_GATE_END_HZ`], so it is exactly 0 dB at
//! 1 kHz and below, and reaches its full 20 kHz value. The 3 kHz ear-gain bell
//! is likewise rolled off below 1 kHz ([`EAR_GAIN_GATE_START_HZ`]); otherwise
//! its lower skirt would subtract about 0.6 dB at 20 Hz from the bass shelf.
//! With the default Preference parameters the 20 Hz response is therefore the
//! 105 Hz shelf alone, about +6 dB, instead of the ~+11.4 dB produced when the
//! tilt was applied full-band.
//!
//! **Acoustic validation pending.** The +4 dB ear-gain stage is a placeholder
//! for preference research; one target cannot be lab-accurate across 711, 5128
//! and KEMAR rigs. UI copy must call the result "preference, not lab-accurate".
//! The magnitude is configurable through [`TargetShape`] for future rig-specific
//! baselines; the default values are listed above.
//!
//! [`headphone_reference_db`] is another curve: what a headphone should measure
//! at an ear simulator. It has a full ear response instead of the placeholder.
//!
//! The sliders are validated in the ranges used by the UI:
//! bass −6…+12 dB, tilt −12…+6 dB at 20 kHz, treble −6…+6 dB.

pub mod curve_file;
pub mod room;

mod params;
mod response;
#[cfg(test)]
mod tests;

pub use params::{TargetParams, TargetPreset, TargetShape};
use response::{clamp_finite, validate_range};
pub use response::{
    headphone_reference_db, response_db, response_db_with_shape, sample, sample_with_shape,
};

/// Bass shelving frequency.
pub const BASS_SHELF_HZ: f64 = 105.0;
/// Bass shelf Q. A broad shelf keeps the transition smooth.
pub const BASS_SHELF_Q: f64 = 0.707;
/// Tilt shelf frequency and the 0 dB anchor of the tilt stage. The stage is
/// faded in above this frequency (see [`TILT_GATE_START_HZ`]), so it does not
/// change the bass shelf below.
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
/// Lower edge of the tilt stage's smooth fade-in. The tilt is flat below this.
pub const TILT_GATE_START_HZ: f64 = REFERENCE_HZ;
/// Upper edge of the tilt stage's fade-in. The tilt is at full strength here
/// and above, so its 20 kHz calibration is unaffected.
pub const TILT_GATE_END_HZ: f64 = 4_000.0;
/// Lower edge of the ear-gain stage's low-frequency roll-off.
pub const EAR_GAIN_GATE_START_HZ: f64 = 500.0;
/// Upper edge of the ear-gain roll-off: at and above 1 kHz the bell is at full
/// strength, so the presence region is unchanged.
pub const EAR_GAIN_GATE_END_HZ: f64 = REFERENCE_HZ;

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
    #[error("custom curve: {0}")]
    CustomCurve(#[from] curve_file::CurveFileError),
}
