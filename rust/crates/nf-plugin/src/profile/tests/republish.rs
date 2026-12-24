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

#[test]
fn a_kept_correction_is_rebuilt_for_a_new_host_rate() {
    let stored = crate::correction::default_correction_json();
    let temp = TempDir::new();
    let mut runtime = following("steady", temp.path());
    runtime
        .refresh(48_000, &stored, Some(temp.path()))
        .expect("first load");

    // The desktop app has no active profile any more: the last one stays on.
    std::fs::remove_file(temp.path().join("active.json")).expect("remove the pointer");
    assert!(runtime
        .refresh(48_000, &stored, Some(temp.path()))
        .is_none());
    let rebuilt = runtime
        .refresh(96_000, &stored, Some(temp.path()))
        .expect("the filters of the kept profile sit an octave too high");
    assert_eq!(rebuilt.sample_rate(), 96_000);
    assert_eq!(runtime.status().state, ProfileRuntimeState::NoProfile);
    assert_eq!(runtime.status().profile_id.as_deref(), Some("steady"));

    // The same for a stored correction that a profile could not replace.
    let follow = runtime.selection.clone();
    runtime.set_selection(ProfileSelection::default());
    runtime.refresh(96_000, &stored, None).expect("stored");
    runtime.set_selection(follow.clone());
    let rebuilt = runtime
        .refresh(44_100, &stored, None)
        .expect("the stored correction still plays");
    assert_eq!(rebuilt.sample_rate(), 44_100);
    assert_eq!(runtime.selection, follow);
}

#[test]
fn a_damaged_stored_correction_keeps_the_last_good_one_at_a_new_host_rate() {
    let good = GlobalEq {
        preamp_db: -6.0,
        ..GlobalEq::default()
    };
    let good = serde_json::to_string(&good).expect("stored correction");
    let mut runtime = ProfileRuntime::new(ProfileSelection::default());
    runtime.refresh(48_000, &good, None).expect("stored");

    assert!(runtime.refresh(48_000, "damaged", None).is_none());
    let rebuilt = runtime
        .refresh(96_000, "damaged", None)
        .expect("the filters of the kept correction sit an octave too high");
    assert_eq!(rebuilt.sample_rate(), 96_000);
    assert!((rebuilt.eq.preamp_linear() - 0.501).abs() < 1e-3);
    assert_eq!(runtime.status().state, ProfileRuntimeState::Error);
}
