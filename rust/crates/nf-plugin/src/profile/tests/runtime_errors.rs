//! Runtime refusals: what the status says and whether the last good profile
//! stays in use when a selection cannot be loaded.

use super::*;

#[test]
fn a_fixed_selection_without_an_id_or_a_store_is_an_error_and_publishes_nothing() {
    let temp = TempDir::new();

    let mut no_id = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: None,
    });
    assert!(no_id.refresh(48_000, "{}", Some(temp.path())).is_none());
    assert_eq!(no_id.status().state, ProfileRuntimeState::Error);

    let mut no_store = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    });
    assert!(no_store.refresh(48_000, "{}", None).is_none());
    assert_eq!(no_store.status().state, ProfileRuntimeState::NoProfile);
    assert_eq!(no_store.status().detail, NO_PROFILE_HINT);
}

#[test]
fn a_missing_active_pointer_is_no_profile_and_a_bad_one_is_an_error() {
    let temp = TempDir::new();
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
    assert_eq!(runtime.status().state, ProfileRuntimeState::NoProfile);

    fs::write(temp.path().join(ACTIVE_FILE), "not json").expect("corrupt pointer");
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
    assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
}

#[test]
fn an_unknown_profile_with_no_earlier_load_stays_flat_and_says_so() {
    let temp = TempDir::new();
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("not-in-store".to_string()),
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
    let status = runtime.status();
    assert_eq!(status.state, ProfileRuntimeState::Error);
    assert!(
        status.detail.ends_with("no previous profile, staying flat"),
        "{}",
        status.detail
    );
}

#[test]
fn a_failed_switch_keeps_the_last_good_profile_in_the_status() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("good-room", "Good room"));
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("good-room".to_string()),
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_some());
    assert_eq!(runtime.status().state, ProfileRuntimeState::Loaded);

    runtime.set_selection(ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("missing-room".to_string()),
    });
    assert!(runtime.refresh(48_000, "{}", Some(temp.path())).is_none());
    let status = runtime.status();
    assert_eq!(status.state, ProfileRuntimeState::Error);
    assert!(
        status
            .detail
            .ends_with("keeping the last good profile \"Good room\""),
        "{}",
        status.detail
    );
}

#[test]
fn a_failed_switch_from_a_stored_correction_does_not_name_an_earlier_profile() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("good-room", "Good room"));
    let fixed = |id: &str| ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some(id.to_string()),
    };
    let stored = crate::correction::default_correction_json();
    let mut runtime = ProfileRuntime::new(fixed("good-room"));
    assert!(runtime
        .refresh(48_000, &stored, Some(temp.path()))
        .is_some());
    runtime.set_selection(ProfileSelection::default());
    assert!(runtime.refresh(48_000, &stored, None).is_some());

    runtime.set_selection(fixed("missing-room"));
    assert!(runtime
        .refresh(48_000, &stored, Some(temp.path()))
        .is_none());
    let status = runtime.status();
    assert_eq!(status.profile_name, None);
    assert!(
        status.detail.ends_with("keeping the stored correction"),
        "{}",
        status.detail
    );
}
