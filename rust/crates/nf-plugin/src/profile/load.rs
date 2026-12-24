//! Loading profiles and splitting them into the correction and the target.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Load the profile pointed at by `active.json`.
#[allow(dead_code)] // convenience path used by tests and embedders
pub fn load_active_profile(profiles_dir: &Path) -> Result<LoadedProfile, ProfileLoadError> {
    load_active_profile_with_target(profiles_dir, &TargetSettings::default())
}

/// Load the active profile with an explicit target override.
pub fn load_active_profile_with_target(
    profiles_dir: &Path,
    target: &TargetSettings,
) -> Result<LoadedProfile, ProfileLoadError> {
    let pointer = read_active_pointer(profiles_dir)?;

    let mut loaded = load_profile(profiles_dir, &pointer.id, target, pointer.target.as_ref())?;
    loaded.systemwide_correction = pointer.systemwide_correction();
    loaded.systemwide_device_uid = pointer.systemwide_device_uid.clone();
    Ok(loaded)
}

/// Load one specific profile id from the store.
#[allow(dead_code)] // convenience path used by tests and embedders
pub fn load_profile_by_id(
    profiles_dir: &Path,
    id: &str,
) -> Result<LoadedProfile, ProfileLoadError> {
    load_profile_by_id_with_target(profiles_dir, id, &TargetSettings::default())
}

/// Load one specific profile id with an explicit target override.
pub fn load_profile_by_id_with_target(
    profiles_dir: &Path,
    id: &str,
    target: &TargetSettings,
) -> Result<LoadedProfile, ProfileLoadError> {
    load_profile(profiles_dir, id, target, None)
}

/// Load one profile. `app_target` is the Target set in the app for the output
/// that plays; without one the profile's own stored target takes its place.
fn load_profile(
    profiles_dir: &Path,
    id: &str,
    target: &TargetSettings,
    app_target: Option<&TargetRef>,
) -> Result<LoadedProfile, ProfileLoadError> {
    validate_profile_id(id)?;
    let path = profiles_dir.join(format!("{id}.json"));
    let text = read_capped(&path, MAX_PROFILE_JSON_BYTES)?;
    let profile = Profile::from_json(&text)?;
    if profile.id != id {
        return Err(ProfileLoadError::IdMismatch {
            id: profile.id,
            requested: id.to_string(),
        });
    }

    // A room correction is designed toward a target of its own, so it already
    // holds one. Another one on top would count twice, as on the desktop.
    let selected_target = match &profile.correction {
        nf_profile::Correction::Room(_) => None,
        _ => target.resolved(Some(app_target.unwrap_or(&profile.eq.target))),
    };
    // Room and headphone corrections share the same dedicated stage; the
    // conversion (including graphic/response sampling and per-channel bands)
    // lives in `nf-correction` so the plugin cannot drift from the desktop.
    let (correction, correction_graphic_db) = CorrectionSettings::from_profile_split(&profile)
        .map_err(|error| ProfileLoadError::Correction(error.to_string()))?;
    let channel_delay_ms = match &profile.correction {
        nf_profile::Correction::Room(room) => {
            [room.channel_delay_ms.left, room.channel_delay_ms.right]
        }
        _ => [0.0; 2],
    };
    let auto_headroom = profile.safety.auto_gain;
    Ok(LoadedProfile {
        channel_delay_ms,
        auto_headroom,
        id: profile.id,
        name: profile.name,
        designed_sample_rate: profile.output.sample_rate,
        correction,
        correction_graphic_db,
        target: selected_target,
        systemwide_correction: false,
        systemwide_device_uid: None,
    })
}

/// The subset of `active.json` the plugin understands.
///
/// Unknown fields are ignored so the desktop app can grow the pointer without
/// breaking older plugins.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ActivePointer {
    pub(super) id: String,
    /// The Target set in the app for the output that plays. `None` when the
    /// file has none or a damaged one: the profile then plays alone.
    #[serde(default, deserialize_with = "valid_target")]
    pub(super) target: Option<TargetRef>,
    #[serde(default, alias = "systemwideActive", alias = "systemwideCorrection")]
    pub(super) systemwide: Option<bool>,
    #[serde(default, alias = "outputDeviceUid", alias = "systemwideOutput")]
    pub(super) systemwide_device_uid: Option<String>,
}

fn valid_target<'de, D: Deserializer<'de>>(source: D) -> Result<Option<TargetRef>, D::Error> {
    let value = serde_json::Value::deserialize(source)?;
    Ok(serde_json::from_value::<TargetRef>(value)
        .ok()
        .filter(|target| target.validate().is_ok()))
}

impl ActivePointer {
    pub(super) fn systemwide_correction(&self) -> bool {
        self.systemwide.unwrap_or(false)
    }
}

pub(super) fn read_capped(path: &Path, max: usize) -> Result<String, ProfileLoadError> {
    let display = path.display().to_string();
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(source) => {
            return Err(ProfileLoadError::Io {
                path: display,
                source,
            })
        }
    };
    if metadata.len() > max as u64 {
        return Err(ProfileLoadError::TooLarge {
            path: display,
            len: metadata.len() as usize,
            max,
        });
    }

    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(source) => {
            return Err(ProfileLoadError::Io {
                path: display,
                source,
            })
        }
    };
    // The file may have grown between the metadata check and the read.
    if bytes.len() > max {
        return Err(ProfileLoadError::TooLarge {
            path: display,
            len: bytes.len(),
            max,
        });
    }

    String::from_utf8(bytes).map_err(|error| ProfileLoadError::Io {
        path: display,
        source: io::Error::new(io::ErrorKind::InvalidData, error.utf8_error()),
    })
}

/// Read and validate one correction file on the worker thread. The reader cap
/// applies before parsing; the stored-correction parser keeps its own limit
/// and validation.
pub(super) fn read_correction_file(path: &Path, sample_rate: u32) -> Result<String, String> {
    let text = read_capped(path, MAX_CORRECTION_FILE_BYTES).map_err(|error| error.to_string())?;
    let eq = parse_correction_json(&text).map_err(|error| error.to_string())?;
    EqBank::from_settings(sample_rate, &eq).map_err(|error| error.to_string())?;
    Ok(text)
}
