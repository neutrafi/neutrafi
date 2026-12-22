use super::{
    invalid, validate_finite, validate_message_id, validate_progress, validate_text, ProfileKind,
    ProtocolError, SurveyRole, MAX_STATE_OUTPUTS, MAX_STATE_PROFILES,
};
use serde::{Deserialize, Serialize};

/// Authoritative desktop snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// Monotonic snapshot sequence number.
    pub seq: u64,
    /// Master volume, 0–100.
    pub volume: f64,
    /// Master mute.
    pub mute: bool,
    /// The main switch, named Neutrafi in every app (v1.8).
    pub neutrafi_enabled: bool,
    /// True only while a hold-to-bypass is active.
    pub bypassed: bool,
    /// Whether audio runs through the desktop now (v1.7). Without it the main
    /// switch changes nothing yet. Absent on older desktops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processing: Option<bool>,
    /// Name of the correction that plays on the output now (v1.8). Absent when
    /// none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction_name: Option<String>,
    /// Whether the EQ or the target changes the sound now (v1.8).
    pub eq_heard: bool,
    /// Active profile id, when one is active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_profile_id: Option<String>,
    /// Profiles available on the desktop.
    pub profiles: Vec<ProfileSummary>,
    /// Current output, or absent when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<OutputInfo>,
    /// Switchable outputs in the desktop Outputs page order, when the desktop
    /// reports them (v1.5). Absent on older desktops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<OutputInfo>>,
    /// Safety headroom in dB; negative means the limiter is engaged.
    pub headroom_db: f64,
    /// Active survey status, when joined.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub survey: Option<SurveyStatus>,
    /// RFC 3339 desktop timestamp, for display only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Desktop live-correction state code, when the desktop reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_state: Option<String>,
    /// Human-readable correction state text for the phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_message: Option<String>,
}

impl State {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        // The phone reads JSON numbers as doubles, exact only up to 2^53 - 1.
        if self.seq >= 1 << 53 {
            return Err(invalid("seq", "must be 0..=9007199254740991"));
        }
        validate_finite("volume", self.volume, 0.0, 100.0)?;
        validate_finite("headroomDb", self.headroom_db, -24.0, 24.0)?;
        if let Some(id) = &self.active_profile_id {
            validate_message_id(id)?;
        }
        if let Some(name) = &self.correction_name {
            validate_text("correctionName", name, 80)?;
        }
        if self.profiles.len() > MAX_STATE_PROFILES {
            return Err(invalid(
                "profiles",
                &format!("must have at most {MAX_STATE_PROFILES} entries"),
            ));
        }
        for profile in &self.profiles {
            profile.validate()?;
        }
        if let Some(output) = &self.output {
            output.validate()?;
        }
        if let Some(outputs) = &self.outputs {
            if outputs.len() > MAX_STATE_OUTPUTS {
                return Err(invalid(
                    "outputs",
                    &format!("must have at most {MAX_STATE_OUTPUTS} entries"),
                ));
            }
            for output in outputs {
                output.validate()?;
            }
        }
        if let Some(survey) = &self.survey {
            survey.validate()?;
        }
        if let Some(at) = &self.updated_at {
            validate_text("updatedAt", at, 40)?;
        }
        if let Some(state) = &self.effect_state {
            validate_text("effectState", state, 32)?;
            if !state.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                return Err(invalid(
                    "effectState",
                    "must be a short lowercase state code",
                ));
            }
        }
        if let Some(message) = &self.effect_message {
            validate_text("effectMessage", message, 300)?;
        }
        Ok(())
    }
}

/// Compact profile entry in [`State`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSummary {
    /// Stable profile id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Correction kind.
    pub kind: ProfileKind,
    /// Whether the profile's correction is currently enabled.
    pub correction_enabled: bool,
}

impl ProfileSummary {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.id)?;
        validate_text("profiles.name", &self.name, 80)?;
        Ok(())
    }
}

/// Current output device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    /// Stable device id.
    pub device_id: String,
    /// Display name.
    pub name: String,
    /// Sample rate.
    pub sample_rate_hz: u32,
    /// Channel count.
    pub channels: u16,
}

impl OutputInfo {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_text("output.deviceId", &self.device_id, 256)?;
        validate_text("output.name", &self.name, 128)?;
        if !(8_000..=384_000).contains(&self.sample_rate_hz) {
            return Err(invalid("output.sampleRateHz", "must be 8000..=384000"));
        }
        if !(1..=32).contains(&self.channels) {
            return Err(invalid("output.channels", "must be 1..=32"));
        }
        Ok(())
    }
}

/// Survey status inside [`State`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyStatus {
    /// Survey id.
    pub survey_id: String,
    /// 1-based current point number.
    pub point_index: u32,
    /// Total points.
    pub point_count: u32,
    /// This phone's role.
    pub role: SurveyRole,
}

impl SurveyStatus {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_progress(self.point_index, self.point_count)
    }
}
