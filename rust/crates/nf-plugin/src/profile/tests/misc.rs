use super::*;

#[test]
fn list_profiles_sorts_names_and_skips_active_and_invalid_documents() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("b-profile", "Beta"));
    write_profile(temp.path(), &profile("a-profile", "Alpha"));
    write_active(temp.path(), "b-profile");
    fs::write(temp.path().join("broken.json"), "{ not json").expect("write invalid profile");
    fs::write(temp.path().join("notes.txt"), "ignored").expect("write non-json");

    let profiles = list_profiles(temp.path());
    assert_eq!(profiles.len(), 2);
    assert_eq!(profiles[0].name, "Alpha");
    assert_eq!(profiles[0].id, "a-profile");
    assert_eq!(profiles[1].name, "Beta");
}

#[test]
fn target_override_replaces_the_profile_target_in_the_compiled_bank() {
    let temp = TempDir::new();
    let mut selected = profile("target", "Target");
    selected.eq.target = TargetRef::from_preset(TargetPreset::Flat);
    write_profile(temp.path(), &selected);

    let flat = load_profile_by_id(temp.path(), "target").expect("flat target profile");
    let preference = load_profile_by_id_with_target(
        temp.path(),
        "target",
        &TargetSettings {
            mode: TargetMode::Preference,
            ..TargetSettings::default()
        },
    )
    .expect("preference target profile");

    let flat_low = flat.eq.graphic.bands_db[0];
    let preference_low = preference.eq.graphic.bands_db[0];
    assert!(
        preference_low > flat_low + 1.0,
        "Preference should lift the low band above Flat ({preference_low} vs {flat_low})"
    );
    assert!(preference.target.is_some());
    assert_ne!(preference.eq_without_target, preference.eq);
}

#[test]
fn runtime_snapshot_carries_the_curves_and_target_label() {
    let temp = TempDir::new();
    let mut selected = profile("snapshot", "Snapshot");
    selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Test".to_string(),
        source: "user.txt".to_string(),
        file_sha256: "d".repeat(64),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![parametric_band()],
        points: Vec::new(),
        preamp_db: 0.0,
    });
    write_profile(temp.path(), &selected);

    let target = TargetSettings {
        mode: TargetMode::Custom,
        bass_db: 5.0,
        tilt_db_at_20k: -4.0,
        treble_db: 2.0,
    };
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("snapshot".to_string()),
    });
    assert!(runtime
        .refresh_with_target(48_000, "{}", Some(temp.path()), target)
        .is_some());
    let snapshot = runtime.editor_snapshot(48_000, vec![], target);
    assert_eq!(snapshot.target_label, "Custom");
    assert_eq!(snapshot.target_mode, TargetMode::Custom);
    assert_eq!(snapshot.correction_db.len(), crate::snapshot::GRAPH_POINTS);
    assert_eq!(snapshot.result_db.len(), crate::snapshot::GRAPH_POINTS);
    assert!(snapshot.target_db[0] > 1.0);
    // The band of the correction, at its own frequency.
    let deepest = snapshot.correction_db.iter().copied().fold(0.0, f32::min);
    assert!((deepest + 3.0).abs() < 0.05, "{deepest}");
    assert!(snapshot.corrects);
}

#[test]
fn a_target_alone_is_not_a_correction() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("flat", "Flat"));
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("flat".to_string()),
    });
    let banks = runtime.refresh(48_000, "{}", Some(temp.path()));
    assert!(banks.is_some());
    let target = TargetSettings::default();
    let from_profile = runtime.editor_snapshot(48_000, vec![], target);
    assert!(from_profile.changes_the_sound() && !from_profile.corrects);

    let preference = TargetSettings {
        mode: TargetMode::Preference,
        ..target
    };
    let mut runtime = ProfileRuntime::new(ProfileSelection::default());
    let flat = crate::correction::default_correction_json();
    let banks = runtime.refresh_with_target(48_000, &flat, None, preference);
    assert!(banks.is_some());
    let selected = runtime.editor_snapshot(48_000, vec![], preference);
    assert!(selected.changes_the_sound() && !selected.corrects);
}

#[test]
fn fixed_mode_also_reads_the_systemwide_flag_from_active_json() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("fixed", "Fixed"));
    write_profile(temp.path(), &profile("active-one", "Active"));
    fs::write(
        temp.path().join(ACTIVE_FILE),
        r#"{"id":"active-one","systemwide":true,"outputDeviceUid":"dev-1"}"#,
    )
    .expect("write active pointer");

    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("fixed".to_string()),
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
    let status = runtime.status();
    assert!(status.systemwide_correction);
    assert_eq!(status.systemwide_device_uid.as_deref(), Some("dev-1"));
    assert_eq!(status.profile_id.as_deref(), Some("fixed"));
}

#[test]
fn stored_correction_applies_an_explicit_target_but_profile_mode_does_not() {
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db[0] = -6.0;
    let json = serde_json::to_string(&eq).expect("stored eq json");

    let mut runtime = ProfileRuntime::new(ProfileSelection::default());
    assert!(runtime
        .refresh_with_target(
            48_000,
            &json,
            None,
            TargetSettings {
                mode: TargetMode::Profile,
                ..TargetSettings::default()
            },
        )
        .is_some());
    let profile_mode = runtime.editor_snapshot(48_000, vec![], TargetSettings::default());
    assert!(profile_mode.target_db.iter().all(|value| *value == 0.0));

    let preference = TargetSettings {
        mode: TargetMode::Preference,
        ..TargetSettings::default()
    };
    assert!(runtime
        .refresh_with_target(48_000, &json, None, preference)
        .is_some());
    let with_target = runtime.editor_snapshot(48_000, vec![], preference);
    assert!(with_target.target_db[0] > 1.0);
    // The played result includes automatic headroom. A strong Preference
    // target overshoots 0 dBFS at the bass, so headroom pulls the result
    // curve back under 0 dB rather than letting it rise with the target.
    assert!(
        with_target.result_db.iter().all(|value| *value <= 0.01),
        "played result must stay at or below 0 dB with headroom on"
    );
}

#[cfg(unix)]
#[test]
fn desktop_profiles_dir_ignores_a_relative_xdg_data_home() {
    let base = |vars: &[(&str, &str)]| {
        xdg_data_home(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.into())
        })
    };
    let home = ("HOME", "/home/ana");
    assert_eq!(
        base(&[("XDG_DATA_HOME", "/data"), home]).as_deref(),
        Some(Path::new("/data"))
    );
    assert_eq!(
        base(&[("XDG_DATA_HOME", "data"), home]).as_deref(),
        Some(Path::new("/home/ana/.local/share"))
    );
    assert_eq!(base(&[("XDG_DATA_HOME", "data")]).as_deref(), None);
    assert_eq!(base(&[]).as_deref(), None);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn selection_from_json_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = ProfileSelection::from_json(&text);
    }

    #[test]
    fn selection_from_json_never_panics_on_mutated_sample(text in mutated_text(valid_selection_json())) {
        let _ = ProfileSelection::from_json(&text);
    }
}
