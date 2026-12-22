//! Loading profiles and composing the correction and EQ banks.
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

    let mut loaded = load_profile_by_id_with_target(profiles_dir, &pointer.id, target)?;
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

    let selected_target = target.resolved(Some(&profile.eq.target));
    // Room correction is designed toward the profile's own target, so in
    // Profile mode the target is already in the correction bank. Adding it
    // again in the EQ stage would count it twice.
    let selected_target = match (&profile.correction, &target.mode) {
        (nf_profile::Correction::Room(_), TargetMode::Profile) => None,
        _ => selected_target,
    };
    // Room and headphone corrections share the same dedicated stage; the
    // conversion (including graphic/response sampling and per-channel bands)
    // lives in `nf-correction` so the plugin cannot drift from the desktop.
    let (correction, correction_graphic_db) = CorrectionSettings::from_profile_split(&profile)
        .map_err(|error| ProfileLoadError::Correction(error.to_string()))?;
    let (eq_without_target, mut notes) = compose_eq(&profile, None)?;
    let (eq, target_notes) = compose_eq(&profile, selected_target.as_ref())?;
    notes.extend(target_notes);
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
        eq,
        eq_without_target,
        target: selected_target,
        systemwide_correction: false,
        systemwide_device_uid: None,
        notes,
    })
}

/// Convert the profile's EQ stage using its own target. Kept as the
/// pre-editor entry point for tests and callers that do not override the target.
#[allow(dead_code)]
pub fn compose_profile_eq(profile: &Profile) -> Result<(GlobalEq, Vec<String>), ProfileLoadError> {
    compose_eq(profile, Some(&profile.eq.target))
}

/// Convert a validated profile into the plugin's target/EQ `nf-eq` document.
///
/// The profile's correction is *not* included: it is compiled into the
/// dedicated `nf-correction` bank instead. This function therefore only
/// contains the target fit, the user EQ and the safety headroom.
///
/// Deterministic and allocation-light: it runs once per profile load on the
/// background worker, never in `process()`.
pub fn compose_eq(
    profile: &Profile,
    target: Option<&TargetRef>,
) -> Result<(GlobalEq, Vec<String>), ProfileLoadError> {
    let mut eq = GlobalEq::default();
    let mut notes = Vec::new();
    let mut preamp_db = 0.0_f64;

    if let Some(target) = target {
        apply_target_to_eq(&mut eq, target);
    }

    if profile.eq.user_eq.enabled {
        preamp_db += f64::from(profile.eq.user_eq.preamp_db);
        if profile.eq.user_eq.graphic.enabled {
            for (target, source) in eq
                .graphic
                .bands_db
                .iter_mut()
                .zip(profile.eq.user_eq.graphic.bands_db.iter())
            {
                *target += source;
            }
        }
        if profile.eq.user_eq.parametric.enabled {
            for band in &profile.eq.user_eq.parametric.bands {
                if eq.parametric.bands.len() >= MAX_PARAMETRIC_BANDS {
                    notes.push(format!(
                        "user EQ band at {:.1} Hz was dropped: the {MAX_PARAMETRIC_BANDS}-band limit is already used",
                        band.frequency_hz
                    ));
                    continue;
                }
                eq.parametric.bands.push(band.clone());
            }
        }
    }

    // The profile's static safety headroom is attenuation only. `autoGain` is
    // the desktop's instruction for recomputing that value when the profile
    // changes; whichever value it stored is what the plugin applies.
    preamp_db -= f64::from(profile.safety.headroom_db);

    finalize_eq(eq, preamp_db, notes)
}

/// Add a target response to an existing `nf-eq` document, fitted with the ten
/// graphic bands. The fit accounts for the overlap of neighbouring bands, so the
/// target plays at its own level at every band centre.
pub fn apply_target_to_eq(eq: &mut GlobalEq, target: &TargetRef) {
    let wanted_db = GRAPHIC_FREQUENCIES_HZ.map(|frequency_hz| {
        let response_db = target.response_db(f64::from(frequency_hz)) as f32;
        if response_db.is_finite() {
            response_db
        } else {
            0.0
        }
    });
    let gains_db = nf_eq::graphic_gains_for_curve(wanted_db, MAX_GRAPHIC_GAIN_DB);
    for (band, gain_db) in eq.graphic.bands_db.iter_mut().zip(gains_db) {
        *band += gain_db;
    }
    eq.graphic.enabled = true;
}

/// Drop the parts of a stored correction that it switches off itself, so they
/// stay silent when a target is added to the rest.
pub(super) fn without_switched_off(mut eq: GlobalEq) -> GlobalEq {
    if !eq.enabled {
        return GlobalEq::default();
    }
    if !eq.graphic.enabled {
        eq.graphic.bands_db.fill(0.0);
    }
    if !eq.parametric.enabled {
        eq.parametric.bands.clear();
    }
    eq
}

pub(super) fn finalize_eq(
    mut eq: GlobalEq,
    preamp_db: f64,
    mut notes: Vec<String>,
) -> Result<(GlobalEq, Vec<String>), ProfileLoadError> {
    let clamped_preamp = preamp_db.clamp(f64::from(MIN_PREAMP_DB), f64::from(MAX_PREAMP_DB));
    if (clamped_preamp - preamp_db).abs() > f64::EPSILON {
        notes.push(format!(
            "EQ preamp {preamp_db:.1} dB was clamped to {clamped_preamp:.1} dB"
        ));
    }
    eq.preamp_db = clamped_preamp as f32;

    for (index, gain_db) in eq.graphic.bands_db.iter_mut().enumerate() {
        let clamped = gain_db.clamp(-MAX_GRAPHIC_GAIN_DB, MAX_GRAPHIC_GAIN_DB);
        if (clamped - *gain_db).abs() > f32::EPSILON {
            notes.push(format!(
                "graphic band {} was clamped from {:.1} dB to {:.1} dB",
                GRAPHIC_FREQUENCIES_HZ[index], gain_db, clamped
            ));
            *gain_db = clamped;
        }
    }

    eq.graphic.enabled = true;
    eq.parametric.enabled = true;
    eq.validate()?;

    if eq.graphic.bands_db.len() != GRAPHIC_BAND_COUNT {
        // `GraphicEq::default()` and `validate()` guarantee this; the check is
        // here so a future schema change fails loudly on the worker instead of
        // producing a bank with missing bands.
        return Err(ProfileLoadError::Eq(
            nf_eq::EqError::InvalidGraphicBandCount(eq.graphic.bands_db.len()),
        ));
    }

    Ok((eq, notes))
}

/// The subset of `active.json` the plugin understands.
///
/// Unknown fields are ignored so the desktop app can grow the pointer without
/// breaking older plugins.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ActivePointer {
    pub(super) id: String,
    #[serde(default, alias = "systemwideActive", alias = "systemwideCorrection")]
    pub(super) systemwide: Option<bool>,
    #[serde(default, alias = "outputDeviceUid", alias = "systemwideOutput")]
    pub(super) systemwide_device_uid: Option<String>,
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
