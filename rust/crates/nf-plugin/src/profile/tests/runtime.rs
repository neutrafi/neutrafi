use super::*;

#[test]
fn room_profile_loads_through_the_runtime_without_rejection() {
    let temp = TempDir::new();
    let mut selected = profile("room-runtime", "Room runtime");
    selected.correction = Correction::Room(nf_profile::RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_runtime".to_string(),
        path: "room/rm_runtime/profile.json".to_string(),
        sha256: "c".repeat(64),
        bands: vec![
            nf_eq::ParametricBand {
                frequency_hz: 90.0,
                gain_db: -4.0,
                channel: nf_eq::Channel::Both,
                ..parametric_band()
            },
            nf_eq::ParametricBand {
                frequency_hz: 400.0,
                gain_db: 2.0,
                channel: nf_eq::Channel::Left,
                ..parametric_band()
            },
        ],
        preamp_db: -2.0,
        target: None,
        saved_targets: Vec::new(),
    });
    write_profile(temp.path(), &selected);

    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("room-runtime".to_string()),
    });
    let banks = runtime
        .refresh(48_000, "{}", Some(temp.path()))
        .expect("room profile is accepted");
    assert_eq!(banks.correction.stage_count(), 2);
    assert_eq!(
        banks.correction.source(),
        nf_correction::CorrectionSource::Room
    );
    assert_eq!(runtime.status().state, ProfileRuntimeState::Loaded);
}

#[test]
fn no_target_mode_adds_a_second_target_to_a_room_profile() {
    let temp = TempDir::new();
    let mut selected = profile("room-target", "Room target");
    selected.correction = Correction::Room(nf_profile::RoomRef {
        channel_delay_ms: Default::default(),
        profile_id: "rm_target".to_string(),
        path: "room/rm_target/profile.json".to_string(),
        sha256: "c".repeat(64),
        bands: vec![
            nf_eq::ParametricBand {
                frequency_hz: 90.0,
                gain_db: -4.0,
                channel: nf_eq::Channel::Both,
                ..parametric_band()
            },
            nf_eq::ParametricBand {
                frequency_hz: 400.0,
                gain_db: 2.0,
                channel: nf_eq::Channel::Left,
                ..parametric_band()
            },
        ],
        preamp_db: -2.0,
        target: None,
        saved_targets: Vec::new(),
    });
    selected.eq.target = TargetRef::from_preset(TargetPreset::Preference);
    write_profile(temp.path(), &selected);

    for mode in [
        TargetMode::Profile,
        TargetMode::Preference,
        TargetMode::Flat,
        TargetMode::Custom,
    ] {
        let target = TargetSettings {
            mode,
            ..TargetSettings::default()
        };
        let loaded = load_profile_by_id_with_target(temp.path(), "room-target", &target)
            .expect("room profile");
        assert_eq!(loaded.target, None, "{mode:?}");

        let mut runtime = ProfileRuntime::new(ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("room-target".to_string()),
        });
        runtime
            .refresh_with_target(48_000, "{}", Some(temp.path()), target)
            .expect("room profile");
        let snapshot = runtime.editor_snapshot(48_000, vec![], target);
        assert!(snapshot.room);
        assert_eq!(snapshot.target_label, "Room");
    }
}

#[test]
fn active_pointer_reports_systemwide_correction() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("studio", "Studio room"));
    fs::write(
        temp.path().join(ACTIVE_FILE),
        serde_json::to_string(&json!({
            "id": "studio",
            "systemwide": true,
            "outputDeviceUid": "AppleUSBAudioEngine:RME:Babyface"
        }))
        .expect("serialise pointer"),
    )
    .expect("write active");

    let loaded = load_active_profile(temp.path()).expect("active profile loads");
    assert!(loaded.systemwide_correction);

    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
    assert!(runtime.status().systemwide_correction);
}

#[test]
fn oversized_profile_document_is_rejected_before_parsing() {
    let temp = TempDir::new();
    let path = temp.path().join("huge.json");
    fs::write(&path, "x".repeat(MAX_PROFILE_JSON_BYTES + 1)).expect("write huge profile");
    assert!(matches!(
        load_profile_by_id(temp.path(), "huge"),
        Err(ProfileLoadError::TooLarge { .. })
    ));
}

#[test]
fn profile_id_mismatch_is_rejected() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("actual", "Actual"));
    fs::rename(
        temp.path().join("actual.json"),
        temp.path().join("requested.json"),
    )
    .expect("rename");
    assert!(matches!(
        load_profile_by_id(temp.path(), "requested"),
        Err(ProfileLoadError::IdMismatch { .. })
    ));
}
