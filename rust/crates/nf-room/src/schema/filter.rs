use super::{RoomProfileError, MAX_ROOM_BOOST_DB, MAX_ROOM_CUT_DB, MAX_ROOM_FILTER_BANDS};
use nf_eq::FilterKind;
use serde::{Deserialize, Serialize};

/// Filter family. R1 is IIR-only; the field leaves room for FIR later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoomFilterKind {
    /// Minimum-phase IIR peaking/shelf stages.
    Iir,
}

/// One IIR band in a room profile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomFilterBand {
    /// Filter type from the engine vocabulary (peaking for R1).
    pub kind: FilterKind,
    /// Centre frequency in Hz.
    pub hz: f32,
    /// Gain in dB.
    pub gain_db: f32,
    /// Q.
    pub q: f32,
    /// Channel this band applies to. Older profiles default to `both`.
    #[serde(default = "channel_both")]
    pub channel: nf_eq::Channel,
}

fn channel_both() -> nf_eq::Channel {
    nf_eq::Channel::Both
}

impl RoomFilterBand {
    pub(crate) fn validate(&self, index: usize) -> Result<(), RoomProfileError> {
        if !self.hz.is_finite() || !(1.0..=24_000.0).contains(&self.hz) {
            return Err(RoomProfileError::InvalidBand {
                index,
                message: "frequency must be finite and between 1 and 24000 Hz",
            });
        }
        if !self.gain_db.is_finite()
            || self.gain_db < -MAX_ROOM_CUT_DB
            || self.gain_db > MAX_ROOM_BOOST_DB
        {
            return Err(RoomProfileError::InvalidBand {
                index,
                message: "gain must be within -12..+6 dB",
            });
        }
        if !self.q.is_finite() || !(0.1..=18.0).contains(&self.q) {
            return Err(RoomProfileError::InvalidBand {
                index,
                message: "Q must be between 0.1 and 18",
            });
        }
        Ok(())
    }
}

/// The room-correction filter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomFilter {
    /// Filter family.
    pub kind: RoomFilterKind,
    /// Sample rate the filter was designed for.
    pub sample_rate: u32,
    /// Bands, at most [`MAX_ROOM_FILTER_BANDS`].
    #[serde(default)]
    pub bands: Vec<RoomFilterBand>,
    /// Headroom preamp in dB (normally non-positive).
    #[serde(default)]
    pub preamp_db: f32,
}

impl RoomFilter {
    pub(crate) fn validate(&self) -> Result<(), RoomProfileError> {
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(RoomProfileError::InvalidSampleRate(self.sample_rate));
        }
        if self.bands.len() > MAX_ROOM_FILTER_BANDS {
            return Err(RoomProfileError::InvalidBand {
                index: MAX_ROOM_FILTER_BANDS,
                message: "too many bands (maximum 16)",
            });
        }
        for (index, band) in self.bands.iter().enumerate() {
            band.validate(index)?;
        }
        if !self.preamp_db.is_finite() || !(-24.0..=24.0).contains(&self.preamp_db) {
            return Err(RoomProfileError::InvalidCap {
                field: "filter.preampDb",
                value: self.preamp_db,
            });
        }
        Ok(())
    }
}

/// Index of one listening position inside a room profile.
///
/// Older single-IR profiles have no index; `positions` is optional so they
/// still load. A new survey writes one entry per measured position with the
/// per-channel measurement ids that belong to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomPositionIndex {
    /// Stable position id, for example `p0`.
    pub id: String,
    /// Human label, for example `Point 1`.
    #[serde(default)]
    pub label: String,
    /// Channel labels measured at this position (`L`, `R`).
    #[serde(default)]
    pub channels: Vec<String>,
    /// Measurement ids stored in [`RoomProfile::measurements`].
    #[serde(default)]
    pub measurements: Vec<String>,
}

/// Verification summary recorded after the corrected-path measurement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomVerification {
    /// 1/3-octave RMS deviation from target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deviation_rms_db: Option<f32>,
    /// Optional measurement timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_at: Option<String>,
}

impl RoomVerification {
    pub(crate) fn validate(&self) -> Result<(), RoomProfileError> {
        if let Some(deviation) = self.deviation_rms_db {
            if !deviation.is_finite() || deviation < 0.0 {
                return Err(RoomProfileError::NonFinite("verification.deviationRmsDb"));
            }
        }
        Ok(())
    }
}
