use super::*;

fn error_code(error: &RoomCommandError) -> String {
    let value = serde_json::to_value(error).expect("serialize");
    value["code"].as_str().expect("code").to_string()
}

fn design_toward(analysis: &RoomAnalysis, target: RoomTargetSpec) -> RoomDesignResult {
    design_blocking(
        Some(analysis.analysis_id.clone()),
        None,
        TargetParams::default(),
        None,
        false,
        None,
        Some(target),
    )
    .expect("design")
}

fn save(
    temp: &TempDir,
    store: &ProfileStore,
    name: &str,
    analysis: RoomAnalysis,
    design: RoomDesignResult,
    profile_id: Option<&str>,
) -> RoomSaveResult {
    save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        SaveRequest {
            name: name.to_string(),
            analysis,
            design,
            mic: None,
            captures: Vec::new(),
            profile_id: profile_id.map(str::to_string),
            activate: true,
            allow_missing_ir: false,
        },
    )
    .expect("save")
}

#[test]
fn restoring_previous_after_a_refine_brings_back_filters_target_and_room_files() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let analysis = simulated();
    let old_target = RoomTargetSpec {
        preset: RoomTargetPreset::CinemaSmall,
        ..RoomTargetSpec::default()
    };
    let new_target = RoomTargetSpec {
        preset: RoomTargetPreset::StudioFlat,
        ..RoomTargetSpec::default()
    };
    let old_design = design_toward(&analysis, old_target.clone());
    let new_design = design_toward(&analysis, new_target.clone());
    let first = save(&temp, &store, "Den", analysis.clone(), old_design, None);
    let mut edited = store.get(&first.profile.id).expect("profile");
    edited.name = "Den speakers".to_string();
    edited.output.device_uid = "BuiltInSpeakerDevice".to_string();
    store.save(&edited).expect("edit");
    let old_room_path = temp.path.join(&first.room_profile_path);
    let old_room_bytes = fs::read(&old_room_path).expect("old room");

    let refined = save(
        &temp,
        &store,
        "Ignored name",
        analysis,
        new_design,
        Some(&first.profile.id),
    );
    let new_room_bytes = fs::read(&old_room_path).expect("new room");
    assert_ne!(old_room_bytes, new_room_bytes);
    assert_ne!(refined.profile, edited);

    let restored = restore_profile_blocking(&temp.path, &store, &first.profile.id, "previous")
        .expect("restore previous");
    assert_eq!(restored, edited);
    let Correction::Room(room) = &restored.correction else {
        panic!("expected room correction");
    };
    assert_eq!(room.target, Some(old_target));
    assert_eq!(
        fs::read(&old_room_path).expect("restored room"),
        old_room_bytes
    );
    assert_eq!(
        room.sha256,
        sha256_hex(&old_room_bytes),
        "the restored document points at the restored room file"
    );
    assert_eq!(
        store.active_id().expect("active"),
        Some(first.profile.id.clone())
    );

    // The refined version is kept too, so Use new filter can switch back.
    let again = restore_profile_blocking(&temp.path, &store, &first.profile.id, "refined")
        .expect("restore refined");
    assert_eq!(again, refined.profile);
    assert_eq!(
        fs::read(&old_room_path).expect("refined room"),
        new_room_bytes
    );
    let Correction::Room(room) = &again.correction else {
        panic!("expected room correction");
    };
    assert_eq!(room.target, Some(new_target));
}

#[test]
fn restoring_a_version_that_was_never_kept_is_refused_without_writing() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let analysis = simulated();
    let design = design_toward(&analysis, RoomTargetSpec::default());
    let saved = save(&temp, &store, "Den", analysis, design, None);
    let before = store.get(&saved.profile.id).expect("profile");
    let error =
        restore_profile_blocking(&temp.path, &store, &saved.profile.id, "previous").unwrap_err();
    assert_eq!(error_code(&error), "room.restore.missing");
    assert_eq!(store.get(&saved.profile.id).expect("profile kept"), before);
}

#[test]
fn a_failed_staging_step_leaves_the_live_room_untouched() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let analysis = simulated();
    let old_design = design_toward(
        &analysis,
        RoomTargetSpec {
            preset: RoomTargetPreset::CinemaSmall,
            ..RoomTargetSpec::default()
        },
    );
    let new_design = design_toward(
        &analysis,
        RoomTargetSpec {
            preset: RoomTargetPreset::StudioFlat,
            ..RoomTargetSpec::default()
        },
    );
    let first = save(&temp, &store, "Den", analysis.clone(), old_design, None);
    let refined = save(
        &temp,
        &store,
        "Den",
        analysis,
        new_design,
        Some(&first.profile.id),
    );
    let live_room = temp.path.join("room").join(&first.profile.id);
    let live_profile = live_room.join("profile.json");
    let live_before = fs::read(&live_profile).expect("live room");
    let staging_file = temp
        .path
        .join("room")
        .join(format!("{}.staging", first.profile.id));
    fs::write(&staging_file, b"not a folder").expect("block staging");

    let error =
        restore_profile_blocking(&temp.path, &store, &first.profile.id, "previous").unwrap_err();
    assert_eq!(error_code(&error), "io");
    assert_eq!(
        fs::read(&live_profile).expect("live room kept"),
        live_before,
        "the live room folder must be untouched when staging fails"
    );
    assert!(live_room.is_dir());
    assert_eq!(
        store.get(&first.profile.id).expect("current profile kept"),
        refined.profile
    );
}

#[test]
fn restoring_refuses_a_backup_whose_room_file_does_not_match_its_document() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let analysis = simulated();
    let design = design_toward(&analysis, RoomTargetSpec::default());
    let first = save(&temp, &store, "Den", analysis.clone(), design, None);
    let refined = save(
        &temp,
        &store,
        "Den",
        analysis,
        design_toward(
            &simulated(),
            RoomTargetSpec {
                preset: RoomTargetPreset::StudioFlat,
                ..RoomTargetSpec::default()
            },
        ),
        Some(&first.profile.id),
    );
    let backup_room = temp
        .path
        .join("room")
        .join(format!("{}.previous", first.profile.id))
        .join("room")
        .join("profile.json");
    fs::write(&backup_room, b"{}").expect("corrupt backup");
    let error =
        restore_profile_blocking(&temp.path, &store, &first.profile.id, "previous").unwrap_err();
    assert_eq!(error_code(&error), "room.restore.mismatch");
    assert_eq!(
        store.get(&first.profile.id).expect("current kept"),
        refined.profile
    );
}

/// A profile that was refined once: the saved result of the refine, and its live room folder.
fn refined_room(temp: &TempDir, store: &ProfileStore) -> (RoomSaveResult, PathBuf) {
    let analysis = simulated();
    let toward = |preset| {
        design_toward(
            &analysis,
            RoomTargetSpec {
                preset,
                ..RoomTargetSpec::default()
            },
        )
    };
    let old_design = toward(RoomTargetPreset::CinemaSmall);
    let new_design = toward(RoomTargetPreset::StudioFlat);
    let first = save(temp, store, "Den", analysis.clone(), old_design, None);
    let id = first.profile.id.as_str();
    let refined = save(temp, store, "Den", analysis, new_design, Some(id));
    let live = temp.path.join("room").join(id);
    (refined, live)
}

/// Both versions can still be chosen, and the files match their document.
fn assert_both_versions_restore(temp: &TempDir, store: &ProfileStore, refined: &RoomSaveResult) {
    let id = refined.profile.id.as_str();
    for version in ["previous", "refined"] {
        let restored = restore_profile_blocking(&temp.path, store, id, version)
            .unwrap_or_else(|error| panic!("restore {version}: {}", error.message));
        let Correction::Room(room) = &restored.correction else {
            panic!("expected room correction");
        };
        let live = fs::read(temp.path.join(&room.path)).expect("live room");
        assert_eq!(sha256_hex(&live), room.sha256, "{version}");
    }
    assert_eq!(store.get(id).expect("profile"), refined.profile);
}

#[test]
fn a_crash_after_the_live_room_moved_aside_loses_no_version() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, live) = refined_room(&temp, &store);
    fs::rename(&live, live.with_extension("old")).expect("move aside");

    let restored = redesign_blocking(&temp.path, &refined.profile, RoomTargetSpec::default());
    assert!(restored.is_ok(), "{:?}", restored.err().map(|e| e.message));
    assert!(live.is_dir());

    fs::rename(&live, live.with_extension("old")).expect("move aside again");
    assert_both_versions_restore(&temp, &store, &refined);
}

#[test]
fn a_crash_before_the_document_was_saved_loses_no_version() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let (refined, live) = refined_room(&temp, &store);
    // The older room files are in place, the document still names the refined ones.
    fs::rename(&live, live.with_extension("old")).expect("move aside");
    fs::rename(live.with_extension("previous").join("room"), &live).expect("install");
    let copy = live.with_extension("previous").join("room");
    fs::create_dir_all(&copy).expect("slot");
    for file in ["profile.json", "design-input.json"] {
        fs::copy(live.join(file), copy.join(file)).expect("copy");
    }

    assert_both_versions_restore(&temp, &store, &refined);
}
