//! Saving a room profile and its nf-profile document, and the save command.

#[allow(clippy::wildcard_imports)]
use super::*;
use nf_profile::{SavedRoomTarget, MAX_SAVED_ROOM_TARGETS};

pub(super) struct SaveRequest {
    pub(super) name: String,
    pub(super) analysis: RoomAnalysis,
    pub(super) design: RoomDesignResult,
    pub(super) mic: Option<RoomMicInput>,
    /// IRs resolved from the capture store for a measured survey; empty for a
    /// WAV import or simulation, which falls back to the cached seat IR.
    pub(super) captures: Vec<ResolvedCapture>,
    /// A refine replaces this existing room profile in place instead of
    /// creating one, so its name, bindings and saved targets stay.
    pub(super) profile_id: Option<String>,
    /// Make the stored profile active and apply its correction to the live stage.
    pub(super) activate: bool,
    /// Allow saving magnitude-only imports without an IR sidecar.
    pub(super) allow_missing_ir: bool,
    /// Targets named during the survey, which the room keeps.
    pub(super) saved_targets: Vec<SavedRoomTarget>,
}

/// The targets `kept` in a room with those of a survey: the same name is
/// replaced, a new one is added.
fn merge_saved_targets(kept: &mut Vec<SavedRoomTarget>, named: Vec<SavedRoomTarget>) {
    for target in named {
        let same = kept
            .iter()
            .position(|saved| saved.name.trim() == target.name.trim());
        match same {
            Some(index) => kept[index] = target,
            None if kept.len() < MAX_SAVED_ROOM_TARGETS => kept.push(target),
            // The Target step counts both lists, so only an old draft gets here.
            None => tracing::warn!("no room to keep the target `{}`", target.name),
        }
    }
}

/// The stored room profile a refine replaces, or an error for an unknown id.
fn replaced_room_profile(store: &ProfileStore, id: &str) -> Result<Profile, RoomCommandError> {
    let unknown = || {
        RoomCommandError::new(
            "room.save.unknown_profile",
            format!("no room profile with id {id}"),
        )
    };
    let profile = store.get(id).map_err(|error| match error {
        crate::profile_store::StoreError::NotFound(_)
        | crate::profile_store::StoreError::InvalidId(_) => unknown(),
        other => RoomCommandError::new("room.save.profile", other.to_string()),
    })?;
    match profile.correction {
        Correction::Room(_) => Ok(profile),
        _ => Err(unknown()),
    }
}

/// Whether two analyses came from the same recordings or the same file.
fn same_measurement(left: &RoomAnalysis, right: &RoomAnalysis) -> bool {
    if !left.survey_id.is_empty() || !right.survey_id.is_empty() {
        return left.survey_id == right.survey_id;
    }
    left.magnitude.len() == right.magnitude.len()
        && left.magnitude.iter().zip(&right.magnitude).all(|(a, b)| {
            // The stored copy went through JSON.
            (a.hz - b.hz).abs() < 1e-6 && (a.db - b.db).abs() < 1e-6
        })
}

/// The profile that owns its room folder and holds this same measurement.
fn holds_measurement(app_data: &Path, profile: &Profile, analysis: &RoomAnalysis) -> bool {
    room_ref_of(profile).is_ok_and(|room| {
        room.profile_id == profile.id
            && load_design_input(app_data, profile)
                .is_ok_and(|stored| same_measurement(&stored.analysis, analysis))
    })
}

/// Where a new save goes: the id, and the profile it replaces when that already
/// holds this same measurement. Another measurement keeps its profile and its
/// room folder, so the new one gets the next free number behind `name`.
fn new_profile_slot(
    app_data: &Path,
    store: &ProfileStore,
    name: &str,
    analysis: &RoomAnalysis,
) -> (String, Option<Profile>) {
    // A resumed survey can have another name than the room it saved.
    if !analysis.survey_id.is_empty() {
        let list = store.list().map(|list| list.profiles).unwrap_or_default();
        let saved = list
            .iter()
            .filter_map(|summary| store.get(&summary.id).ok())
            .find(|profile| holds_measurement(app_data, profile, analysis));
        if let Some(profile) = saved {
            return (profile.id.clone(), Some(profile));
        }
    }
    let base = format!("room-{}", slug(name));
    let mut number = 1;
    loop {
        let id = match number {
            1 => base.clone(),
            _ => format!("{base}-{number}"),
        };
        match store.get(&id) {
            Ok(profile) if holds_measurement(app_data, &profile, analysis) => {
                return (id, Some(profile));
            }
            Ok(_) => {}
            // A room folder outlives its profile while another profile names it.
            Err(crate::profile_store::StoreError::NotFound(_))
                if !app_data.join("room").join(&id).exists() =>
            {
                return (id, None);
            }
            Err(_) => {}
        }
        number += 1;
    }
}

/// `name`, with a number behind it when another profile already has that name.
fn free_name(store: &ProfileStore, name: String) -> Result<String, RoomCommandError> {
    let list = store
        .list()
        .map_err(|error| RoomCommandError::new("room.save.profile", error.to_string()))?;
    let taken: Vec<String> = list
        .profiles
        .iter()
        .map(|profile| profile.name.to_lowercase())
        .collect();
    // "Den 2" goes on as "Den 3", not as "Den 2 2".
    let numbered = name
        .rsplit_once(' ')
        .and_then(|(stem, digits)| Some((stem, digits.parse::<u8>().ok()?)));
    let (stem, last) = numbered.unwrap_or((&name, 1));
    let mut number = u32::from(last);
    let mut free = name.clone();
    while taken.contains(&free.to_lowercase()) {
        number += 1;
        free = format!("{stem} {number}");
    }
    Ok(free)
}

pub(super) fn save_room_profile_blocking(
    app_data: PathBuf,
    store: ProfileStore,
    request: SaveRequest,
) -> Result<RoomSaveResult, RoomCommandError> {
    let replaced = request
        .profile_id
        .as_deref()
        .map(|id| replaced_room_profile(&store, id))
        .transpose()?;
    let name = match &replaced {
        Some(profile) => profile.name.clone(),
        None => request.name.trim().to_string(),
    };
    if name.is_empty() {
        return Err(RoomCommandError::new(
            "room.save.invalid",
            "profile name must not be empty",
        ));
    }
    if request.analysis.captures.len() != request.captures.len() {
        return Err(RoomCommandError::new(
            "room.save.no_ir",
            "the survey captures are no longer in the desktop store; run the analysis again",
        ));
    }
    let cached = {
        let guard = lock_cache()?;
        guard.get(&request.analysis.analysis_id).cloned()
    };
    if request.captures.is_empty() && cached.is_none() && !request.allow_missing_ir {
        return Err(RoomCommandError::new(
            "room.save.no_ir",
            "this analysis has no impulse response in the session cache; import a WAV or simulate again",
        ));
    }
    let (id, replaced) = match replaced {
        Some(profile) => (profile.id.clone(), Some(profile)),
        None => new_profile_slot(&app_data, &store, &name, &request.analysis),
    };
    // Saving the same measurement again keeps the name the person gave its profile.
    let name = match &replaced {
        Some(found) => found.name.clone(),
        None => free_name(&store, name)?,
    };
    let created_at = utc_timestamp(unix_seconds());
    if let Some(previous) = &replaced {
        backup_previous_profile(&app_data, &id, previous)?;
    }
    let staged = StagedRoom::new(&app_data, &id)?;
    let room_dir = &staged.dir;
    let ir_dir = room_dir.join("ir");
    fs::create_dir_all(&ir_dir).map_err(|error| io_error("create room directory", error))?;
    let (mic_ref, calibration_applied) = build_mic_ref(room_dir, request.mic)?;
    let (measurements, positions) = if request.captures.is_empty() {
        match cached {
            Some(cached)
                if request.analysis.ir_available
                    && !cached.samples.is_empty()
                    && cached.summary.kind != "rew" =>
            {
                let direct_delay_samples = request
                    .analysis
                    .direct_delay_samples
                    .unwrap_or(0.0)
                    .round()
                    .clamp(0.0, f64::from(u32::MAX))
                    as u32;
                if let Some(right_samples) = cached.right_samples.as_ref() {
                    let left_path = ir_dir.join("impulse-L.wav");
                    let right_path = ir_dir.join("impulse-R.wav");
                    write_ir_sidecar(&left_path, &cached.samples, cached.sample_rate)?;
                    write_ir_sidecar(&right_path, right_samples, cached.sample_rate)?;
                    let left_bytes =
                        fs::read(&left_path).map_err(|error| io_error("read IR sidecar", error))?;
                    let right_bytes = fs::read(&right_path)
                        .map_err(|error| io_error("read IR sidecar", error))?;
                    let left_sidecar = RoomSidecar {
                        path: "ir/impulse-L.wav".to_string(),
                        sha256: sha256_hex(&left_bytes),
                    };
                    let right_sidecar = RoomSidecar {
                        path: "ir/impulse-R.wav".to_string(),
                        sha256: sha256_hex(&right_bytes),
                    };
                    let snr_db = request.analysis.snr_db.map(|value| value as f32);
                    let measurements = vec![
                        RoomMeasurement {
                            id: "p0-L".to_string(),
                            channel: RoomChannel::Left,
                            ir: left_sidecar,
                            direct_delay_samples,
                            snr_db,
                            calibration_applied,
                        },
                        RoomMeasurement {
                            id: "p0-R".to_string(),
                            channel: RoomChannel::Right,
                            ir: right_sidecar,
                            direct_delay_samples,
                            snr_db,
                            calibration_applied,
                        },
                    ];
                    let positions = vec![RoomPositionIndex {
                        id: "p0".to_string(),
                        label: "Seat".to_string(),
                        channels: vec!["L".to_string(), "R".to_string()],
                        measurements: vec!["p0-L".to_string(), "p0-R".to_string()],
                    }];
                    (measurements, positions)
                } else {
                    let ir_path = ir_dir.join("impulse.wav");
                    write_ir_sidecar(&ir_path, &cached.samples, cached.sample_rate)?;
                    let ir_bytes =
                        fs::read(&ir_path).map_err(|error| io_error("read IR sidecar", error))?;
                    let ir_sidecar = RoomSidecar {
                        path: "ir/impulse.wav".to_string(),
                        sha256: sha256_hex(&ir_bytes),
                    };
                    let measurement = RoomMeasurement {
                        id: "p0-L".to_string(),
                        channel: RoomChannel::Left,
                        ir: ir_sidecar,
                        direct_delay_samples,
                        snr_db: request.analysis.snr_db.map(|value| value as f32),
                        calibration_applied,
                    };
                    (
                        vec![measurement],
                        vec![RoomPositionIndex {
                            id: "p0".to_string(),
                            label: "Seat".to_string(),
                            channels: vec!["L".to_string()],
                            measurements: vec!["p0-L".to_string()],
                        }],
                    )
                }
            }
            _ if request.allow_missing_ir => (Vec::new(), Vec::new()),
            _ => {
                return Err(RoomCommandError::new(
                    "room.save.no_ir",
                    if request.analysis.ir_available {
                        "this analysis has no impulse response in the session cache; import a WAV or simulate again"
                    } else {
                        "REW text is magnitude-only; import a mono WAV impulse response to save a room profile"
                    },
                ));
            }
        }
    } else {
        write_capture_measurements(&ir_dir, &request.captures, calibration_applied)?
    };
    let room_profile = build_room_profile(
        &id,
        &request.analysis,
        &request.design,
        measurements,
        positions,
        mic_ref,
        created_at.clone(),
    )?;
    let room_json = room_profile
        .to_json_pretty()
        .map_err(|error| RoomCommandError::new("room.save.invalid", error.to_string()))?;
    let room_json_bytes = room_json.as_bytes();
    let room_sha256 = sha256_hex(room_json_bytes);
    let room_profile_path = room_dir.join("profile.json");
    fs::write(&room_profile_path, room_json_bytes)
        .map_err(|error| io_error("write room profile", error))?;
    write_design_input(room_dir, &request.analysis, &request.design)?;
    let mut profile = build_profile_document(
        &id,
        &name,
        &request.analysis,
        &request.design,
        &room_sha256,
        created_at,
    );
    if let Some(previous) = replaced {
        // Only the measurement changes: keep what the person set on the profile.
        profile.output = OutputBinding {
            sample_rate: profile.output.sample_rate,
            ..previous.output
        };
        profile.extra = previous.extra;
        if let (Correction::Room(room), Correction::Room(old)) =
            (&mut profile.correction, previous.correction)
        {
            room.saved_targets = old.saved_targets;
        }
    }
    if let Correction::Room(room) = &mut profile.correction {
        merge_saved_targets(&mut room.saved_targets, request.saved_targets);
    }
    let saved = staged.install(&store, &profile, |error| match error {
        crate::profile_store::StoreError::InvalidId(_) => {
            RoomCommandError::new("room.save.invalid", "generated profile id is invalid")
        }
        other => RoomCommandError::new("room.save.profile", other.to_string()),
    })?;
    let ir_paths: Vec<String> = room_profile
        .measurements
        .iter()
        .map(|measurement| format!("room/{id}/{}", measurement.ir.path))
        .collect();
    let ir_path = ir_paths
        .first()
        .cloned()
        .unwrap_or_else(|| format!("room/{id}/ir/impulse.wav"));
    Ok(RoomSaveResult {
        profile: saved,
        room_profile,
        room_profile_path: format!("room/{id}/profile.json"),
        ir_path,
        ir_paths,
        sha256: room_sha256,
        activated: request.activate,
    })
}

/* ------------------------------------------------------------------ */
/* Tauri commands                                                      */
/* ------------------------------------------------------------------ */

/// Arguments of `room_save_profile`, sent by the UI as one `request` object.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSaveCommand {
    pub name: String,
    pub analysis: RoomAnalysis,
    pub design: RoomDesignResult,
    pub mic: Option<RoomMicInput>,
    pub profile_id: Option<String>,
    pub activate: Option<bool>,
    /// The output that was measured, which gets the correction. `None` is the
    /// one that plays.
    pub output: Option<String>,
    pub allow_missing_ir: Option<bool>,
    #[serde(default)]
    pub saved_targets: Vec<SavedRoomTarget>,
}

/// Persist a room profile + IR sidecar and create the matching `nf-profile`
/// document. With `activate` the measured output uses it from now on.
#[tauri::command]
pub async fn room_save_profile(
    request: RoomSaveCommand,
    app: AppHandle,
    store: State<'_, ProfileStore>,
    state: State<'_, AppState>,
) -> Result<RoomSaveResult, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    let handles: Vec<String> = request
        .analysis
        .captures
        .iter()
        .map(|capture| capture.handle.clone())
        .collect();
    let captures = if handles.is_empty() {
        Vec::new()
    } else {
        state
            .captures
            .resolve(&request.analysis.survey_id, &handles)
            .map_err(capture_error)?
    };
    let output = request.output;
    let saved = tauri::async_runtime::spawn_blocking(move || {
        save_room_profile_blocking(
            app_data,
            store,
            SaveRequest {
                name: request.name,
                analysis: request.analysis,
                design: request.design,
                mic: request.mic,
                captures,
                profile_id: request.profile_id,
                activate: request.activate.unwrap_or(true),
                allow_missing_ir: request.allow_missing_ir.unwrap_or(false),
                saved_targets: request.saved_targets,
            },
        )
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))??;
    // The captures stay in the store so the survey can be refined later. The
    // UI releases them with `room_release_survey` when the survey is
    // discarded, a newer refine replaces it, or the profile is deleted.
    let applied = if saved.activated {
        crate::correction_commands::set_output_correction(&app, output.as_deref(), &saved.profile)
    } else {
        crate::correction_commands::profile_changed(&app, &saved.profile)
    };
    applied.map_err(|error| RoomCommandError::new("room.save.correction", error.message))?;
    let _ = app.emit(crate::tray::PROFILE_EVENT, ());
    crate::tray::refresh(&app);
    Ok(saved)
}
