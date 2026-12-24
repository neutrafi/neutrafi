//! The Target set in the desktop app, which it shares through `active.json`.

use super::*;
use nf_target::TargetParams;

fn app_target() -> TargetRef {
    TargetRef::with_params(
        TargetPreset::Preference,
        TargetParams {
            bass_db: 7.5,
            tilt_db_at_20k: -4.0,
            treble_db: 1.5,
        },
    )
}

/// The target that plays in `mode` after the app wrote `pointer`. The
/// profile itself stores Gentle tilt.
fn played(mode: ProfileMode, target: TargetMode, pointer: &serde_json::Value) -> TargetRef {
    let temp = TempDir::new();
    let mut selected = profile("headphones", "Headphones");
    selected.eq.target = TargetRef::from_preset(TargetPreset::GentleTilt);
    write_profile(temp.path(), &selected);
    fs::write(temp.path().join(ACTIVE_FILE), pointer.to_string()).expect("write active");
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        profile_id: (mode == ProfileMode::Fixed).then(|| "headphones".to_string()),
        mode,
    });
    let target = TargetSettings {
        mode: target,
        ..TargetSettings::default()
    };
    runtime
        .refresh_with_target(48_000, "{}", Some(temp.path()), target)
        .expect("the profile loads");
    let loaded = runtime.last_good.expect("a profile plays");
    loaded.target.expect("a target plays")
}

#[test]
fn the_target_set_in_the_app_plays_while_the_plugin_follows_it() {
    let pointer = json!({ "id": "headphones", "target": app_target() });
    let follow = ProfileMode::FollowActiveDesktop;
    assert_eq!(played(follow, TargetMode::Profile, &pointer), app_target());
    // A target chosen in the plug-in wins, and a profile chosen by name plays
    // its own.
    let flat = TargetRef::from_preset(TargetPreset::Flat);
    assert_eq!(played(follow, TargetMode::Flat, &pointer), flat);
    let own = TargetRef::from_preset(TargetPreset::GentleTilt);
    let fixed = ProfileMode::Fixed;
    assert_eq!(played(fixed, TargetMode::Profile, &pointer), own);
}

#[test]
fn an_older_or_damaged_pointer_gives_the_profile_alone() {
    let own = TargetRef::from_preset(TargetPreset::GentleTilt);
    let too_loud = json!({
        "preset": "preference",
        "params": { "bassDb": 90.0, "tiltDbAt20k": 0.0, "trebleDb": 0.0 },
    });
    for pointer in [
        json!({ "id": "headphones" }),
        json!({ "id": "headphones", "target": null }),
        json!({ "id": "headphones", "target": "flat" }),
        json!({ "id": "headphones", "target": { "preset": "from a newer app" } }),
        json!({ "id": "headphones", "target": { "preset": "flat", "params": "loud" } }),
        json!({ "id": "headphones", "target": too_loud }),
    ] {
        let target = played(
            ProfileMode::FollowActiveDesktop,
            TargetMode::Profile,
            &pointer,
        );
        assert_eq!(target, own, "{pointer}");
    }
}

#[test]
fn a_new_target_in_the_app_is_published_and_the_same_one_is_not() {
    let temp = TempDir::new();
    write_profile(temp.path(), &profile("headphones", "Headphones"));
    let tell = |target: TargetRef| {
        let pointer = json!({ "id": "headphones", "target": target });
        fs::write(temp.path().join(ACTIVE_FILE), pointer.to_string()).expect("write active");
    };
    let mut runtime = ProfileRuntime::new(ProfileSelection {
        mode: ProfileMode::FollowActiveDesktop,
        profile_id: None,
    });
    let mut poll = || runtime.refresh(48_000, "{}", Some(temp.path())).is_some();
    tell(TargetRef::from_preset(TargetPreset::Flat));
    assert!(poll());
    assert!(!poll());
    tell(app_target());
    assert!(poll());
    assert!(!poll());
}
