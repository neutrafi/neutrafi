use super::{
    invalid, validate_finite, validate_message_id, ProtocolError, MAX_PHONE_LOG_TEXT_BYTES,
};
use serde::{Deserialize, Serialize};

/// `set_volume`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetVolume {
    /// 0–100, linear.
    pub volume: f64,
}

impl SetVolume {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_finite("volume", self.volume, 0.0, 100.0)
    }
}

/// `set_mute`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetMute {
    /// Desired mute state.
    pub mute: bool,
}

/// `set_correction`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCorrection {
    /// Desired Correction switch state.
    pub enabled: bool,
}

/// `bypass_hold`. Empty payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BypassHold {}

/// `bypass_release`. Empty payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BypassRelease {}

/// `forget_device`. Empty payload. The phone asks the desktop to remove this
/// paired phone; additive in wire v1. An older desktop answers
/// `unknown_message`, and the phone still clears its local pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgetDevice {}

/// `switch_profile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchProfile {
    /// Existing profile id.
    pub profile_id: String,
}

impl SwitchProfile {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.profile_id)
    }
}

/// `switch_output`. The desktop switches its default output on the same path
/// as choosing one in its Outputs page; additive in wire v1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchOutput {
    /// Device id from `state.outputs`.
    pub device_id: String,
}

impl SwitchOutput {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        if self.device_id.is_empty() || self.device_id.len() > 256 {
            return Err(invalid("deviceId", "must be 1..=256 characters"));
        }
        Ok(())
    }
}

/// `phone_log` (v1.6). The phone's event log, already redacted on the phone.
/// The desktop redacts it again and keeps it next to its own app log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLog {
    /// Log text, one event per line, newest last.
    pub text: String,
}

impl PhoneLog {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        if self.text.is_empty() || self.text.len() > MAX_PHONE_LOG_TEXT_BYTES {
            return Err(invalid("text", "must be 1..=131072 bytes"));
        }
        Ok(())
    }
}
