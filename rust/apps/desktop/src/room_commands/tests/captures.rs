use super::*;

#[test]
fn phone_transfer_reads_take_pairs_from_the_store() {
    let store = CaptureStore::new();
    let reference = [
        insert_impulse_capture(&store, "s1", "ref-1", "Ref 1", CaptureChannel::Left),
        insert_impulse_capture(&store, "s1", "ref-2", "Ref 2", CaptureChannel::Left),
    ];
    let phone = [
        insert_impulse_capture(&store, "s1", "phone-1", "Phone 1", CaptureChannel::Left),
        insert_impulse_capture(&store, "s1", "phone-2", "Phone 2", CaptureChannel::Left),
    ];
    let request = PhoneTransferRequest {
        survey_id: "s1".to_string(),
        reference_handles: reference.to_vec(),
        phone_handles: phone.to_vec(),
        reference_mic_text: None,
        phone_name: "Test phone".to_string(),
    };
    let result = phone_transfer_blocking(&store, &request).expect("transfer");
    assert_eq!(result.takes, 2);
    assert!(result.file_text.contains("* Phone: Test phone"));
    assert!(result.points.iter().all(|point| point.db.abs() < 0.2));
    assert!(result.spread_db < 0.05);
}

#[test]
fn phone_transfer_needs_matching_pairs() {
    let store = CaptureStore::new();
    let reference = [
        insert_impulse_capture(&store, "s1", "ref-1", "Ref 1", CaptureChannel::Left),
        insert_impulse_capture(&store, "s1", "ref-2", "Ref 2", CaptureChannel::Left),
    ];
    let phone = [insert_impulse_capture(
        &store,
        "s1",
        "phone-1",
        "Phone 1",
        CaptureChannel::Left,
    )];
    let request = PhoneTransferRequest {
        survey_id: "s1".to_string(),
        reference_handles: reference.to_vec(),
        phone_handles: phone.to_vec(),
        reference_mic_text: None,
        phone_name: "Test phone".to_string(),
    };
    let error = phone_transfer_blocking(&store, &request).expect_err("pairs must match");
    assert!(format!("{error:?}").contains("room.phone_transfer.pairs"));
}

#[test]
fn phone_transfer_refuses_a_name_that_breaks_the_file() {
    let store = CaptureStore::new();
    let request = PhoneTransferRequest {
        survey_id: "s1".to_string(),
        reference_handles: Vec::new(),
        phone_handles: Vec::new(),
        reference_mic_text: None,
        phone_name: "Pixel\n* Sens Factor = 0".to_string(),
    };
    let error = phone_transfer_blocking(&store, &request).expect_err("newline in name");
    assert!(format!("{error:?}").contains("room.phone_transfer.name"));
}

#[test]
fn analyses_live_captures_per_channel_and_caches_the_average() {
    let (store, handles) = survey_store();
    let analysis = analyze_captures_blocking(&store, "survey-a", &handles, None, &HashMap::new())
        .expect("analysis");
    assert_eq!(analysis.kind, "measured");
    assert_eq!(analysis.survey_id, "survey-a");
    assert_eq!(analysis.captures.len(), 6);
    // Left and right are captured separately at each spot: three spots.
    let convergence = analysis.convergence.expect("convergence");
    assert_eq!(convergence.spots, 3);
    assert_eq!(
        Some(convergence.spots),
        analysis
            .channels
            .as_ref()
            .map(|channels| channels.positions)
    );
    assert!(analysis.ir_available);
    assert_eq!(analysis.sample_rate, DEFAULT_SAMPLE_RATE);
    assert!(analysis.direct_delay_ms.unwrap() > 0.0);
    assert!(analysis.rt60.is_some());
    assert_eq!(analysis.rt60_bands.len(), RT60_CENTERS_HZ.len());
    assert!(analysis.magnitude.len() >= 100);
    assert!(analysis.magnitude.iter().all(|point| point.db.is_finite()));
    assert!(analysis.source.starts_with("Measured: "));
    assert!(analysis
        .notes
        .iter()
        .any(|note| note.contains("average of 3 spots")));
    let channels = analysis.channels.as_ref().expect("per-channel analysis");
    assert_eq!(channels.positions, 3);
    let left = channels.left.as_ref().expect("left");
    let right = channels.right.as_ref().expect("right");
    assert_eq!(left.points, 3);
    assert_eq!(right.points, 3);
    assert_eq!(left.spots.len(), 3);
    assert!(left
        .spots
        .iter()
        .all(|spot| spot.magnitude.len() == left.magnitude.len()));
    assert!(left.magnitude.len() >= 100);
    assert_eq!(left.magnitude.len(), right.magnitude.len());
    let difference = left
        .magnitude
        .iter()
        .zip(right.magnitude.iter())
        .map(|(left, right)| (left.db - right.db).abs())
        .fold(0.0_f64, f64::max);
    assert!(
        difference > 0.5,
        "asymmetric L/R captures must yield different curves (got {difference})"
    );
    let level_match = channels.level_match_db.expect("level match");
    assert!(
        level_match > 3.0,
        "the quieter right channel must be reported (got {level_match})"
    );
    assert!(channels.delay_match_ms.is_some());

    // The averaged analysis is cached, so design by id works.
    assert!(lock_cache()
        .expect("cache")
        .get(&analysis.analysis_id)
        .is_some());
    let design = design_blocking(
        Some(analysis.analysis_id.clone()),
        None,
        TargetParams::default(),
        None,
        true,
        None,
        None,
    )
    .expect("per-channel design");
    let delay = channels.delay_match_ms.unwrap();
    assert!(
        delay.abs() > 0.1 && delay.abs() < 20.0,
        "asymmetric arrivals: {delay}"
    );
    assert!((f64::from(design.channel_delay_ms.left) - (-delay).max(0.0)).abs() < 1e-5);
    assert!((f64::from(design.channel_delay_ms.right) - delay.max(0.0)).abs() < 1e-5);
    let profile = build_profile_document(
        "rm",
        "Room",
        &analysis,
        &design,
        &"a".repeat(64),
        "2026-01-01T00:00:00Z".into(),
    );
    let restored = Profile::from_json(&profile.to_json().unwrap()).unwrap();
    let Correction::Room(room) = restored.correction else {
        panic!("room profile")
    };
    assert_eq!(room.channel_delay_ms, design.channel_delay_ms);
    let disabled = design_blocking(
        Some(analysis.analysis_id.clone()),
        None,
        TargetParams::default(),
        None,
        false,
        Some(false),
        None,
    )
    .unwrap();
    assert_eq!(disabled.channel_delay_ms, Default::default());
    assert_eq!(design.analysis_id, analysis.analysis_id);
    let designs = design.channels.as_ref().expect("per-channel design");
    assert!(!designs.left.bands.is_empty());
    assert!(!designs.right.bands.is_empty());
    assert!(designs.left.bands.iter().all(|band| band.channel == "left"));
    assert!(designs
        .right
        .bands
        .iter()
        .all(|band| band.channel == "right"));
    assert!(designs.left.gain_trim_db < 0.0, "the louder left is cut");
    assert_eq!(designs.right.gain_trim_db, 0.0);
    assert!(designs
        .left
        .bands
        .iter()
        .any(|band| band.kind == "highShelf"));
    let left_bands: Vec<(i64, i64)> = designs
        .left
        .bands
        .iter()
        .filter(|band| band.kind == "peaking")
        .map(|band| {
            (
                (band.hz * 10.0).round() as i64,
                (band.gain_db * 100.0).round() as i64,
            )
        })
        .collect();
    let right_bands: Vec<(i64, i64)> = designs
        .right
        .bands
        .iter()
        .filter(|band| band.kind == "peaking")
        .map(|band| {
            (
                (band.hz * 10.0).round() as i64,
                (band.gain_db * 100.0).round() as i64,
            )
        })
        .collect();
    assert!(
        left_bands != right_bands,
        "an asymmetric room must produce different L/R bands"
    );
    assert_eq!(design.preamp_db, design.preamp_db.min(0.0));
    // Bands stay within the room schema's total budget.
    assert!(design.bands.len() <= nf_room::MAX_ROOM_FILTER_BANDS);
    // Asymmetric rooms produce different per-channel curves.
    let design_difference = designs
        .left
        .corrected
        .iter()
        .zip(designs.right.corrected.iter())
        .map(|(left, right)| (left.db - right.db).abs())
        .fold(0.0_f64, f64::max);
    assert!(
        design_difference > 0.2,
        "L/R designs must not be forced to a shared curve (got {design_difference})"
    );

    // Saving writes every position and both channels, not just the seat.
    let resolved = store
        .resolve(&analysis.survey_id, &handles)
        .expect("resolve for save");
    let temp = TempDir::new();
    let profile_store = ProfileStore::new(temp.path.join("profiles"));
    let saved = save_room_profile_blocking(
        temp.path.clone(),
        profile_store.clone(),
        SaveRequest {
            name: "Measured room".to_string(),
            analysis: analysis.clone(),
            design,
            mic: None,
            captures: resolved,
            profile_id: None,
            activate: true,
            allow_missing_ir: false,
            saved_targets: Vec::new(),
        },
    )
    .expect("save measured room");
    assert_eq!(saved.room_profile.measurements.len(), 6);
    assert_eq!(saved.room_profile.positions.len(), 3);
    assert_eq!(saved.ir_paths.len(), 6);
    assert!(saved
        .ir_paths
        .iter()
        .all(|path| temp.path.join(path).exists()));
    for position in &saved.room_profile.positions {
        assert_eq!(position.channels, vec!["L".to_string(), "R".to_string()]);
        assert_eq!(position.measurements.len(), 2);
    }
    assert!(saved
        .room_profile
        .measurements
        .iter()
        .any(|measurement| measurement.channel == RoomChannel::Right));
    assert!(saved.activated);

    let loaded =
        RoomProfile::load(temp.path.join(&saved.room_profile_path)).expect("load room profile");
    assert_eq!(loaded.measurements.len(), 6);
    assert_eq!(loaded.positions.len(), 3);

    // An older single-IR profile (no positions index, no per-band channel)
    // still loads; the new fields are additive.
    let mut legacy: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(temp.path.join(&saved.room_profile_path)).unwrap(),
    )
    .unwrap();
    legacy.as_object_mut().unwrap().remove("positions");
    if let Some(bands) = legacy["filter"]["bands"].as_array_mut() {
        for band in bands {
            band.as_object_mut().unwrap().remove("channel");
        }
    }
    if let Some(measurements) = legacy["measurements"].as_array_mut() {
        measurements.truncate(1);
    }
    let legacy_profile = RoomProfile::from_json(&legacy.to_string()).expect("legacy profile");
    assert!(legacy_profile.positions.is_empty());
    assert_eq!(legacy_profile.measurements.len(), 1);
}

#[test]
fn rejects_empty_or_mixed_rate_capture_handles() {
    let (store, handles) = survey_store();
    let error =
        analyze_captures_blocking(&store, "survey-a", &[], None, &HashMap::new()).unwrap_err();
    assert_eq!(error.code, "room.analyze.empty");

    let mut mixed = crate::capture_store::NewCapture {
        survey_id: "survey-a".to_string(),
        point_id: "p9".to_string(),
        label: "Point 9".to_string(),
        channel: CaptureChannel::Left,
        sample_rate: 44_100,
        samples: synthetic_ir(0.0, 1.0),
        arrival_ms: None,
        clipped: false,
        drift_ppm: None,
        drift_warning: None,
    };
    mixed.samples.truncate(4_000);
    let mixed_handle = store.insert(mixed).expect("mixed-rate capture").handle;
    let mut mixed_handles = handles;
    mixed_handles.push(mixed_handle);
    let error =
        analyze_captures_blocking(&store, "survey-a", &mixed_handles, None, &HashMap::new())
            .unwrap_err();
    assert_eq!(error.code, "room.analyze.sample_rate");
}

#[test]
fn analysis_rejects_unknown_foreign_and_duplicate_handles() {
    let (store, handles) = survey_store();
    let foreign =
        analyze_captures_blocking(&store, "survey-b", &handles, None, &HashMap::new()).unwrap_err();
    assert_eq!(foreign.code, "capture.foreign");

    let unknown = analyze_captures_blocking(
        &store,
        "survey-a",
        &["survey-a/p9/left".to_string()],
        None,
        &HashMap::new(),
    )
    .unwrap_err();
    assert_eq!(unknown.code, "capture.unknown");

    let duplicate = analyze_captures_blocking(
        &store,
        "survey-a",
        &[handles[0].clone(), handles[0].clone()],
        None,
        &HashMap::new(),
    )
    .unwrap_err();
    assert_eq!(duplicate.code, "capture.duplicate");
}

#[test]
fn both_channel_captures_apply_to_both_sides() {
    let store = CaptureStore::new();
    let handles: Vec<String> = ["p0", "p1", "p2"]
        .iter()
        .enumerate()
        .map(|(index, point)| {
            insert_capture(
                &store,
                "survey-mono",
                point,
                &format!("Point {}", index + 1),
                CaptureChannel::Both,
                index as f64 * 0.1,
                1.0,
            )
        })
        .collect();
    let analysis =
        analyze_captures_blocking(&store, "survey-mono", &handles, None, &HashMap::new())
            .expect("mono analysis");
    let channels = analysis.channels.expect("channels");
    let left = channels.left.expect("left");
    assert_eq!(left.points, 3);
    assert_eq!(left.channel, "summed");
    assert_eq!(channels.right.expect("right").points, 3);
    assert_eq!(channels.level_match_db, None);
    assert_eq!(channels.delay_match_ms, None);
    let design = design_blocking(
        Some(analysis.analysis_id.clone()),
        None,
        TargetParams::default(),
        None,
        false,
        None,
        None,
    )
    .expect("mono design");
    assert!(
        design.channels.is_none(),
        "one both-channel sweep should design a shared filter"
    );
    assert!(design.bands.iter().all(|band| band.channel == "both"));
}

#[test]
fn level_and_arrival_compare_only_spots_measured_on_both_speakers() {
    let store = CaptureStore::new();
    let mut handles = Vec::new();
    for (point, channel, offset, gain) in [
        ("p0", CaptureChannel::Left, 0.0, 1.0),
        ("p0", CaptureChannel::Right, 0.0, 1.0),
        // The right sweep of this louder, later spot is missing.
        ("p1", CaptureChannel::Left, 1.0, 4.0),
    ] {
        handles.push(insert_capture(
            &store, "survey-a", point, point, channel, offset, gain,
        ));
    }
    let analysis = analyze_captures_blocking(&store, "survey-a", &handles, None, &HashMap::new())
        .expect("analysis");
    let channels = analysis.channels.expect("channels");
    assert!(channels.level_match_db.expect("level").abs() < 1e-9);
    assert!(channels.delay_match_ms.expect("delay").abs() < 1e-9);
}

#[test]
fn more_treble_from_one_speaker_is_not_a_level_difference() {
    let shelf = nf_eq::BiquadCoeffs::new(
        FilterKind::HighShelf,
        DEFAULT_SAMPLE_RATE as f32,
        8_000.0,
        6.0,
        0.7,
    );
    let left = synthetic_ir(0.0, 1.0);
    let (mut x, mut y) = ([0.0; 2], [0.0; 2]);
    let right: Vec<f64> = left
        .iter()
        .map(|&input| {
            let output = shelf.b0 * input + shelf.b1 * x[0] + shelf.b2 * x[1]
                - shelf.a1 * y[0]
                - shelf.a2 * y[1];
            (x, y) = ([input, x[0]], [output, y[0]]);
            output
        })
        .collect();
    let store = CaptureStore::new();
    let handles =
        [(CaptureChannel::Left, left), (CaptureChannel::Right, right)].map(|(channel, samples)| {
            let capture = crate::capture_store::NewCapture {
                survey_id: "survey-a".to_string(),
                point_id: "p0".to_string(),
                label: "Main seat".to_string(),
                channel,
                sample_rate: DEFAULT_SAMPLE_RATE,
                samples,
                arrival_ms: None,
                clipped: false,
                drift_ppm: None,
                drift_warning: None,
            };
            store.insert(capture).expect("insert").handle
        });
    let analysis = analyze_captures_blocking(&store, "survey-a", &handles, None, &HashMap::new())
        .expect("analysis");
    let difference = analysis.channels.expect("channels").level_match_db;
    let difference = difference.expect("both speakers");
    assert!(difference.abs() < 0.1, "{difference:.2} dB");
}
