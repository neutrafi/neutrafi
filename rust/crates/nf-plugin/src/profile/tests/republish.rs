//! When a bank must be published again.

use super::*;

fn following(id: &str, dir: &Path) -> ProfileRuntime {
    write_profile(dir, &profile(id, "Studio"));
    write_active(dir, id);
    ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    })
}

#[test]
fn a_new_host_rate_rebuilds_an_unchanged_profile() {
    let temp = TempDir::new();
    let mut runtime = following("steady", temp.path());
    runtime
        .refresh(48_000, "{}", Some(temp.path()))
        .expect("first load");

    let rebuilt = runtime
        .refresh(96_000, "{}", Some(temp.path()))
        .expect("a new host rate needs new filters");
    assert_eq!(rebuilt.sample_rate(), 96_000);
}

#[test]
fn going_back_to_a_profile_after_a_stored_correction_plays_it_again() {
    let temp = TempDir::new();
    let mut runtime = following("steady", temp.path());
    let follow = runtime.selection.clone();
    let stored = crate::correction::default_correction_json();
    runtime
        .refresh(48_000, &stored, Some(temp.path()))
        .expect("first load");

    runtime.set_selection(ProfileSelection::default());
    runtime
        .refresh(48_000, &stored, None)
        .expect("stored correction");

    runtime.set_selection(follow);
    assert!(
        runtime
            .refresh(48_000, &stored, Some(temp.path()))
            .is_some(),
        "the stored correction still plays although the profile is selected"
    );
}
