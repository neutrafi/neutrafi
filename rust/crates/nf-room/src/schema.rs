//! Versioned room-profile document types for the R1 integration.
//!
//! This is deliberately a **separate** document from the `nf-profile` crate's `Profile` document:
//! profiles reference room data by id/path/hash, while a room profile owns the
//! measurements, target, filter and verification. The document is versioned so a
//! newer file is rejected rather than silently reinterpreted.
//!
//! IRs, microphone files and other sidecars are referenced by a relative path
//! plus SHA-256. Audio blobs never live in JSON, and absolute/escaping paths are
//! rejected.

use nf_eq::FilterKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Component, Path};

/// Current schema version.
pub const ROOM_PROFILE_SCHEMA_VERSION: u32 = 1;
/// Document kind marker.
pub const ROOM_PROFILE_KIND: &str = "neutrafi.roomProfile";
/// Maximum IIR bands in an R1 room filter.
pub const MAX_ROOM_FILTER_BANDS: usize = 16;
/// Room-correction boost cap.
pub const MAX_ROOM_BOOST_DB: f32 = 6.0;
/// Room-correction cut cap (positive magnitude).
pub const MAX_ROOM_CUT_DB: f32 = 12.0;

/// The audio device binding stored in a room profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDevice {
    /// `macos`, `windows` or `linux`.
    pub platform: String,
    /// Core Audio/WASAPI/PipeWire device UID.
    pub uid: String,
    /// Sample rate the filter was designed for.
    pub sample_rate: u32,
    /// Channel labels, for example `["L", "R"]`.
    #[serde(default)]
    pub channel_map: Vec<String>,
}

impl RoomDevice {
    fn validate(&self) -> Result<(), RoomProfileError> {
        if self.platform.trim().is_empty() {
            return Err(RoomProfileError::EmptyField("device.platform"));
        }
        if self.uid.trim().is_empty() {
            return Err(RoomProfileError::EmptyField("device.uid"));
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(RoomProfileError::InvalidSampleRate(self.sample_rate));
        }
        if self.channel_map.is_empty() {
            return Err(RoomProfileError::EmptyField("device.channelMap"));
        }
        if self
            .channel_map
            .iter()
            .any(|channel| channel.trim().is_empty())
        {
            return Err(RoomProfileError::EmptyField("device.channelMap"));
        }
        Ok(())
    }
}

/// A relative sidecar path plus its content hash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSidecar {
    /// Relative path from the room profile directory.
    pub path: String,
    /// SHA-256 of the sidecar's bytes, 64 hex characters.
    pub sha256: String,
}

impl RoomSidecar {
    fn validate(&self, field: &'static str) -> Result<(), RoomProfileError> {
        validate_relative_path(field, &self.path)?;
        validate_sha256(field, &self.sha256)
    }
}

/// The microphone and optional calibration file used for the measurements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMicRef {
    /// Model name, for example "UMIK-1".
    pub model: String,
    /// Serial number, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    /// `0`, `90`, `30` or `custom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<String>,
    /// Calibration sidecar, when one was applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration: Option<RoomSidecar>,
}

impl RoomMicRef {
    fn validate(&self) -> Result<(), RoomProfileError> {
        if self.model.trim().is_empty() {
            return Err(RoomProfileError::EmptyField("mic.model"));
        }
        if let Some(calibration) = &self.calibration {
            calibration.validate("mic.calibration")?;
        }
        Ok(())
    }
}

/// Left or right measurement channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoomChannel {
    /// Left channel.
    Left,
    /// Right channel.
    Right,
}

/// One measured impulse response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMeasurement {
    /// Stable measurement id, for example `p0-L`.
    pub id: String,
    /// Channel this measurement belongs to.
    pub channel: RoomChannel,
    /// Mono IR sidecar.
    pub ir: RoomSidecar,
    /// Direct-arrival delay in samples at the profile sample rate.
    pub direct_delay_samples: u32,
    /// Estimated SNR in dB, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr_db: Option<f32>,
    /// Whether microphone calibration was applied exactly once to this IR.
    #[serde(default)]
    pub calibration_applied: bool,
}

impl RoomMeasurement {
    fn validate(&self) -> Result<(), RoomProfileError> {
        if self.id.trim().is_empty() {
            return Err(RoomProfileError::EmptyField("measurement.id"));
        }
        self.ir.validate("measurement.ir")?;
        if let Some(snr) = self.snr_db {
            if !snr.is_finite() {
                return Err(RoomProfileError::NonFinite("measurement.snrDb"));
            }
        }
        Ok(())
    }
}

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
    /// Target curve, normally 1/48-octave and 0 dB at 1 kHz.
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
    fn validate(&self) -> Result<(), RoomProfileError> {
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
    fn validate(&self, index: usize) -> Result<(), RoomProfileError> {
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
    fn validate(&self) -> Result<(), RoomProfileError> {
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
    fn validate(&self) -> Result<(), RoomProfileError> {
        if let Some(deviation) = self.deviation_rms_db {
            if !deviation.is_finite() || deviation < 0.0 {
                return Err(RoomProfileError::NonFinite("verification.deviationRmsDb"));
            }
        }
        Ok(())
    }
}

/// A complete room-correction profile document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomProfile {
    /// Schema version, currently 1.
    pub schema_version: u32,
    /// Must equal [`ROOM_PROFILE_KIND`].
    pub kind: String,
    /// Stable profile id.
    pub id: String,
    /// Optional creation timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// Device binding.
    pub device: RoomDevice,
    /// Seat/area id.
    pub seat_id: String,
    /// Microphone used.
    pub mic: RoomMicRef,
    /// Measurements (normally five per channel).
    #[serde(default)]
    pub measurements: Vec<RoomMeasurement>,
    /// Optional index of positions and their per-channel measurements.
    /// Absent in older single-IR profiles, which still load unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<RoomPositionIndex>,
    /// Target and design caps.
    pub target: RoomTarget,
    /// Designed IIR filter.
    pub filter: RoomFilter,
    /// Optional verification summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<RoomVerification>,
}

impl RoomProfile {
    /// Validate the complete document.
    pub fn validate(&self) -> Result<(), RoomProfileError> {
        if self.schema_version != ROOM_PROFILE_SCHEMA_VERSION {
            return Err(RoomProfileError::UnsupportedVersion(self.schema_version));
        }
        if self.kind != ROOM_PROFILE_KIND {
            return Err(RoomProfileError::WrongKind(self.kind.clone()));
        }
        if self.id.trim().is_empty() {
            return Err(RoomProfileError::EmptyField("id"));
        }
        if self.seat_id.trim().is_empty() {
            return Err(RoomProfileError::EmptyField("seatId"));
        }
        if let Some(created_at) = &self.created_at {
            if created_at.trim().is_empty() {
                return Err(RoomProfileError::EmptyField("createdAt"));
            }
        }
        self.device.validate()?;
        self.mic.validate()?;
        for measurement in &self.measurements {
            measurement.validate()?;
        }
        for position in &self.positions {
            if position.id.trim().is_empty() {
                return Err(RoomProfileError::EmptyField("position.id"));
            }
            for measurement in &position.measurements {
                if !self
                    .measurements
                    .iter()
                    .any(|candidate| &candidate.id == measurement)
                {
                    return Err(RoomProfileError::EmptyField("position.measurements"));
                }
            }
        }
        self.target.validate()?;
        self.filter.validate()?;
        if let Some(verification) = &self.verification {
            verification.validate()?;
        }
        Ok(())
    }

    /// Parse and validate a versioned JSON document.
    ///
    /// A newer `schemaVersion` is rejected before deserialising into the current
    /// struct, so a future document is never silently reinterpreted.
    pub fn from_json(text: &str) -> Result<Self, RoomProfileError> {
        let value: Value = serde_json::from_str(text)?;
        let raw_version = value
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .ok_or(RoomProfileError::MissingVersion)?;
        if raw_version != u64::from(ROOM_PROFILE_SCHEMA_VERSION) {
            let version = u32::try_from(raw_version).unwrap_or(u32::MAX);
            return Err(RoomProfileError::UnsupportedVersion(version));
        }
        let profile: Self = serde_json::from_value(value)?;
        profile.validate()?;
        Ok(profile)
    }

    /// Serialise as compact JSON.
    pub fn to_json(&self) -> Result<String, RoomProfileError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    /// Serialise as pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, RoomProfileError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Load and validate a room profile from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, RoomProfileError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text)
    }

    /// Validate and save a room profile to disk.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), RoomProfileError> {
        let text = self.to_json_pretty()?;
        std::fs::write(path, text)?;
        Ok(())
    }
}

/// Errors from room-profile validation and JSON I/O.
#[derive(Debug, thiserror::Error)]
pub enum RoomProfileError {
    #[error("schemaVersion is missing")]
    MissingVersion,
    #[error("unsupported room-profile schemaVersion {0} (this build supports 1)")]
    UnsupportedVersion(u32),
    #[error("unexpected document kind {0:?} (expected neutrafi.roomProfile)")]
    WrongKind(String),
    #[error("{0} must not be empty")]
    EmptyField(&'static str),
    #[error("invalid sample rate {0} Hz")]
    InvalidSampleRate(u32),
    #[error("invalid {field} value {value}")]
    InvalidCap { field: &'static str, value: f32 },
    #[error("invalid {0}: value is not finite or out of range")]
    NonFinite(&'static str),
    #[error("target curve frequencies must be strictly increasing")]
    CurveNotIncreasing,
    #[error("band {index}: {message}")]
    InvalidBand { index: usize, message: &'static str },
    #[error("{field} path {path:?} must be relative and must not escape the profile directory")]
    EscapingPath { field: &'static str, path: String },
    #[error("{0} SHA-256 must be 64 hex characters")]
    InvalidSha256(&'static str),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

fn validate_relative_path(field: &'static str, path: &str) -> Result<(), RoomProfileError> {
    if path.trim().is_empty() || path.starts_with('/') || path.starts_with('\\') {
        return Err(RoomProfileError::EscapingPath {
            field,
            path: path.to_string(),
        });
    }
    let parsed = Path::new(path);
    if parsed.is_absolute()
        || parsed
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::Prefix(_)))
    {
        return Err(RoomProfileError::EscapingPath {
            field,
            path: path.to_string(),
        });
    }
    Ok(())
}

fn validate_sha256(field: &'static str, sha256: &str) -> Result<(), RoomProfileError> {
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(RoomProfileError::InvalidSha256(field));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use nf_test_support::env_cases;
    use proptest::prelude::*;

    fn synthetic_profile() -> RoomProfile {
        RoomProfile {
            schema_version: ROOM_PROFILE_SCHEMA_VERSION,
            kind: ROOM_PROFILE_KIND.to_string(),
            id: "7C9E".to_string(),
            created_at: Some("2026-01-01T00:00:00Z".to_string()),
            device: RoomDevice {
                platform: "macos".to_string(),
                uid: "device-uid".to_string(),
                sample_rate: 48_000,
                channel_map: vec!["L".to_string(), "R".to_string()],
            },
            seat_id: "main".to_string(),
            mic: RoomMicRef {
                model: "UMIK-1".to_string(),
                serial: Some("0000001".to_string()),
                orientation: Some("90".to_string()),
                calibration: Some(RoomSidecar {
                    path: "mic/cal.txt".to_string(),
                    sha256: "a".repeat(64),
                }),
            },
            measurements: vec![RoomMeasurement {
                id: "p0-L".to_string(),
                channel: RoomChannel::Left,
                ir: RoomSidecar {
                    path: "ir/p0-L.wav".to_string(),
                    sha256: "b".repeat(64),
                },
                direct_delay_samples: 37,
                snr_db: Some(42.0),
                calibration_applied: true,
            }],
            positions: vec![RoomPositionIndex {
                id: "p0".to_string(),
                label: "Point 1".to_string(),
                channels: vec!["L".to_string()],
                measurements: vec!["p0-L".to_string()],
            }],
            target: RoomTarget {
                curve: vec![
                    RoomTargetPoint { hz: 20.0, db: 6.0 },
                    RoomTargetPoint {
                        hz: 1_000.0,
                        db: 0.0,
                    },
                    RoomTargetPoint {
                        hz: 20_000.0,
                        db: -6.0,
                    },
                ],
                max_boost_db: 6.0,
                max_cut_db: 12.0,
                smoothing_octaves: 1.0 / 6.0,
            },
            filter: RoomFilter {
                kind: RoomFilterKind::Iir,
                sample_rate: 48_000,
                bands: vec![RoomFilterBand {
                    kind: FilterKind::Peaking,
                    hz: 63.0,
                    gain_db: -4.2,
                    q: 4.0,
                    channel: nf_eq::Channel::Both,
                }],
                preamp_db: -3.1,
            },
            verification: Some(RoomVerification {
                deviation_rms_db: Some(1.8),
                measured_at: None,
            }),
        }
    }

    #[test]
    fn checked_in_profile_fixture_parses() {
        let profile = RoomProfile::from_json(include_str!(
            "../../../fixtures/room/profile/example-room-profile.json"
        ))
        .unwrap();
        assert_eq!(profile.id, "7C9E0000000000000000000000000001");
        assert_eq!(profile.measurements.len(), 2);
        assert_eq!(profile.filter.bands[0].gain_db, -4.2);
        assert_eq!(profile.target.max_boost_db, 6.0);
    }

    #[test]
    fn json_round_trip_matches_the_profile_shape() {
        let profile = synthetic_profile();
        let json = profile.to_json_pretty().unwrap();
        assert!(json.contains("\"schemaVersion\": 1"));
        assert!(json.contains("\"kind\": \"neutrafi.roomProfile\""));
        assert!(json.contains("\"directDelaySamples\": 37"));
        assert!(json.contains("\"maxBoostDb\": 6.0"));
        let parsed = RoomProfile::from_json(&json).unwrap();
        assert_eq!(parsed, profile);
    }

    #[test]
    fn newer_versions_are_rejected_before_reinterpretation() {
        let mut value: Value =
            serde_json::from_str(&synthetic_profile().to_json().unwrap()).unwrap();
        value["schemaVersion"] = Value::from(2);
        assert!(matches!(
            RoomProfile::from_json(&value.to_string()),
            Err(RoomProfileError::UnsupportedVersion(2))
        ));
        value.as_object_mut().unwrap().remove("schemaVersion");
        assert!(matches!(
            RoomProfile::from_json(&value.to_string()),
            Err(RoomProfileError::MissingVersion)
        ));
    }

    #[test]
    fn validation_rejects_caps_paths_hashes_and_curve_order() {
        let mut profile = synthetic_profile();
        profile.filter.bands[0].gain_db = 7.0;
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.filter.bands[0].gain_db = -13.0;
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.measurements[0].ir.path = "../outside.wav".to_string();
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.measurements[0].ir.path = "/absolute.wav".to_string();
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.mic.calibration.as_mut().unwrap().sha256 = "not-a-hash".to_string();
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.target.curve.swap(0, 1);
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.target.max_boost_db = 9.0;
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.kind = "other".to_string();
        assert!(profile.validate().is_err());
    }

    #[test]
    fn too_many_bands_are_rejected() {
        let mut profile = synthetic_profile();
        profile.filter.bands = (0..17)
            .map(|_| RoomFilterBand {
                kind: FilterKind::Peaking,
                hz: 1_000.0,
                gain_db: -1.0,
                q: 1.0,
                channel: nf_eq::Channel::Both,
            })
            .collect();
        assert!(profile.validate().is_err());
    }

    #[test]
    fn non_finite_and_out_of_range_values_are_rejected() {
        let mut profile = synthetic_profile();
        profile.device.sample_rate = 0;
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.target.curve[0].db = f64::NAN;
        assert!(profile.validate().is_err());

        let mut profile = synthetic_profile();
        profile.filter.preamp_db = f32::INFINITY;
        assert!(profile.validate().is_err());
    }

    const ROOM: &str = include_str!("../../../fixtures/room/profile/example-room-profile.json");

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn from_json_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..500)) {
            let text = String::from_utf8_lossy(&bytes);
            let _ = RoomProfile::from_json(&text);
        }

        #[test]
        fn from_json_never_panics_on_random_json(value in json_value(3)) {
            let _ = RoomProfile::from_json(&value.to_string());
        }

        #[test]
        fn from_json_never_panics_on_mutated_fixture(text in mutated_text(ROOM)) {
            let _ = RoomProfile::from_json(&text);
        }

        #[test]
        fn from_json_never_panics_on_mutated_fixture_fields(seed in prop::collection::vec(any::<u8>(), 0..64)) {
            let mut value: Value = serde_json::from_str(ROOM).expect("room profile fixture");
            mutate_json_value(&mut value, &seed);
            let _ = RoomProfile::from_json(&value.to_string());
        }
    }
}
