//! Profile discovery: id validation, the `active.json` pointer, and the
//! profile list a missing or partly bad store produces.

use super::*;

#[test]
fn profile_ids_must_be_short_and_plain() {
    let long = "a".repeat(MAX_PROFILE_ID_LEN);
    let too_long = "a".repeat(MAX_PROFILE_ID_LEN + 1);
    let valid = ["studio-room", "headphones_2", "A", long.as_str()];
    for id in valid {
        assert!(validate_profile_id(id).is_ok(), "{id:?} should be valid");
    }
    let invalid = [
        "",
        "../escape",
        "a/b",
        "with space",
        "dot.json",
        "caf\u{00E9}",
        too_long.as_str(),
    ];
    for id in invalid {
        assert!(
            validate_profile_id(id).is_err(),
            "{id:?} should be rejected"
        );
    }
}

#[test]
fn active_pointer_reads_a_valid_id_and_rejects_the_rest() {
    let temp = TempDir::new();
    write_active(temp.path(), "studio-room");
    let pointer = read_active_pointer(temp.path()).expect("valid pointer");
    assert_eq!(pointer.id, "studio-room");

    write_active(temp.path(), "../escape");
    assert!(matches!(
        read_active_pointer(temp.path()),
        Err(ProfileLoadError::InvalidProfileId(_))
    ));

    fs::write(temp.path().join(ACTIVE_FILE), "not json").expect("write pointer");
    assert!(read_active_pointer(temp.path()).is_err());

    let empty = TempDir::new();
    assert!(
        read_active_pointer(empty.path()).is_err(),
        "no pointer file"
    );
}

#[test]
fn a_missing_store_lists_no_profiles() {
    let temp = TempDir::new();
    let missing = temp.path().join("never-created");
    assert!(list_profiles(&missing).is_empty());
}

#[test]
fn profiles_with_unsafe_file_names_are_left_out_of_the_list() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("good-one", "Good"));
    // A valid document under a name that is not a safe id must not be listed.
    let renamed = profile("spaced-out", "Spaced");
    renamed
        .save(temp.path().join("not a safe id.json"))
        .expect("save renamed profile");

    let profiles = list_profiles(temp.path());
    let ids: Vec<&str> = profiles.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(ids, vec!["good-one"]);
}
