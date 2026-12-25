use super::*;

#[test]
fn timestamps_are_iso_8601_utc() {
    assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
    assert_eq!(utc_timestamp(1_784_764_800), "2026-07-23T00:00:00Z");
}

#[test]
fn room_design_uses_the_room_target_curve() {
    let room_target = RoomTargetSpec {
        preset: RoomTargetPreset::StudioFlat,
        ..RoomTargetSpec::default()
    };
    let result = design_blocking(
        None,
        Some(sloped_points(0.0)),
        TargetParams::default(),
        None,
        false,
        None,
        Some(room_target.clone()),
    )
    .expect("design");
    assert_eq!(result.room_target.as_ref(), Some(&room_target));
    let want = centred(|hz| room_target.response_db(hz));
    for point in &result.target {
        assert!((point.db - want(point.hz)).abs() < 1e-9);
    }
}

#[test]
fn room_adaptive_fits_the_slope_from_the_measurement() {
    let room_target = RoomTargetSpec {
        preset: RoomTargetPreset::RoomAdaptive,
        ..RoomTargetSpec::default()
    };
    let result = design_blocking(
        None,
        Some(sloped_points(-1.0)),
        TargetParams::default(),
        None,
        false,
        None,
        Some(room_target),
    )
    .expect("design");
    let used = result.room_target.expect("room target");
    assert!((used.adaptive_slope_db_per_oct - -1.0).abs() < 1e-6);
    let want = centred(|hz| used.response_db(hz));
    for point in &result.target {
        assert!((point.db - want(point.hz)).abs() < 1e-9);
    }
}

#[test]
fn room_design_without_room_target_keeps_the_legacy_curve() {
    let params = TargetParams::default();
    let result = design_blocking(
        None,
        Some(sloped_points(0.0)),
        params,
        None,
        false,
        None,
        None,
    )
    .expect("design");
    assert_eq!(result.room_target, None);
    assert!(!result.correct_level);
    let want = centred(|hz| room_target_db(&params, hz));
    for point in &result.target {
        assert!((point.db - want(point.hz)).abs() < 1e-9);
    }
}

#[test]
fn invalid_room_target_is_rejected() {
    let room_target = RoomTargetSpec {
        night_amount: 2.0,
        ..RoomTargetSpec::default()
    };
    let error = design_blocking(
        None,
        Some(sloped_points(0.0)),
        TargetParams::default(),
        None,
        false,
        None,
        Some(room_target),
    )
    .unwrap_err();
    assert_eq!(error.code, "room.design.target");
}

#[test]
fn save_writes_the_design_input() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let stored = load_design_input(&temp.path, &result.profile).expect("design input");
    assert!(stored.analysis.magnitude.len() >= 8);
    assert!(!stored.correct_level);
}

#[test]
fn redesign_previews_another_target_without_writing() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let room_json = temp.path.join(&result.room_profile_path);
    let before = fs::read(&room_json).expect("read room json");
    let room_target = RoomTargetSpec {
        preset: RoomTargetPreset::StudioFlat,
        ..RoomTargetSpec::default()
    };
    let started = std::time::Instant::now();
    let (_, design) =
        redesign_blocking(&temp.path, &result.profile, room_target.clone()).expect("redesign");
    let elapsed = started.elapsed();
    println!("redesign took {elapsed:?}");
    // It takes about 0.1 s. A busy computer or a coverage build needs far more.
    assert!(elapsed < std::time::Duration::from_secs(10), "{elapsed:?}");
    assert_eq!(design.room_target.as_ref(), Some(&room_target));
    for point in &design.target {
        assert!((point.db - room_target.response_db(point.hz)).abs() < 1e-9);
    }
    assert_eq!(fs::read(&room_json).expect("read room json"), before);
}

#[test]
fn apply_target_saves_new_filters_and_keeps_user_settings() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let mut profile = result.profile.clone();
    profile.safety.limiter_ceiling_dbfs = -1.0;
    store.save(&profile).expect("save edit");
    let room_target = RoomTargetSpec {
        preset: RoomTargetPreset::TightBass,
        ..RoomTargetSpec::default()
    };
    let (_, preview) =
        redesign_blocking(&temp.path, &profile, room_target.clone()).expect("preview");
    let saved =
        apply_target_blocking(&temp.path, &store, &profile.id, room_target.clone()).expect("apply");
    assert_eq!(saved.safety.limiter_ceiling_dbfs, -1.0);
    let Correction::Room(room) = &saved.correction else {
        panic!("expected room correction");
    };
    assert_eq!(room.target, Some(room_target));
    assert_eq!(room.bands, profile_bands(&preview));
    let bytes = fs::read(temp.path.join(&room.path)).expect("read room json");
    assert_eq!(sha256_hex(&bytes), room.sha256);
    let room_profile =
        RoomProfile::from_json(std::str::from_utf8(&bytes).expect("utf8")).expect("room");
    assert_eq!(room_profile.filter.bands.len(), preview.bands.len());
    assert_eq!(store.get(&profile.id).expect("reload"), saved);
}

#[test]
fn redesign_needs_a_saved_design_input() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let folder = Path::new(&result.room_profile_path)
        .parent()
        .expect("room folder");
    fs::remove_file(temp.path.join(folder).join(DESIGN_INPUT_FILE)).expect("remove");
    let error =
        redesign_blocking(&temp.path, &result.profile, RoomTargetSpec::default()).unwrap_err();
    assert_eq!(error.code, "room.redesign.no_input");
}

#[test]
fn redesign_rejects_profiles_without_room_correction() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let mut profile = result.profile.clone();
    profile.correction = Correction::None;
    let error = redesign_blocking(&temp.path, &profile, RoomTargetSpec::default()).unwrap_err();
    assert_eq!(error.code, "room.redesign.not_room");
}

#[test]
fn partial_amount_corrects_part_of_the_difference() {
    let full = design_blocking(
        None,
        Some(mode_at_80_hz()),
        flat_target(),
        None,
        false,
        None,
        None,
    )
    .expect("full");
    let half = design_blocking(
        None,
        Some(mode_at_80_hz()),
        flat_target(),
        Some(RoomCapsInput {
            amount: 0.5,
            ..RoomCapsInput::default()
        }),
        false,
        None,
        None,
    )
    .expect("half");
    assert_eq!(half.caps.amount, 0.5);
    assert_eq!(full.target, half.target);
    assert_eq!(full.deviation_before, half.deviation_before);
    let full_cut = correction_near(&full, 80.0);
    let half_cut = correction_near(&half, 80.0);
    assert!(full_cut < -6.0, "full {full_cut}");
    assert!(half_cut > -5.5 && half_cut < -2.5, "half {half_cut}");
}

#[test]
fn default_amount_designs_like_before() {
    let implicit = design_blocking(
        None,
        Some(mode_at_80_hz()),
        flat_target(),
        None,
        false,
        None,
        None,
    )
    .expect("implicit");
    let explicit = design_blocking(
        None,
        Some(mode_at_80_hz()),
        flat_target(),
        Some(RoomCapsInput {
            amount: 1.0,
            ..RoomCapsInput::default()
        }),
        false,
        None,
        None,
    )
    .expect("explicit");
    assert_eq!(implicit.bands, explicit.bands);
    assert_eq!(implicit.caps.amount, 1.0);
}

#[test]
fn amount_out_of_range_is_rejected() {
    for amount in [0.05, 1.5, f64::NAN] {
        let error = design_blocking(
            None,
            Some(mode_at_80_hz()),
            flat_target(),
            Some(RoomCapsInput {
                amount,
                ..RoomCapsInput::default()
            }),
            false,
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, "room.design.caps");
    }
}

#[test]
fn range_out_of_bounds_or_reversed_is_rejected() {
    for (min_hz, max_hz) in [
        (10.0, 1_000.0),
        (20.0, 24_000.0),
        (500.0, 500.0),
        (500.0, 100.0),
    ] {
        let error = design_blocking(
            None,
            Some(mode_at_80_hz()),
            flat_target(),
            Some(RoomCapsInput {
                min_hz,
                max_hz,
                ..RoomCapsInput::default()
            }),
            false,
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, "room.design.caps");
    }
    let custom = design_blocking(
        None,
        Some(mode_at_80_hz()),
        flat_target(),
        Some(RoomCapsInput {
            min_hz: 20.0,
            max_hz: 2_000.0,
            ..RoomCapsInput::default()
        }),
        false,
        None,
        None,
    )
    .expect("custom range");
    assert_eq!(custom.caps.min_hz, 20.0);
    assert_eq!(custom.caps.max_hz, 2_000.0);
}

#[test]
fn old_stored_caps_without_amount_load_as_full() {
    let caps: RoomCaps = serde_json::from_str(
        r#"{"maxBoostDb":6,"maxCutDb":12,"maxBands":16,"minHz":20,"maxHz":10000,"nullDepthDb":6,"nullWidthOctaves":0.1667,"maxQ":18}"#,
    )
    .expect("caps");
    assert_eq!(caps.amount, 1.0);
}

#[test]
fn night_is_left_to_the_live_stage() {
    let room_target = RoomTargetSpec {
        night_amount: 1.0,
        ..RoomTargetSpec::default()
    };
    let result = design_blocking(
        None,
        Some(sloped_points(0.0)),
        TargetParams::default(),
        None,
        false,
        None,
        Some(room_target.clone()),
    )
    .expect("design");
    assert_eq!(result.room_target, Some(room_target));
    let without_night = RoomTargetSpec::default();
    let want = centred(|hz| without_night.response_db(hz));
    for point in &result.target {
        assert!((point.db - want(point.hz)).abs() < 1e-9);
    }
}

#[test]
fn profile_export_errors_keep_their_command_codes() {
    let not_room = profile_export_error(ExportError::NotRoom {
        id: "p".to_string(),
    });
    assert_eq!(not_room.code, "room.redesign.not_room");
    assert_eq!(not_room.message, "profile `p` has no room correction");
    let rate = profile_export_error(ExportError::SampleRate { sample_rate: 7_999 });
    assert_eq!(rate.code, "room.export.sample_rate");
    assert_eq!(
        rate.message,
        "sample rate 7999 Hz is outside 8000 to 384000 Hz"
    );
}

#[test]
fn wav_export_errors_keep_the_step_messages() {
    let error = wav_export_error(nf_room::export::WavExportError::Sample(
        hound::Error::TooWide,
    ));
    assert_eq!(error.code, "io");
    assert_eq!(
        error.message,
        "write WAV: The sample has more bits than the destination type."
    );
}

#[test]
fn known_filter_wav_round_trips_within_half_db() {
    let temp = TempDir::new();
    let profile = known_profile(
        vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 320.0,
            gain_db: -6.0,
            q: 2.0,
            channel: nf_eq::Channel::Both,
        }],
        0.0,
    );
    let (channels, stereo) = impulse_channels(&profile, 48_000).expect("impulse");
    assert!(!stereo);
    let wav_path = temp.path.join("known-filter.wav");
    write_impulse_wav(&wav_path, &channels, 48_000).expect("wav");
    let analysis = import_ir_blocking(
        Some(wav_path.to_string_lossy().to_string()),
        None,
        "wav".to_string(),
        None,
    )
    .expect("import wav");
    let design = design_blocking_with(
        Some(analysis.analysis_id.clone()),
        None,
        DesignOptions {
            target: TargetParams::default(),
            caps: Some(normal_caps()),
            correct_level: false,
            align_arrival: Some(false),
            room_target: None,
            fit_magnitude: true,
            channel_selection: Some("both".to_string()),
        },
    )
    .expect("fit");
    let mut worst = 0.0_f64;
    for (target, fitted) in design.target.iter().zip(design.corrected.iter()) {
        if target.hz >= 30.0 && target.hz <= 10_000.0 {
            worst = worst.max((target.db - fitted.db).abs());
        }
    }
    assert!(worst < 0.5, "largest difference was {worst:.3} dB");
}

#[test]
fn flat_measurement_correction_follows_the_target() {
    let temp = TempDir::new();
    let wav_path = temp.path.join("flat.wav");
    write_ir_sidecar(
        &wav_path,
        &{
            let mut samples = vec![0.0; 4_800];
            samples[240] = 1.0;
            samples
        },
        48_000,
    )
    .expect("flat wav");
    let analysis = import_ir_blocking(
        Some(wav_path.to_string_lossy().to_string()),
        None,
        "wav".to_string(),
        None,
    )
    .expect("import flat");
    let design = design_blocking_with(
        Some(analysis.analysis_id.clone()),
        None,
        DesignOptions {
            target: TargetParams::default(),
            caps: Some(normal_caps()),
            correct_level: false,
            align_arrival: Some(false),
            room_target: Some(RoomTargetSpec::default()),
            fit_magnitude: false,
            channel_selection: Some("both".to_string()),
        },
    )
    .expect("design flat measurement");
    assert!(!design.bands.is_empty());
    assert!(
        design.deviation_after.rms_100_300_db < design.deviation_before.rms_100_300_db,
        "before {:?} after {:?}",
        design.deviation_before.rms_100_300_db,
        design.deviation_after.rms_100_300_db
    );
}

#[test]
fn stereo_wav_import_keeps_each_channel_and_saves_without_activating() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let mut left = vec![0.0_f64; 2_048];
    let mut right = vec![0.0_f64; 2_048];
    left[240] = 1.0;
    right[260] = 0.5;
    let wav_path = temp.path.join("stereo.wav");
    write_impulse_wav(&wav_path, &[left, right], 48_000).expect("stereo wav");
    let analysis = import_ir_blocking(
        Some(wav_path.to_string_lossy().to_string()),
        None,
        "wav".to_string(),
        None,
    )
    .expect("import stereo");
    let channels = analysis.channels.as_ref().expect("stereo channels");
    assert!(channels.left.is_some());
    assert!(channels.right.is_some());
    let design = design_blocking_with(
        Some(analysis.analysis_id.clone()),
        None,
        DesignOptions {
            target: TargetParams::default(),
            caps: Some(normal_caps()),
            correct_level: false,
            align_arrival: Some(false),
            room_target: Some(RoomTargetSpec::default()),
            fit_magnitude: false,
            channel_selection: Some("both".to_string()),
        },
    )
    .expect("stereo design");
    assert!(design.bands.iter().any(|band| band.channel == "left"));
    assert!(design.bands.iter().any(|band| band.channel == "right"));
    let saved = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        SaveRequest {
            name: "stereo".to_string(),
            analysis,
            design,
            mic: None,
            captures: Vec::new(),
            profile_id: None,
            activate: false,
            allow_missing_ir: true,
            saved_targets: Vec::new(),
        },
    )
    .expect("save stereo");
    assert!(!saved.activated);
    assert_eq!(store.active_id().expect("pointer"), None);
    assert_eq!(saved.room_profile.measurements.len(), 2);
    assert_eq!(saved.ir_paths.len(), 2);
}

#[test]
fn the_level_of_an_older_measurement_does_not_change_its_design() {
    let room = |level: f64| -> Vec<RoomPoint> {
        sloped_points(-1.0)
            .into_iter()
            .map(|point| RoomPoint {
                hz: point.hz,
                db: point.db + level + 5.0 * (-(point.hz / 80.0).log2().powi(2) / 0.1).exp(),
            })
            .collect()
    };
    let design = |points| {
        design_blocking(
            None,
            Some(points),
            TargetParams::default(),
            None,
            false,
            None,
            None,
        )
        .expect("design")
    };
    let (new, old) = (design(room(0.0)), design(room(3.0)));
    assert!(!new.bands.is_empty());
    assert_eq!(old.bands.len(), new.bands.len());
    for (old, new) in old.bands.iter().zip(&new.bands) {
        assert!((old.gain_db - new.gain_db).abs() < 1e-6 && old.hz == new.hz);
    }
}
