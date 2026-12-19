//! Profile identifiers, selection, status and error types.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Which correction source the plugin should apply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileMode {
    /// Apply the portable correction document stored with the plugin state.
    /// This is the default so existing sessions keep working unchanged.
    #[default]
    StoredCorrection,
    /// Follow the desktop app's `active.json`.
    FollowActiveDesktop,
    /// Load one specific profile id from the desktop profile store.
    Fixed,
}

impl ProfileMode {
    /// Stable lowercase identifier used in the persisted selection.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StoredCorrection => "storedCorrection",
            Self::FollowActiveDesktop => "followActiveDesktop",
            Self::Fixed => "fixed",
        }
    }
}

/// Persisted profile selection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSelection {
    /// Which source to use.
    #[serde(default)]
    pub mode: ProfileMode,
    /// Profile id for [`ProfileMode::Fixed`]; cleared for the other modes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
}

impl ProfileSelection {
    /// Parse a persisted selection, rejecting oversized or invalid documents.
    ///
    /// Runs on the control thread (and in tests); it is never called from
    /// `process()`.
    pub fn from_json(text: &str) -> Result<Self, ProfileLoadError> {
        if text.len() > MAX_PROFILE_SETTINGS_BYTES {
            return Err(ProfileLoadError::TooLarge {
                path: "profile-settings".to_string(),
                len: text.len(),
                max: MAX_PROFILE_SETTINGS_BYTES,
            });
        }

        let mut selection: Self = serde_json::from_str(text)?;
        selection.validate()?;
        Ok(selection)
    }

    /// Serialise to the compact JSON stored in the plugin state.
    ///
    /// # Panics
    ///
    /// Never in practice: the selection holds only strings and enums, which
    /// always serialise.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a profile selection always serialises")
    }

    /// Validate and normalise the selection.
    pub fn validate(&mut self) -> Result<(), ProfileLoadError> {
        match self.mode {
            ProfileMode::Fixed => {
                let id = self
                    .profile_id
                    .as_deref()
                    .ok_or(ProfileLoadError::MissingProfileId)?;
                validate_profile_id(id)?;
            }
            ProfileMode::StoredCorrection | ProfileMode::FollowActiveDesktop => {
                // A future UI may keep the last fixed id around while switching
                // modes. It is meaningless outside `Fixed`, so drop it instead
                // of persisting a stale value.
                self.profile_id = None;
            }
        }
        Ok(())
    }
}

/// Runtime state of the profile loader, exposed for the future editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileRuntimeState {
    /// The first load has not completed yet.
    Loading,
    /// Following the stored correction document.
    StoredCorrection,
    /// A desktop profile is loaded and applied.
    Loaded,
    /// No profile is active in the desktop app.
    NoProfile,
    /// Loading failed; the last good bank (if any) is still applied.
    Error,
}

/// Read-only status for the future plugin editor.
///
/// nice-plug has no arbitrary host-visible text parameter, so this lives behind
/// [`crate::MonitorCorrection::profile_status`] for the future editor. The
/// audio thread never reads it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileStatus {
    /// Selection this status describes.
    pub selection: ProfileSelection,
    /// Loader state.
    pub state: ProfileRuntimeState,
    /// Profile display name, when one was loaded.
    pub profile_name: Option<String>,
    /// Profile id, when one was loaded.
    pub profile_id: Option<String>,
    /// Sample rate the profile was designed for.
    pub designed_sample_rate: Option<u32>,
    /// The profile's design rate differs from the host rate. The correction is
    /// still applied with coefficients recomputed at the host rate; a future
    /// editor can show the product's "re-design it in Neutrafi" copy.
    pub sample_rate_mismatch: bool,
    /// The desktop reports that systemwide correction is also active. See the
    /// module-level double-correction heuristic.
    pub systemwide_correction: bool,
    /// Optional output device recorded by the desktop pointer.
    pub systemwide_device_uid: Option<String>,
    /// Human-readable detail: notes on success, the error on failure.
    pub detail: String,
    /// Monotonic revision, incremented on every refresh.
    pub revision: u64,
}

impl ProfileStatus {
    /// Initial status before the first load completes.
    pub fn initial(selection: ProfileSelection) -> Self {
        Self {
            selection,
            state: ProfileRuntimeState::Loading,
            profile_name: None,
            profile_id: None,
            designed_sample_rate: None,
            sample_rate_mismatch: false,
            systemwide_correction: false,
            systemwide_device_uid: None,
            detail: "Waiting for the first profile load".to_string(),
            revision: 0,
        }
    }

    /// Compact JSON for a future editor or diagnostics dump.
    ///
    /// # Panics
    ///
    /// Never in practice: the status holds only plain values, which always
    /// serialise.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a profile status always serialises")
    }
}

/// Errors from resolving and loading a desktop profile.
#[derive(Debug, thiserror::Error)]
pub enum ProfileLoadError {
    #[error("I/O error at `{path}`: {source}")]
    Io {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid profile document: {0}")]
    Profile(#[from] nf_profile::ProfileError),
    #[error("EQ document is invalid: {0}")]
    Eq(#[from] nf_eq::EqError),
    #[error("`{path}` is {len} bytes, above the {max}-byte limit")]
    TooLarge {
        path: String,
        len: usize,
        max: usize,
    },
    #[error("profile id `{0}` is invalid")]
    InvalidProfileId(String),
    #[error("a fixed profile selection needs a profile id")]
    MissingProfileId,
    #[error("the desktop profile store was not found")]
    StoreMissing,
    #[error("the desktop app has no active profile")]
    ActiveMissing,
    #[error("profile `{id}` does not match the requested profile id `{requested}`")]
    IdMismatch { id: String, requested: String },
    #[error("correction stage: {0}")]
    Correction(String),
}

/// One entry in the editor's desktop-profile picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileListEntry {
    /// Stable profile id (filename stem).
    pub id: String,
    /// User-visible profile name.
    pub name: String,
}

/// A profile that has been validated and split into the correction and EQ
/// stages.
#[derive(Debug, Clone)]
pub struct LoadedProfile {
    /// Stable profile id.
    pub id: String,
    /// User-visible name.
    pub name: String,
    /// Sample rate the profile was designed for.
    pub designed_sample_rate: u32,
    /// Dedicated correction stage: room or headphone parametric bands,
    /// including per-channel bands and the correction design's preamp. A
    /// sampled graphic headphone correction is not in here; see
    /// `correction_graphic_db`.
    pub correction: CorrectionSettings,
    /// ISO-centre gains of a sampled graphic/response headphone correction.
    /// They are merged with the target and user gains into the EQ stage's
    /// graphic biquads, one per centre.
    pub correction_graphic_db: [f32; GRAPHIC_BAND_COUNT],
    pub channel_delay_ms: [f32; 2],
    /// Automatic headroom switch, from the profile's `safety.autoGain`.
    pub auto_headroom: bool,
    /// EQ stage: selected target, user EQ and safety headroom. This is the
    /// document compiled into the plugin's EQ bank after correction.
    pub eq: GlobalEq,
    /// The same EQ document without the target stage. The editor graph uses
    /// it to draw correction-only response.
    pub eq_without_target: GlobalEq,
    /// Target selected for this load. `None` in Profile mode without a target.
    pub target: Option<TargetRef>,
    /// Whether the desktop pointer reports systemwide correction as active.
    pub systemwide_correction: bool,
    /// Optional output device recorded with a systemwide correction. Parsed for
    /// forward compatibility; the plugin cannot match it to a host output yet.
    pub systemwide_device_uid: Option<String>,
    /// Non-fatal conversion notes (band truncation, clamping, ...).
    pub notes: Vec<String>,
}
