use super::{validate_relative_path, validate_sha256, RoomProfileError};
use serde::{Deserialize, Serialize};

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
    pub(crate) fn validate(&self) -> Result<(), RoomProfileError> {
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
    pub(crate) fn validate(&self, field: &'static str) -> Result<(), RoomProfileError> {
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
    pub(crate) fn validate(&self) -> Result<(), RoomProfileError> {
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
    pub(crate) fn validate(&self) -> Result<(), RoomProfileError> {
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
