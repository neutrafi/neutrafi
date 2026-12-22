use super::{RoomProfileError, MAX_ROOM_BOOST_DB, MAX_ROOM_CUT_DB};
use serde::{Deserialize, Serialize};

/// A point in the target curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomTargetPoint {
    /// Frequency in Hz.
    pub hz: f64,
    /// Relative level in dB.
    pub db: f64,
}

/// Target and design caps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomTarget {
    /// Target curve, normally 1/48-octave, 0 dB at the mean of 500 Hz to 2 kHz.
    pub curve: Vec<RoomTargetPoint>,
    /// Maximum positive gain allowed, in dB.
    #[serde(default = "default_max_boost")]
    pub max_boost_db: f32,
    /// Maximum cut magnitude allowed, in dB (positive number).
    #[serde(default = "default_max_cut")]
    pub max_cut_db: f32,
    /// Smoothing in octaves, for example 1/6 ≈ 0.167.
    #[serde(default = "default_smoothing")]
    pub smoothing_octaves: f32,
}

fn default_max_boost() -> f32 {
    MAX_ROOM_BOOST_DB
}
fn default_max_cut() -> f32 {
    MAX_ROOM_CUT_DB
}
fn default_smoothing() -> f32 {
    1.0 / 6.0
}

impl RoomTarget {
    pub(crate) fn validate(&self) -> Result<(), RoomProfileError> {
        if self.curve.is_empty() {
            return Err(RoomProfileError::EmptyField("target.curve"));
        }
        if !(0.0..=MAX_ROOM_BOOST_DB).contains(&self.max_boost_db) {
            return Err(RoomProfileError::InvalidCap {
                field: "target.maxBoostDb",
                value: self.max_boost_db,
            });
        }
        if !(0.0..=MAX_ROOM_CUT_DB).contains(&self.max_cut_db) {
            return Err(RoomProfileError::InvalidCap {
                field: "target.maxCutDb",
                value: self.max_cut_db,
            });
        }
        if !self.smoothing_octaves.is_finite() || !(0.001..=2.0).contains(&self.smoothing_octaves) {
            return Err(RoomProfileError::NonFinite("target.smoothingOctaves"));
        }
        for pair in self.curve.windows(2) {
            if pair[1].hz <= pair[0].hz {
                return Err(RoomProfileError::CurveNotIncreasing);
            }
        }
        if self.curve.iter().any(|point| {
            !point.hz.is_finite()
                || !point.db.is_finite()
                || !(1.0..=1_000_000.0).contains(&point.hz)
        }) {
            return Err(RoomProfileError::NonFinite("target.curve"));
        }
        Ok(())
    }
}
