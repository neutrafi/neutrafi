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

pub(crate) fn validate_relative_path(
    field: &'static str,
    path: &str,
) -> Result<(), RoomProfileError> {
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

pub(crate) fn validate_sha256(field: &'static str, sha256: &str) -> Result<(), RoomProfileError> {
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(RoomProfileError::InvalidSha256(field));
    }
    Ok(())
}

mod device;
mod filter;
mod target;
#[cfg(test)]
mod tests;

pub use device::{RoomChannel, RoomDevice, RoomMeasurement, RoomMicRef, RoomSidecar};
pub use filter::{RoomFilter, RoomFilterBand, RoomFilterKind, RoomPositionIndex, RoomVerification};
pub use target::{RoomTarget, RoomTargetPoint};
