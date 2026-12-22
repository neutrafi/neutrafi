use super::*;

fn error_pair(error: &RoomCommandError) -> (String, String) {
    let value = serde_json::to_value(error).expect("serialize");
    (
        value["code"].as_str().expect("code").to_string(),
        value["message"].as_str().expect("message").to_string(),
    )
}

fn rew_analysis() -> RoomAnalysis {
    let text = include_str!("../../../../../fixtures/room/rew/synthetic-response.txt");
    analyze_rew_text(text, "synthetic-response.txt".to_string()).expect("rew")
}

fn request(name: &str, analysis: RoomAnalysis, allow_missing_ir: bool) -> SaveRequest {
    let design = design_blocking_with(
        None,
        Some(analysis.magnitude.clone()),
        DesignOptions {
            target: TargetParams::default(),
            caps: Some(normal_caps()),
            correct_level: false,
            align_arrival: Some(false),
            room_target: None,
            fit_magnitude: false,
            channel_selection: None,
        },
    )
    .expect("design from magnitude");
    SaveRequest {
        name: name.to_string(),
        analysis,
        design,
        mic: None,
        captures: Vec::new(),
        profile_id: None,
        activate: false,
        allow_missing_ir,
        saved_targets: Vec::new(),
    }
}

#[test]
fn a_blank_profile_name_is_refused_before_anything_is_written() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let error = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        request("   ", simulated(), false),
    )
    .expect_err("blank name");
    assert_eq!(
        error_pair(&error),
        (
            "room.save.invalid".to_string(),
            "profile name must not be empty".to_string()
        )
    );
    assert!(!temp.path.join("room").exists());
    assert_eq!(store.active_id().expect("pointer"), None);
}

#[test]
fn a_magnitude_only_rew_import_cannot_be_saved_without_allowing_missing_ir() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let error = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        request("Magnitude only", rew_analysis(), false),
    )
    .expect_err("no impulse response");
    let (code, _) = error_pair(&error);
    assert_eq!(code, "room.save.no_ir");
    assert!(store.list().expect("list").profiles.is_empty());
}

#[test]
fn allowing_missing_ir_saves_a_profile_with_no_measurements() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let saved = save_room_profile_blocking(
        temp.path.clone(),
        store.clone(),
        request("Magnitude only", rew_analysis(), true),
    )
    .expect("saved without an impulse response");
    assert!(saved.room_profile.measurements.is_empty());
    assert!(saved.ir_paths.is_empty());
    assert!(!saved.activated);
    assert_eq!(
        saved.ir_path,
        format!("room/{}/ir/impulse.wav", saved.profile.id)
    );
    assert_eq!(store.get(&saved.profile.id).expect("stored"), saved.profile);
}
