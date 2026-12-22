use super::*;

#[test]
fn saves_room_and_nf_profile_documents_into_a_temp_root() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let analysis = simulated();
    let design = design_for(&analysis);
    let result = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        SaveRequest {
            name: "Demo room (simulated)".to_string(),
            analysis: analysis.clone(),
            design,
            mic: Some(RoomMicInput {
                model: Some("UMIK-1".to_string()),
                serial: Some("0000001".to_string()),
                orientation: Some("90".to_string()),
                calibration_text: Some(
                    include_str!("../../../../../fixtures/room/mic/synthetic-umik-90.txt")
                        .to_string(),
                ),
            }),
            captures: Vec::new(),
            profile_id: None,
            activate: true,
            allow_missing_ir: false,
        },
    )
    .expect("save");

    assert_eq!(
        result.room_profile.schema_version,
        ROOM_PROFILE_SCHEMA_VERSION
    );
    assert_eq!(result.room_profile.measurements.len(), 1);
    assert!(result.room_profile.mic.calibration.is_some());
    assert!(result
        .room_profile
        .filter
        .bands
        .iter()
        .all(|band| band.gain_db >= -12.0 && band.gain_db <= 6.0));
    let Correction::Room(room_ref) = &result.profile.correction else {
        panic!("expected room correction");
    };
    assert_eq!(room_ref.profile_id, result.profile.id);
    assert_eq!(
        room_ref.path,
        format!("room/{}/profile.json", result.profile.id)
    );
    assert_eq!(room_ref.bands.len(), result.room_profile.filter.bands.len());
    assert_eq!(room_ref.preamp_db, result.room_profile.filter.preamp_db);
    assert_eq!(
        room_ref.bands[0].gain_db,
        result.room_profile.filter.bands[0].gain_db
    );
    assert!(
        result.profile.eq.user_eq.parametric.bands.is_empty(),
        "room correction must not be mirrored into the user EQ"
    );
    assert!(result.profile.eq.user_eq.preamp_db.abs() < 1e-6);
    assert_eq!(
        result
            .profile
            .eq
            .target
            .shape
            .as_ref()
            .map(|shape| shape.ear_gain_db),
        Some(0.0)
    );
    assert!(result.room_profile_path.starts_with("room/"));
    assert!(result.ir_path.ends_with("ir/impulse.wav"));
    assert!(temp.path.join(&result.room_profile_path).exists());
    assert!(temp.path.join(&result.ir_path).exists());

    let loaded =
        RoomProfile::load(temp.path.join(&result.room_profile_path)).expect("load room profile");
    assert_eq!(loaded.id, result.room_profile.id);
    assert_eq!(loaded.measurements, result.room_profile.measurements);
    assert_eq!(loaded.filter.bands, result.room_profile.filter.bands);
    assert_eq!(
        loaded.target.curve.len(),
        result.room_profile.target.curve.len()
    );
    let listed = store.list().expect("list");
    assert_eq!(
        listed.active_id.as_deref(),
        Some(result.profile.id.as_str())
    );
    assert!(listed
        .profiles
        .iter()
        .any(|row| row.id == result.profile.id && row.kind == "room"));
    let profile = store.get(&result.profile.id).expect("profile");
    assert_eq!(profile.name, "Demo room (simulated)");
    let Correction::Room(room_ref) = profile.correction else {
        panic!("expected room correction");
    };
    assert_eq!(room_ref.sha256.len(), 64);
    assert_eq!(room_ref.target, None);
    let bytes = fs::read(temp.path.join(&result.room_profile_path)).expect("read room json");
    assert_eq!(sha256_hex(&bytes), room_ref.sha256);
}

#[test]
fn saved_profile_records_the_room_target() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let analysis = simulated();
    let room_target = RoomTargetSpec {
        preset: RoomTargetPreset::CinemaSmall,
        ..RoomTargetSpec::default()
    };
    let design = design_blocking(
        Some(analysis.analysis_id.clone()),
        None,
        TargetParams::default(),
        None,
        false,
        None,
        Some(room_target.clone()),
    )
    .expect("design");
    let result = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        SaveRequest {
            name: "Cinema".to_string(),
            analysis,
            design,
            mic: None,
            captures: Vec::new(),
            profile_id: None,
            activate: true,
            allow_missing_ir: false,
        },
    )
    .expect("save");
    let Correction::Room(room_ref) = store.get(&result.profile.id).expect("profile").correction
    else {
        panic!("expected room correction");
    };
    assert_eq!(room_ref.target, Some(room_target));
}

#[test]
fn saving_the_same_name_updates_the_same_ids() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let analysis = simulated();
    let design = design_for(&analysis);
    let request = |analysis: RoomAnalysis, design: RoomDesignResult| SaveRequest {
        name: "Living room".to_string(),
        analysis,
        design,
        mic: None,
        captures: Vec::new(),
        profile_id: None,
        activate: true,
        allow_missing_ir: false,
    };
    let first = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        request(analysis.clone(), design.clone()),
    )
    .expect("first save");
    let second =
        save_room_profile_blocking(temp.path.clone(), store.clone(), request(analysis, design))
            .expect("second save");
    assert_eq!(first.profile.id, second.profile.id);
    assert_eq!(store.list().expect("list").profiles.len(), 1);
}

#[test]
fn a_refine_replaces_the_room_profile_in_place() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let first =
        save_room_profile_blocking(temp.path.clone(), store.clone(), save_request("Den", None))
            .expect("first save");
    // The person renames the profile, binds it to a device and saves a target.
    let mut edited = store.get(&first.profile.id).expect("profile");
    edited.name = "Den speakers".to_string();
    edited.output.device_uid = "BuiltInSpeakerDevice".to_string();
    edited.output.platform = "macos".to_string();
    let Correction::Room(room) = &mut edited.correction else {
        panic!("expected room correction");
    };
    room.saved_targets.push(nf_profile::SavedRoomTarget {
        name: "Late night".to_string(),
        target: RoomTargetSpec::default(),
    });
    store.save(&edited).expect("save edits");

    let refined = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        save_request("Ignored name", Some(&first.profile.id)),
    )
    .expect("refine save");
    assert_eq!(refined.profile.id, first.profile.id);
    let listed = store.list().expect("list");
    assert_eq!(listed.profiles.len(), 1);
    assert_eq!(listed.active_id.as_deref(), Some(first.profile.id.as_str()));
    let stored = store.get(&first.profile.id).expect("profile");
    assert_eq!(stored.name, "Den speakers");
    assert_eq!(stored.output.device_uid, "BuiltInSpeakerDevice");
    let Correction::Room(room) = stored.correction else {
        panic!("expected room correction");
    };
    assert_eq!(room.saved_targets.len(), 1);
    assert_eq!(room.saved_targets[0].name, "Late night");
    assert_eq!(room.path, format!("room/{}/profile.json", first.profile.id));
}

#[test]
fn a_save_without_a_profile_id_creates_a_profile() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let first =
        save_room_profile_blocking(temp.path.clone(), store.clone(), save_request("Den", None))
            .expect("first save");
    let second = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        save_request("Studio", None),
    )
    .expect("second save");
    assert_ne!(first.profile.id, second.profile.id);
    assert_eq!(store.list().expect("list").profiles.len(), 2);
}

#[test]
fn a_refine_of_an_unknown_profile_is_refused() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    for id in ["room-missing", "../escape"] {
        let error = save_room_profile_blocking(
            temp.path.clone(),
            store.clone(),
            save_request("Den", Some(id)),
        )
        .unwrap_err();
        assert_eq!(error.code, "room.save.unknown_profile", "{id}");
    }
    assert!(store.list().expect("list").profiles.is_empty());
}

#[test]
fn rew_analysis_cannot_be_saved_without_an_ir() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let text = include_str!("../../../../../fixtures/room/rew/synthetic-response.txt");
    let analysis = analyze_rew_text(text, "synthetic-response.txt".to_string()).expect("rew");
    let design = design_blocking(
        None,
        Some(analysis.magnitude.clone()),
        TargetParams::default(),
        None,
        false,
        None,
        None,
    )
    .expect("design");
    let error = save_room_profile_blocking(
        temp.path.clone(),
        store,
        SaveRequest {
            name: "REW only".to_string(),
            analysis,
            design,
            mic: None,
            captures: Vec::new(),
            profile_id: None,
            activate: true,
            allow_missing_ir: false,
        },
    )
    .unwrap_err();
    assert_eq!(error.code, "room.save.no_ir");
}

#[test]
fn microphone_fixture_parses_with_canonical_correction() {
    let text = include_str!("../../../../../fixtures/room/mic/synthetic-umik-90.txt");
    let summary = mic_summary(text).expect("mic");
    assert_eq!(summary.serial.as_deref(), Some("0000001"));
    assert_eq!(summary.point_count, summary.points.len());
    assert!(summary.sensitivity_dbfs_at_94_db.is_none());
    assert!(summary.sens_factor_db.is_some());
    assert!(summary.min_hz <= 1_000.0 && summary.max_hz >= 1_000.0);
    assert_eq!(summary.sha256.len(), 64);
    assert!(summary.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let reference = summary
        .correction
        .iter()
        .find(|point| (point.hz - 1_000.0).abs() < f64::EPSILON)
        .expect("1 kHz correction");
    assert!(reference.db.abs() < 1e-12);
}

#[test]
fn microphone_line_errors_keep_the_line() {
    let error = mic_summary("20 0\n20 1\n").unwrap_err();
    assert_eq!(error.code, "room.mic.line");
    assert_eq!(error.line, Some(2));
}

#[test]
fn a_new_measurement_never_replaces_another_profile_of_the_same_name() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let save = |name: &str, preset: &str| {
        let analysis = simulate_analysis(preset).expect("simulate");
        let design = design_for(&analysis);
        let request = SaveRequest {
            analysis,
            design,
            ..save_request(name, None)
        };
        save_room_profile_blocking(temp.path.clone(), store.clone(), request).expect("save")
    };
    let first = save("客厅", "medium-room");
    let mut edited = first.profile.clone();
    edited.eq.user_eq.preamp_db = -3.0;
    store.save(&edited).expect("edit");
    let room_file = temp.path.join(&first.room_profile_path);
    let room_bytes = fs::read(&room_file).expect("room");

    let second = save("書斎", "small-treated");
    let third = save("書斎", "bright-office");

    assert_eq!(store.list().expect("list").profiles.len(), 3);
    assert_ne!(second.profile.id, third.profile.id);
    assert_eq!(store.get(&edited.id).expect("first kept"), edited);
    assert_eq!(fs::read(&room_file).expect("room kept"), room_bytes);
}

#[test]
fn saving_a_measurement_again_keeps_the_version_it_replaces() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let first =
        save_room_profile_blocking(temp.path.clone(), store.clone(), save_request("Den", None))
            .expect("first save");
    let mut edited = first.profile.clone();
    edited.eq.user_eq.preamp_db = -3.0;
    store.save(&edited).expect("edit");

    let again =
        save_room_profile_blocking(temp.path.clone(), store.clone(), save_request("Den", None))
            .expect("second save");

    assert_eq!(again.profile.id, first.profile.id);
    assert_eq!(again.profile.eq.user_eq, edited.eq.user_eq);
    let previous = restore_profile_blocking(&temp.path, &store, &first.profile.id, "previous")
        .expect("the version before can be kept");
    assert_eq!(previous, edited);
}
