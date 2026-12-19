use super::*;
use crate::room_commands::redesign::StoredDesignInput;

fn error_pair(error: &RoomCommandError) -> (String, String) {
    let value = serde_json::to_value(error).expect("serialize");
    (
        value["code"].as_str().expect("code").to_string(),
        value["message"].as_str().expect("message").to_string(),
    )
}

#[test]
fn design_input_round_trips_and_records_whether_arrival_was_aligned() {
    let temp = TempDir::new();
    let analysis = simulated();
    let mut design = design_for(&analysis);
    let cases = [(0.0, 0.0, false), (0.4, 0.0, true), (0.0, 0.25, true)];
    for (left, right, aligned) in cases {
        design.channel_delay_ms = nf_profile::ChannelDelayMs { left, right };
        write_design_input(&temp.path, &analysis, &design).expect("write");
        let stored = load_design_input_file(&temp.path);
        assert_eq!(stored.align_arrival, aligned, "delays {left} {right}");
        assert_eq!(stored.caps, design.caps);
        assert_eq!(stored.correct_level, design.correct_level);
        assert_eq!(stored.analysis.analysis_id, analysis.analysis_id);
        assert_eq!(stored.analysis.magnitude.len(), analysis.magnitude.len());
    }
}

/// Read back the file `write_design_input` wrote into `dir`.
fn load_design_input_file(dir: &Path) -> StoredDesignInput {
    let text = fs::read_to_string(dir.join(DESIGN_INPUT_FILE)).expect("design input file");
    serde_json::from_str(&text).expect("design input json")
}

#[test]
fn design_input_cannot_be_written_into_a_missing_folder() {
    let temp = TempDir::new();
    let missing = temp.path.join("no-such-room");
    let error =
        write_design_input(&missing, &simulated(), &design_for(&simulated())).expect_err("refused");
    let (code, message) = error_pair(&error);
    assert_eq!(code, "io");
    assert!(message.starts_with("write design input: "), "{message}");
}

#[test]
fn design_input_that_is_not_json_is_refused_with_its_code() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let folder = Path::new(&result.room_profile_path)
        .parent()
        .expect("folder");
    fs::write(
        temp.path.join(folder).join(DESIGN_INPUT_FILE),
        "{ \"analysis\": ",
    )
    .expect("corrupt");
    let error = load_design_input(&temp.path, room_ref_of(&result.profile).expect("room"))
        .expect_err("corrupt input");
    let (code, _) = error_pair(&error);
    assert_eq!(code, "room.redesign.input");
}

#[test]
fn design_input_path_that_is_a_folder_is_an_io_error_not_no_input() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let folder = Path::new(&result.room_profile_path)
        .parent()
        .expect("folder");
    let input = temp.path.join(folder).join(DESIGN_INPUT_FILE);
    fs::remove_file(&input).expect("remove file");
    fs::create_dir(&input).expect("folder in its place");
    let error = load_design_input(&temp.path, room_ref_of(&result.profile).expect("room"))
        .expect_err("unreadable");
    let (code, message) = error_pair(&error);
    assert_eq!(code, "io");
    assert!(message.starts_with("read design input: "), "{message}");
}

#[test]
fn applying_a_target_to_an_unknown_profile_names_the_profile_step() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let error = apply_target_blocking(
        &temp.path,
        &store,
        "no-such-profile",
        RoomTargetSpec::default(),
    )
    .expect_err("unknown");
    let (code, _) = error_pair(&error);
    assert_eq!(code, "room.redesign.profile");
}

#[test]
fn applying_a_target_needs_the_room_profile_file_on_disk() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    fs::remove_file(temp.path.join(&result.room_profile_path)).expect("remove room json");
    let error = apply_target_blocking(
        &temp.path,
        &store,
        &result.profile.id,
        RoomTargetSpec::default(),
    )
    .expect_err("missing room json");
    let (code, _) = error_pair(&error);
    assert_eq!(code, "room.redesign.room_profile");
    let after = store.get(&result.profile.id).expect("profile kept");
    assert_eq!(
        after, result.profile,
        "a failed apply must not save the profile"
    );
}

#[test]
fn applying_a_target_to_a_profile_without_room_correction_is_refused() {
    let temp = TempDir::new();
    let store = ProfileStore::new(temp.path.join("profiles"));
    let result = saved_simulated_room(&temp, &store);
    let mut profile = result.profile.clone();
    profile.correction = Correction::None;
    store.save(&profile).expect("save without room");
    let error = apply_target_blocking(&temp.path, &store, &profile.id, RoomTargetSpec::default())
        .expect_err("not a room");
    let (code, _) = error_pair(&error);
    assert_eq!(code, "room.redesign.not_room");
}
