use serde::{Deserialize, Serialize};

use super::{
    clamp_finite, response_db_with_shape, validate_range, TargetError, EAR_GAIN_DB, MAX_BASS_DB,
    MAX_EAR_GAIN_DB, MAX_TILT_DB, MAX_TREBLE_DB, MIN_BASS_DB, MIN_EAR_GAIN_DB, MIN_TILT_DB,
    MIN_TREBLE_DB,
};

/// The three user-facing preference sliders.
///
/// Stored in a Profile document as `eq.target.params`. All values are in dB.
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
    /// A softer version of the default tilt. It keeps the same 1 kHz anchor
    /// and only acts above 1 kHz; its stage gain at 20 kHz is −3 dB.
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
