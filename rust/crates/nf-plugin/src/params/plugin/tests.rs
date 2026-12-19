//! Persisted settings on `PluginParams`: appearance clamping, the loaded
//! correction's file name and document, and profile-selection validation.

use super::*;
use crate::profile::{ProfileLoadError, ProfileMode};
use crate::theme::ThemeMode;

#[test]
fn appearance_is_clamped_when_stored() {
    let cases = [
        (250.0, 100.0),
        (-4.0, 0.0),
        (f32::NAN, 0.0),
        (f32::INFINITY, 0.0),
        (42.5, 42.5),
    ];
    for (contrast, expected) in cases {
        let params = PluginParams::default();
        params.set_appearance(AppearanceSettings {
            contrast,
            theme: ThemeMode::Light,
            ..AppearanceSettings::default()
        });
        let stored = params.appearance();
        assert_eq!(stored.contrast, expected, "contrast {contrast}");
        assert_eq!(stored.theme, ThemeMode::Light);
    }
}

#[test]
fn loaded_correction_stores_its_document_and_file_name_and_resets_the_selection() {
    let params = PluginParams::default();
    assert_eq!(params.correction_file_name(), None);

    params
        .set_profile_selection(&ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        })
        .expect("valid selection");
    params.set_loaded_correction("{\"bands\":[]}", "room.json");

    assert_eq!(params.correction_file_name().as_deref(), Some("room.json"));
    assert_eq!(params.correction_json_string(), "{\"bands\":[]}");
    assert_eq!(params.profile_selection(), ProfileSelection::default());
}

#[test]
fn a_loaded_correction_without_a_name_reports_no_file_name() {
    let params = PluginParams::default();
    params.set_loaded_correction("{}", "");
    assert_eq!(params.correction_file_name(), None);
    assert_eq!(params.correction_json_string(), "{}");
}

#[test]
fn rejected_profile_selections_leave_the_stored_selection_unchanged() {
    let cases = [
        ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: None,
        },
        ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some(String::new()),
        },
        ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("../escape".to_string()),
        },
    ];
    for selection in cases {
        let params = PluginParams::default();
        let before = params.profile_selection();
        let error = params
            .set_profile_selection(&selection)
            .expect_err("invalid selection");
        assert!(
            matches!(
                error,
                ProfileLoadError::MissingProfileId | ProfileLoadError::InvalidProfileId(_)
            ),
            "{selection:?}: {error:?}"
        );
        assert_eq!(params.profile_selection(), before, "{selection:?}");
    }
}

#[test]
fn follow_desktop_drops_a_stale_profile_id_when_stored() {
    let params = PluginParams::default();
    params
        .set_profile_selection(&ProfileSelection {
            mode: ProfileMode::FollowActiveDesktop,
            profile_id: Some("studio-room".to_string()),
        })
        .expect("valid selection");
    let stored = params.profile_selection();
    assert_eq!(stored.mode, ProfileMode::FollowActiveDesktop);
    assert_eq!(stored.profile_id, None);
}
