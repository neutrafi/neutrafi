use super::*;

#[test]
fn follow_active_loads_the_desktop_profile() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("studio", "Studio room"));
    write_active(temp.path(), "studio");

    let loaded = load_active_profile(temp.path()).expect("active profile loads");
    assert_eq!(loaded.id, "studio");
    assert_eq!(loaded.name, "Studio room");
    assert_eq!(loaded.designed_sample_rate, 48_000);
    assert!(!loaded.systemwide_correction);
}

#[test]
fn fixed_id_loads_one_profile_without_active_json() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("headphones", "My HD 600"));

    let loaded = load_profile_by_id(temp.path(), "headphones").expect("profile loads");
    assert_eq!(loaded.id, "headphones");
    assert_eq!(loaded.name, "My HD 600");
}

#[test]
fn missing_or_invalid_profile_keeps_the_last_good_bank() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("studio", "Studio room"));
    write_active(temp.path(), "studio");

    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    });
    let first = runtime.refresh(48_000, "{}", Some(temp.path()));
    assert!(first.is_some(), "the initial profile must compile");

    // Missing active.json: no bank, and the desktop has no active profile,
    // which is a neutral state rather than an error. The last good one stays.
    fs::remove_file(temp.path().join(ACTIVE_FILE)).expect("remove active");
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
    let status = runtime.status();
    assert_eq!(status.state, ProfileRuntimeState::NoProfile);
    assert_eq!(status.detail, NO_PROFILE_HINT);
    assert_eq!(status.profile_name.as_deref(), Some("Studio room"));

    // Active pointer to a corrupt document: still no panic and still the
    // previous profile remains the named last-good configuration.
    fs::write(temp.path().join("studio.json"), "not json").expect("corrupt profile");
    write_active(temp.path(), "studio");
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
    assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
    assert_eq!(
        runtime.status().profile_name.as_deref(),
        Some("Studio room")
    );
}

#[test]
fn invalid_profile_ids_are_rejected_before_touching_paths() {
    for id in [
        "",
        "../escape",
        "a/b",
        "a\\b",
        "id with space",
        &"x".repeat(65),
    ] {
        assert!(validate_profile_id(id).is_err(), "`{id}` must be rejected");
    }
    assert!(validate_profile_id("studio-room_1").is_ok());
}

#[test]
fn profile_selection_round_trips_and_rejects_bad_values() {
    let selection = ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("studio-room".to_string()),
    };
    let json = selection.to_json();
    assert_eq!(
        ProfileSelection::from_json(&json).expect("selection parses"),
        selection
    );

    let oversized = "x".repeat(MAX_PROFILE_SETTINGS_BYTES + 1);
    assert!(matches!(
        ProfileSelection::from_json(&oversized),
        Err(ProfileLoadError::TooLarge { .. })
    ));

    assert!(matches!(
        ProfileSelection::from_json(r#"{"mode":"fixed"}"#),
        Err(ProfileLoadError::MissingProfileId)
    ));
    assert!(matches!(
        ProfileSelection::from_json(r#"{"mode":"fixed","profileId":"../bad"}"#),
        Err(ProfileLoadError::InvalidProfileId(_))
    ));

    // A stale id on a non-fixed mode is dropped, not persisted.
    let mut selection =
        ProfileSelection::from_json(r#"{"mode":"followActiveDesktop","profileId":"old"}"#)
            .expect("selection parses");
    assert_eq!(selection.profile_id, None);
    selection.validate().expect("still valid");
}

#[test]
fn storage_mode_stays_on_the_last_good_correction() {
    let json = crate::correction::default_correction_json();
    let mut runtime = ProfileRuntime::new(ProfileSelection::default());
    assert!(runtime.refresh(48_000, &json, None).is_some());
    assert!(runtime.refresh(48_000, "not json", None).is_none());
    assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
}

#[test]
fn a_file_load_error_keeps_the_last_good_bank_and_survives_polling() {
    let json = crate::correction::default_correction_json();
    let mut runtime = ProfileRuntime::new(ProfileSelection::default());
    assert!(runtime.refresh(48_000, &json, None).is_some());
    runtime.report_file_error("bad file at line 2 column 4".to_string());
    assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
    assert_eq!(runtime.status().detail, "bad file at line 2 column 4");

    // A later refresh still builds the last good correction, but the
    // latched error stays visible until a command clears it.
    assert!(runtime.refresh(48_000, &json, None).is_some());
    assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
    assert_eq!(runtime.status().detail, "bad file at line 2 column 4");

    runtime.clear_file_error();
    assert_eq!(
        runtime.status().state,
        ProfileRuntimeState::StoredCorrection
    );
}

#[test]
fn correction_file_reader_caps_size_and_reports_parser_position() {
    let temp = TempDir::new();
    let valid = temp.path().join("valid.json");
    let eq = GlobalEq {
        preamp_db: -3.0,
        ..GlobalEq::default()
    };
    let text = serde_json::to_string(&eq).expect("serialise");
    fs::write(&valid, &text).expect("write valid file");
    assert_eq!(
        read_correction_file(&valid, 48_000).expect("valid correction loads"),
        text
    );

    let bad = temp.path().join("bad.json");
    fs::write(&bad, "{\n  \"enabled\": true,\n  broken\n").expect("write bad file");
    let error = read_correction_file(&bad, 48_000).expect_err("bad JSON must fail");
    assert!(error.contains("line 3"), "{error}");
    assert!(error.contains("column"), "{error}");

    let huge = temp.path().join("huge.json");
    fs::write(&huge, vec![b' '; MAX_CORRECTION_FILE_BYTES + 1]).expect("write huge file");
    let error = read_correction_file(&huge, 48_000).expect_err("oversized file must fail");
    assert!(error.contains("1048576"), "{error}");
}

#[test]
fn compose_splits_correction_and_eq_stages() {
    let mut selected = profile("merge", "Merge");
    selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Test".to_string(),
        source: "user.txt".to_string(),
        file_sha256: "a".repeat(64),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![parametric_band()],
        points: Vec::new(),
        preamp_db: -2.0,
    });
    selected.safety.headroom_db = 3.0;
    selected.eq.user_eq.preamp_db = -1.0;
    selected.eq.user_eq.graphic.bands_db[0] = 2.0;

    // The headphone correction, including its own preamp, belongs to the
    // dedicated correction stage.
    let correction = CorrectionSettings::from_profile(&selected).expect("correction settings");
    assert_eq!(correction.bands.len(), 1);
    assert_eq!(correction.bands[0].gain_db, -3.0);
    assert!((correction.preamp_db - -2.0).abs() < 1e-4);

    // The EQ stage carries the target, user EQ and safety headroom only.
    let (eq, notes) = compose_profile_eq(&selected).expect("composition succeeds");
    assert!(notes.is_empty());
    assert!(eq.parametric.bands.is_empty());
    // -1 (user EQ) - 3 (safety headroom)
    assert!((eq.preamp_db - -4.0).abs() < 1e-4);
    // The target's bass shelf plus the user's +2 dB on the lowest band.
    assert!(eq.graphic.bands_db[0] > 2.0);
    eq.validate().expect("composed EQ is valid");
}

#[test]
fn headphone_correction_at_plus_and_minus_twenty_db_loads_in_the_plugin() {
    // The desktop accepts ±20 dB headphone bands; the plug-in must load the same file.
    let mut selected = profile("hd800", "HD 800");
    let mut boost = parametric_band();
    boost.gain_db = 20.0;
    let mut cut = parametric_band();
    cut.frequency_hz = 3_000.0;
    cut.gain_db = -20.0;
    selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "HD 800".to_string(),
        source: "AutoEq.txt".to_string(),
        file_sha256: "a".repeat(64),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![boost, cut],
        points: Vec::new(),
        preamp_db: -20.0,
    });
    let temp = TempDir::new();
    write_profile(temp.path(), &selected);

    let loaded = load_profile_by_id(temp.path(), "hd800").expect("±20 dB headphone bands load");
    let gains: Vec<f32> = loaded
        .correction
        .bands
        .iter()
        .map(|band| band.gain_db)
        .collect();
    assert_eq!(gains, vec![20.0, -20.0]);
    assert_eq!(loaded.correction.preamp_db, -20.0);
}
