use super::{
    is_absolute_or_prefixed, validate_gain, validate_sha256, ChannelDelayMs, CorrectionGainCap,
    ProfileError, MAX_CORRECTION_BANDS, MAX_CORRECTION_PREAMP_DB, MAX_SAVED_ROOM_TARGETS,
    MAX_SAVED_ROOM_TARGET_NAME_CHARS, MIN_CORRECTION_PREAMP_DB,
};
use nf_eq::ParametricBand;
use nf_target::room::RoomTarget;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path};

/// Reference to a room-correction document, plus the executable filter bands
/// the dedicated Correction stage applies.
///
/// `path`/`sha256` still point at the authoritative `nf-room` document (which
/// owns measurements, target and verification). The `bands`/`preamp_db` fields
/// are the compiled design carried by the profile so the live processing path
/// does not need to parse the room document on the audio thread. Older profiles
/// without these fields load as a reference-only room correction; legacy
/// mirrors are migrated out of `eq.userEq` when they are tagged as room data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRef {
    /// Delay applied to the earlier arriving channel, in milliseconds.
    #[serde(default)]
    pub channel_delay_ms: ChannelDelayMs,
    /// Room profile id.
    pub profile_id: String,
    /// Relative path from the profile directory to the room document.
    pub path: String,
    /// SHA-256 of the referenced room document.
    pub sha256: String,
    /// Executable peaking/shelf bands for the dedicated Correction stage.
    #[serde(default)]
    pub bands: Vec<ParametricBand>,
    /// Designed attenuation (≤ 0) applied by the Correction stage.
    #[serde(default)]
    pub preamp_db: f32,
    /// Room target the bands were designed toward. `None` for corrections
    /// designed before room targets existed; those used the legacy Preference
    /// parameters kept in `eq.target`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<RoomTarget>,
    /// Targets the user saved by name for this room, to switch without
    /// measuring again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_targets: Vec<SavedRoomTarget>,
}

impl RoomRef {
    pub(crate) fn validate(&self) -> Result<(), ProfileError> {
        if !self.channel_delay_ms.is_valid() {
            return Err(ProfileError::InvalidChannelDelay);
        }
        if self.profile_id.trim().is_empty() {
            return Err(ProfileError::EmptyRoomProfileId);
        }
        if self.path.trim().is_empty() {
            return Err(ProfileError::AbsoluteRoomPath(self.path.clone()));
        }
        if is_absolute_or_prefixed(&self.path) {
            return Err(ProfileError::AbsoluteRoomPath(self.path.clone()));
        }
        let path = Path::new(&self.path);
        if path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(ProfileError::EscapingRoomPath(self.path.clone()));
        }
        validate_sha256("sha256", &self.sha256)?;
        if self.bands.len() > MAX_CORRECTION_BANDS {
            return Err(ProfileError::TooManyCorrectionBands(self.bands.len()));
        }
        for (index, band) in self.bands.iter().enumerate() {
            band.validate(index)
                .map_err(|source| ProfileError::InvalidCorrectionBand { index, source })?;
            if band.kind.uses_gain() {
                validate_gain(index, band.gain_db, CorrectionGainCap::Room)?;
            }
        }
        if !self.preamp_db.is_finite()
            || self.preamp_db < MIN_CORRECTION_PREAMP_DB
            || self.preamp_db > MAX_CORRECTION_PREAMP_DB
        {
            return Err(ProfileError::CorrectionPreampOutOfRange(self.preamp_db));
        }
        if let Some(target) = &self.target {
            target.validate()?;
        }
        if self.saved_targets.len() > MAX_SAVED_ROOM_TARGETS {
            return Err(ProfileError::TooManySavedRoomTargets(
                self.saved_targets.len(),
            ));
        }
        let mut names: Vec<&str> = Vec::with_capacity(self.saved_targets.len());
        for saved in &self.saved_targets {
            let name = saved.name.trim();
            if name.is_empty() || name.chars().count() > MAX_SAVED_ROOM_TARGET_NAME_CHARS {
                return Err(ProfileError::InvalidSavedRoomTargetName(saved.name.clone()));
            }
            if names.contains(&name) {
                return Err(ProfileError::DuplicateSavedRoomTargetName(name.to_string()));
            }
            names.push(name);
            saved.target.validate()?;
        }
        Ok(())
    }
}

/// A room target saved under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRoomTarget {
    /// Name shown in menus, 1–64 characters after trimming.
    pub name: String,
    /// The saved target.
    pub target: RoomTarget,
}
