use super::{ProfileError, MAX_OUTPUT_CHANNELS};
use serde::{Deserialize, Serialize};

/// The device/output a profile is bound to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputBinding {
    /// `macos`, `windows`, `linux`, or `any` for a portable profile.
    pub platform: String,
    /// Stable device UID as reported by the platform backend.
    pub device_uid: String,
    /// Native sample rate the profile was designed for.
    pub sample_rate: u32,
    /// Ordered channel labels, for example `["L", "R"]`.
    pub channel_map: Vec<String>,
}

impl OutputBinding {
    /// Create a portable stereo binding.
    pub fn portable(sample_rate: u32) -> Self {
        Self {
            platform: "any".to_string(),
            device_uid: "any".to_string(),
            sample_rate,
            channel_map: vec!["L".to_string(), "R".to_string()],
        }
    }

    pub(crate) fn validate(&self) -> Result<(), ProfileError> {
        if self.platform.trim().is_empty() {
            return Err(ProfileError::EmptyPlatform);
        }
        if !matches!(
            self.platform.as_str(),
            "any" | "macos" | "windows" | "linux"
        ) {
            return Err(ProfileError::UnknownPlatform(self.platform.clone()));
        }
        if self.device_uid.trim().is_empty() {
            return Err(ProfileError::EmptyDeviceUid);
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(ProfileError::InvalidSampleRate(self.sample_rate));
        }
        if self.channel_map.is_empty() || self.channel_map.len() > MAX_OUTPUT_CHANNELS {
            return Err(ProfileError::InvalidChannelCount(self.channel_map.len()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for label in &self.channel_map {
            let trimmed = label.trim();
            if trimmed.is_empty() {
                return Err(ProfileError::EmptyChannelLabel);
            }
            if !seen.insert(trimmed.to_string()) {
                return Err(ProfileError::DuplicateChannelLabel(trimmed.to_string()));
            }
        }
        Ok(())
    }
}

/// Per-channel alignment delay in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDelayMs {
    #[serde(default)]
    pub left: f32,
    #[serde(default)]
    pub right: f32,
}

impl ChannelDelayMs {
    pub fn is_valid(self) -> bool {
        [self.left, self.right]
            .iter()
            .all(|v| v.is_finite() && (0.0..=20.0).contains(v))
            && (self.left == 0.0 || self.right == 0.0)
    }
}
