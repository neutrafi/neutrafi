use super::*;

/// Save a file with a peak of `peak_db` at 80 Hz, for the left speaker only.
fn saved_file(temp: &TempDir, store: &ProfileStore, peak_db: f64, finished: bool) -> Profile {
    let text: String = nf_room::log_frequencies(20.0, 20_000.0, 200)
        .into_iter()
        .map(|hz| {
            let db = peak_db * (-(hz / 80.0).log2().powi(2) / 0.1).exp();
            format!("{hz:.4} {db:.4}\n")
        })
        .collect();
    let analysis = analyze_rew_text(&text, "file.txt".to_string()).expect("rew");
    let design = design_blocking_with(
        None,
        Some(analysis.magnitude.clone()),
        DesignOptions {
            target: TargetParams::default(),
            caps: Some(normal_caps()),
            correct_level: false,
            align_arrival: Some(false),
            room_target: (!finished).then(RoomTargetSpec::default),
            fit_magnitude: finished,
            channel_selection: Some("left".to_string()),
        },
    )
    .expect("design");
    let request = SaveRequest {
        analysis,
        design,
        allow_missing_ir: true,
        ..save_request("File", None)
    };
    let saved = save_room_profile_blocking(temp.path.clone(), store.clone(), request);
    saved.expect("save").profile
}

#[test]
fn a_finished_correction_is_never_redesigned_as_if_it_were_a_room() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let profile = saved_file(&temp, &store, -8.0, true);
    let result = apply_target_blocking(&temp.path, &store, &profile.id, RoomTargetSpec::default());
    let bands = |profile: &Profile| match &profile.correction {
        Correction::Room(room) => room.bands.clone(),
        _ => panic!("expected room correction"),
    };
    assert_eq!(
        bands(&store.get(&profile.id).expect("profile")),
        bands(&profile)
    );
    assert_eq!(result.expect_err("refused").code, "room.redesign.finished");
}

#[test]
fn another_target_stays_on_the_speaker_the_file_is_for() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let profile = saved_file(&temp, &store, 8.0, false);
    let flat = RoomTargetSpec {
        preset: RoomTargetPreset::StudioFlat,
        ..RoomTargetSpec::default()
    };
    let saved = apply_target_blocking(&temp.path, &store, &profile.id, flat).expect("apply");
    let Correction::Room(room) = &saved.correction else {
        panic!("expected room correction");
    };
    assert!(!room.bands.is_empty());
    for band in &room.bands {
        assert_eq!(band.channel, nf_eq::Channel::Left, "{band:?}");
    }
}
