use super::ProfileError;
use nf_target::{TargetParams, TargetPreset, TargetShape};
use serde::{Deserialize, Serialize};

/// A reference to a target preset plus optional slider/shape overrides.
///
/// Omitting `params`/`shape` uses the preset's documented defaults, which is
/// what the UI stores when the user has not moved a slider.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRef {
    /// Named preset.
    pub preset: TargetPreset,
    /// Slider overrides; `None` means the preset defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<TargetParams>,
    /// Shape overrides; `None` means the preset defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<TargetShape>,
}

impl TargetRef {
    /// Reference a preset without overrides.
    pub fn from_preset(preset: TargetPreset) -> Self {
        Self {
            preset,
            params: None,
            shape: None,
        }
    }

    /// Reference a preset with explicit slider values.
    pub fn with_params(preset: TargetPreset, params: TargetParams) -> Self {
        Self {
            preset,
            params: Some(params),
            shape: None,
        }
    }

    /// Slider values, falling back to the preset defaults.
    pub fn resolved_params(&self) -> TargetParams {
        self.params.unwrap_or_else(|| self.preset.params())
    }

    /// Shape values, falling back to the preset defaults.
    pub fn resolved_shape(&self) -> TargetShape {
        self.shape.unwrap_or_else(|| self.preset.shape())
    }

    /// Validate the resolved slider and shape values.
    pub fn validate(&self) -> Result<(), ProfileError> {
        self.resolved_params().validate()?;
        self.resolved_shape().validate()?;
        Ok(())
    }

    /// Resolved response at one frequency.
    pub fn response_db(&self, frequency_hz: f64) -> f64 {
        nf_target::response_db_with_shape(
            &self.resolved_params(),
            &self.resolved_shape(),
            frequency_hz,
        )
    }
}
