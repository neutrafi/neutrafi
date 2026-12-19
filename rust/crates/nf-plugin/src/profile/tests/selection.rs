//! Profile selection wire format: the mode names, the JSON round trip, and the
//! checks that reject a selection before it can name a bad profile.

use super::*;

#[test]
fn profile_mode_names_match_the_persisted_identifiers() {
    let cases = [
        (ProfileMode::StoredCorrection, "storedCorrection"),
        (ProfileMode::FollowActiveDesktop, "followActiveDesktop"),
        (ProfileMode::Fixed, "fixed"),
    ];
    for (mode, name) in cases {
        assert_eq!(mode.as_str(), name);
    }
}

#[test]
fn selection_round_trips_through_json_in_each_mode() {
    let cases = [
        ProfileSelection::default(),
        ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: None,
        },
        ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        },
    ];
    for selection in cases {
        let text = selection.to_json();
        assert_eq!(
            ProfileSelection::from_json(&text).expect("valid"),
            selection,
            "{text}"
        );
    }
}

#[test]
fn selection_rejects_a_fixed_profile_with_a_missing_or_unsafe_id() {
    let cases = [
        (r#"{"mode":"fixed"}"#, "missing"),
        (r#"{"mode":"fixed","profileId":""}"#, "empty"),
        (r#"{"mode":"fixed","profileId":"../escape"}"#, "path"),
        (r#"{"mode":"fixed","profileId":"has space"}"#, "space"),
    ];
    for (text, why) in cases {
        assert!(ProfileSelection::from_json(text).is_err(), "{why}: {text}");
    }
}

#[test]
fn selection_drops_an_id_that_only_means_something_in_fixed_mode() {
    let text = r#"{"mode":"storedCorrection","profileId":"studio-room"}"#;
    let selection = ProfileSelection::from_json(text).expect("valid");
    assert_eq!(selection.mode, ProfileMode::StoredCorrection);
    assert_eq!(selection.profile_id, None);
}
