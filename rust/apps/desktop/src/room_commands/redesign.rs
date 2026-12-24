//! Stored design input, re-design toward another room target and the apply command.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Beside each saved room profile: what the designer needs to re-design
/// toward another room target without measuring again.
pub(super) const DESIGN_INPUT_FILE: &str = "design-input.json";

/// Designer input saved with a room profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredDesignInput {
    pub(super) analysis: RoomAnalysis,
    pub(super) caps: RoomCaps,
    pub(super) correct_level: bool,
    pub(super) align_arrival: bool,
    /// The bands were fitted to a finished correction, not to a measurement.
    #[serde(default)]
    pub(super) fitted: bool,
    #[serde(default)]
    pub(super) channel_selection: Option<String>,
}

pub(super) fn write_design_input(
    room_dir: &Path,
    analysis: &RoomAnalysis,
    design: &RoomDesignResult,
) -> Result<(), RoomCommandError> {
    let stored = StoredDesignInput {
        analysis: analysis.clone(),
        caps: design.caps,
        correct_level: design.correct_level,
        // A non-zero delay means arrival alignment was on for this design.
        align_arrival: design.channel_delay_ms.left > 0.0 || design.channel_delay_ms.right > 0.0,
        fitted: design.fit_max_error_db.is_some(),
        channel_selection: design.channel_selection.clone(),
    };
    let json = serde_json::to_vec_pretty(&stored)
        .map_err(|error| RoomCommandError::internal(format!("design input: {error}")))?;
    fs::write(room_dir.join(DESIGN_INPUT_FILE), json)
        .map_err(|error| io_error("write design input", error))
}

pub(super) fn room_ref_of(profile: &Profile) -> Result<&ProfileRoomRef, RoomCommandError> {
    match &profile.correction {
        Correction::Room(room) => Ok(room),
        _ => Err(RoomCommandError::new(
            "room.redesign.not_room",
            format!("profile `{}` has no room correction", profile.id),
        )),
    }
}

pub(super) fn load_design_input(
    app_data: &Path,
    profile: &Profile,
) -> Result<StoredDesignInput, RoomCommandError> {
    let room = room_ref_of(profile)?;
    recover_interrupted_restore(app_data, profile)?;
    let folder = Path::new(&room.path)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let text = match fs::read_to_string(app_data.join(folder).join(DESIGN_INPUT_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(RoomCommandError::new(
                "room.redesign.no_input",
                "this room was saved before target switching; measure it again to switch targets",
            ))
        }
        Err(error) => return Err(io_error("read design input", error)),
    };
    serde_json::from_str(&text)
        .map_err(|error| RoomCommandError::new("room.redesign.input", error.to_string()))
}

/// Design toward `room_target` from the profile's stored design input.
pub(super) fn redesign_blocking(
    app_data: &Path,
    profile: &Profile,
    room_target: RoomTargetSpec,
) -> Result<(StoredDesignInput, RoomDesignResult), RoomCommandError> {
    let stored = load_design_input(app_data, profile)?;
    if stored.fitted {
        return Err(RoomCommandError::new(
            "room.redesign.finished",
            "this is a finished correction, not a measurement, so it has no target",
        ));
    }
    let design = design_from_input_with(
        DesignInput {
            analysis_id: stored.analysis.analysis_id.clone(),
            sample_rate: stored.analysis.sample_rate,
            points: stored.analysis.magnitude.clone(),
            analysis: Some(stored.analysis.clone()),
        },
        DesignOptions {
            target: profile.eq.target.params.unwrap_or_default(),
            caps: Some(stored.caps.into()),
            correct_level: stored.correct_level,
            align_arrival: Some(stored.align_arrival),
            room_target: Some(room_target),
            fit_magnitude: false,
            channel_selection: stored.channel_selection.clone(),
        },
    )?;
    Ok((stored, design))
}

/// Re-design toward `room_target`, then rewrite the room profile and save the
/// speaker profile. Everything the user set on the profile is kept.
pub(super) fn apply_target_blocking(
    app_data: &Path,
    store: &ProfileStore,
    profile_id: &str,
    room_target: RoomTargetSpec,
) -> Result<Profile, RoomCommandError> {
    let mut profile = store
        .get(profile_id)
        .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
    let (stored, design) = redesign_blocking(app_data, &profile, room_target)?;
    let room_profile_path = app_data.join(&room_ref_of(&profile)?.path);
    let existing = RoomProfile::load(&room_profile_path)
        .map_err(|error| RoomCommandError::new("room.redesign.room_profile", error.to_string()))?;
    let created_at = existing
        .created_at
        .clone()
        .unwrap_or_else(|| utc_timestamp(unix_seconds()));
    let rebuilt = build_room_profile(
        profile_id,
        &stored.analysis,
        &design,
        existing.measurements,
        existing.positions,
        existing.mic,
        created_at,
    )?;
    let room_json = rebuilt
        .to_json_pretty()
        .map_err(|error| RoomCommandError::new("room.save.invalid", error.to_string()))?;
    if let Correction::Room(room) = &mut profile.correction {
        room.bands = profile_bands(&design);
        room.preamp_db = design.preamp_db as f32;
        room.channel_delay_ms = design.channel_delay_ms;
        room.target = design.room_target;
    }
    name_room_file(&mut profile, &sha256_hex(room_json.as_bytes()));
    profile.safety.headroom_db = (-design.preamp_db).max(0.0) as f32;
    // Validate before writing so a rejected profile leaves both files as they were.
    profile
        .validate()
        .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
    let staged = StagedRoom::new(app_data, profile_id)?;
    if let Some(live) = room_profile_path.parent() {
        copy_dir_all(live, &staged.dir)?;
    }
    fs::write(staged.dir.join("profile.json"), room_json.as_bytes())
        .map_err(|error| io_error("write room profile", error))?;
    staged.install(store, &profile, |error| {
        RoomCommandError::new("room.redesign.profile", error.to_string())
    })
}

/// Re-design a saved room profile toward another room target from its stored
/// measurements. Nothing is written; the UI shows the result to compare.
#[tauri::command]
pub async fn room_redesign(
    profile_id: String,
    room_target: RoomTargetSpec,
    app: AppHandle,
    store: State<'_, ProfileStore>,
) -> Result<RoomDesignResult, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = store
            .get(&profile_id)
            .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
        redesign_blocking(&app_data, &profile, room_target).map(|(_, design)| design)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Whether a saved room profile still has the stored design input a target
/// redesign or a seat check needs. A finished correction has none. Reads only;
/// writes nothing.
#[tauri::command]
pub async fn room_has_design_input(
    profile_id: String,
    app: AppHandle,
    store: State<'_, ProfileStore>,
) -> Result<bool, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profile = store
            .get(&profile_id)
            .map_err(|error| RoomCommandError::new("room.redesign.profile", error.to_string()))?;
        match load_design_input(&app_data, &profile) {
            Ok(stored) => Ok(!stored.fitted),
            Err(error) if error.code == "room.redesign.no_input" => Ok(false),
            Err(error) => Err(error),
        }
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Re-design toward `room_target`, save the new filters into the room and
/// speaker profiles, and play them now when the output that plays uses them.
#[tauri::command]
pub async fn room_apply_target(
    profile_id: String,
    room_target: RoomTargetSpec,
    app: AppHandle,
    store: State<'_, ProfileStore>,
) -> Result<Profile, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        apply_target_blocking(&app_data, &store, &profile_id, room_target)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))??;
    crate::correction_commands::profile_changed(&app, &saved)
        .map_err(|error| RoomCommandError::new("room.redesign.correction", error.message))?;
    // The menu bar ticks the saved target the correction now uses.
    crate::tray::refresh(&app);
    Ok(saved)
}
