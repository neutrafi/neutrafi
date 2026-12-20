//! Host parameters for Neutrafi Monitor Correction.
//!
//! Parameter IDs are stable and must not change: hosts store automation by
//! ID. The parameter names contain no "VST" trademark, and the product name is
//! "Neutrafi Monitor Correction".
#![allow(clippy::wildcard_imports)]

use std::sync::Mutex;

use nice_plug::params::persist::PersistentField;
use nice_plug::prelude::*;
use serde::{Deserialize, Serialize};

use crate::correction::default_correction_json;
use crate::processor::SoloMode;
use crate::profile::ProfileSelection;
use crate::target::{TargetMode, TargetSettings};
use crate::theme::AppearanceSettings;
mod modes;
mod persisted;
mod plugin;

pub(crate) use modes::*;
pub(crate) use persisted::*;
pub(crate) use plugin::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::correction::parse_correction_json;
    use crate::processor::MonitorSettings;

    #[test]
    fn defaults_are_a_flat_unity_monitor_path() {
        let params = PluginParams::default();
        assert!(params.correction_enabled.value());
        assert!(!params.bypass.value());
        // Hosts drive this switch from their own bypass button.
        assert!(params.bypass.flags().contains(ParamFlags::BYPASS));
        assert_eq!(params.output_trim_db.value(), 0.0);
        assert_eq!(params.preamp_db.value(), 0.0);
        assert_eq!(params.dry_wet.value(), 100.0);
        assert!(!params.mono.value());
        assert_eq!(params.solo.value(), SoloModeParam::Off);
        assert_eq!(params.latency_mode.value(), LatencyMode::ZeroLatency);
        assert_eq!(
            params.target_settings(),
            crate::target::TargetSettings::default()
        );

        let settings = params.monitor_settings();
        assert_eq!(
            settings,
            MonitorSettings {
                correction_enabled: true,
                bypass: false,
                output_trim_db: 0.0,
                preamp_db: 0.0,
                dry_wet: 1.0,
                mono: false,
                solo: SoloMode::Off,
            }
        );
    }

    #[test]
    fn default_state_is_a_flat_valid_correction() {
        let params = PluginParams::default();
        let json = params.correction_json.lock().expect("state lock").clone();
        let eq = parse_correction_json(&json).expect("default state parses");
        assert!(eq.is_flat());
    }

    #[test]
    fn solo_parameter_maps_to_the_core_enum() {
        assert_eq!(SoloMode::from(SoloModeParam::Off), SoloMode::Off);
        assert_eq!(SoloMode::from(SoloModeParam::Left), SoloMode::Left);
        assert_eq!(SoloMode::from(SoloModeParam::Right), SoloMode::Right);
    }

    #[test]
    fn only_zero_latency_is_implemented_and_all_report_the_active_bank() {
        let flat = nf_correction::CorrectionBank::flat(48_000);
        let delayed = flat.with_channel_delay_ms([1.0, 0.0]).expect("valid delay");
        for mode in [
            LatencyMode::ZeroLatency,
            LatencyMode::Balanced,
            LatencyMode::LinearPhase,
        ] {
            assert_eq!(mode.latency_samples(flat.latency_samples() as u32), 0);
            assert_eq!(
                mode.latency_samples(delayed.latency_samples() as u32),
                nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as u32
            );
        }
        assert!(LatencyMode::ZeroLatency.is_implemented());
        assert!(!LatencyMode::Balanced.is_implemented());
        assert!(!LatencyMode::LinearPhase.is_implemented());
    }
}

#[cfg(test)]
#[path = "params/tests/persisted.rs"]
mod tests_persisted;

#[cfg(test)]
mod profile_state_tests {
    use super::*;
    use crate::profile::{ProfileMode, MAX_PROFILE_SETTINGS_BYTES};

    #[test]
    fn profile_settings_default_to_the_stored_correction() {
        let params = PluginParams::default();
        assert_eq!(params.profile_selection(), ProfileSelection::default());
        assert_eq!(
            params.profile_selection().mode,
            ProfileMode::StoredCorrection
        );
    }

    #[test]
    fn profile_selection_round_trips_through_the_persisted_field() {
        let params = PluginParams::default();
        let selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        };
        params
            .set_profile_selection(&selection)
            .expect("valid selection");
        assert_eq!(params.profile_selection(), selection);
    }

    #[test]
    fn oversized_or_invalid_profile_settings_fall_back_instead_of_panicking() {
        let params = PluginParams::default();
        *params.profile_settings.lock().expect("lock") = "x".repeat(MAX_PROFILE_SETTINGS_BYTES + 1);
        assert_eq!(params.profile_selection(), ProfileSelection::default());

        *params.profile_settings.lock().expect("lock") =
            r#"{"mode":"fixed","profileId":"../escape"}"#.to_string();
        assert_eq!(params.profile_selection(), ProfileSelection::default());
    }

    #[test]
    fn invalid_selection_is_rejected_by_the_setter() {
        let params = PluginParams::default();
        let selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("../escape".to_string()),
        };
        assert!(params.set_profile_selection(&selection).is_err());
        assert_eq!(params.profile_selection(), ProfileSelection::default());
    }

    #[test]
    fn stored_correction_and_file_name_round_trip_through_plugin_state() {
        let params = PluginParams::default();
        params.set_loaded_correction(r#"{"enabled":true,"preampDb":-3.0}"#, "room-fix.json");

        let fields = params.serialize_fields();
        assert!(fields.contains_key("correction-file"));
        assert!(fields.contains_key("profile-settings"));

        let restored = PluginParams::default();
        restored.deserialize_fields(&fields);
        assert_eq!(
            restored.correction_file_name().as_deref(),
            Some("room-fix.json")
        );
        assert_eq!(
            restored.correction_json_string(),
            r#"{"enabled":true,"preampDb":-3.0}"#
        );
        assert_eq!(
            restored.profile_selection().mode,
            ProfileMode::StoredCorrection
        );
    }

    #[test]
    fn appearance_and_profile_settings_round_trip_through_plugin_state() {
        let params = PluginParams::default();
        let appearance = crate::theme::AppearanceSettings {
            accent: crate::theme::AccentPreset::Teal,
            contrast: 72.0,
            theme: crate::theme::ThemeMode::Dark,
        };
        params.set_appearance(appearance);
        let selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        };
        params
            .set_profile_selection(&selection)
            .expect("valid selection");

        let fields = params.serialize_fields();
        assert!(fields.contains_key("editor-appearance"));
        assert!(fields.contains_key("profile-settings"));

        let restored = PluginParams::default();
        restored.deserialize_fields(&fields);
        assert_eq!(restored.appearance(), appearance);
        assert_eq!(restored.profile_selection(), selection);
    }

    /// Sessions saved with a Daylight Studio accent that Liquid Glass dropped
    /// must load: the accent maps to the nearest preset and every other
    /// persisted field (and the rest of the appearance) is kept.
    #[test]
    fn sessions_with_removed_accents_load_without_resetting_other_state() {
        use crate::theme::{AccentPreset, ThemeMode};
        let selection = ProfileSelection {
            mode: ProfileMode::Fixed,
            profile_id: Some("studio-room".to_string()),
        };
        for (old_id, expected) in [
            ("coral", AccentPreset::Pink),
            ("rust", AccentPreset::Amber),
            ("cyan", AccentPreset::Teal),
            ("green", AccentPreset::Teal),
            ("blue", AccentPreset::Blue),
            ("amber", AccentPreset::Amber),
            ("teal", AccentPreset::Teal),
            ("violet", AccentPreset::Violet),
        ] {
            let mut fields = std::collections::BTreeMap::new();
            fields.insert(
                "editor-appearance".to_string(),
                format!(r#"{{"accent":"{old_id}","contrast":40.0,"theme":"light"}}"#),
            );
            fields.insert(
                "profile-settings".to_string(),
                serde_json::to_string(&selection.to_json()).expect("serialises"),
            );
            fields.insert("processing-topology".to_string(), "2".to_string());

            let params = PluginParams::default();
            params.deserialize_fields(&fields);
            let appearance = params.appearance();
            assert_eq!(appearance.accent, expected, "{old_id}");
            assert_eq!(appearance.contrast, 40.0, "{old_id}");
            assert_eq!(appearance.theme, ThemeMode::Light, "{old_id}");
            assert_eq!(params.profile_selection(), selection, "{old_id}");
        }
    }

    #[test]
    fn new_instances_default_to_the_graphite_dark_appearance() {
        let params = PluginParams::default();
        let appearance = params.appearance();
        assert_eq!(appearance.accent, crate::theme::AccentPreset::Graphite);
        assert_eq!(appearance.theme, crate::theme::ThemeMode::Dark);
    }

    #[test]
    fn target_defaults_are_the_preference_preset_and_profile_mode() {
        let params = PluginParams::default();
        let settings = params.target_settings();
        assert_eq!(settings.mode, crate::target::TargetMode::Profile);
        assert_eq!(settings.bass_db, 6.0);
        assert_eq!(settings.tilt_db_at_20k, -6.0);
        assert_eq!(settings.treble_db, 0.0);
    }

    #[test]
    fn target_mode_is_a_host_parameter_with_stable_ids() {
        let params = PluginParams::default();
        assert_eq!(
            params.target_mode.value(),
            crate::target::TargetMode::Profile
        );
        assert_eq!(
            params.target_mode.preview_plain(0.0),
            crate::target::TargetMode::Profile
        );
        assert_eq!(
            params.target_mode.preview_plain(1.0),
            crate::target::TargetMode::Custom
        );
        assert!(params.param_map().iter().any(|(id, _, _)| id == "target"));
    }

    #[test]
    fn appearance_contrast_is_clamped_to_the_token_range() {
        let params = PluginParams::default();
        let out_of_range = crate::theme::AppearanceSettings {
            contrast: 500.0,
            ..crate::theme::AppearanceSettings::default()
        };
        params.set_appearance(out_of_range);
        assert_eq!(params.appearance().contrast, 100.0);
    }

    #[test]
    fn editor_state_defaults_to_the_designed_panel_size() {
        let params = PluginParams::default();
        assert_eq!(params.editor_state.size(), (760, 480));
        assert_eq!(
            params
                .serialize_fields()
                .get("editor-state")
                .map(String::as_str),
            Some(r#"{"size":[760,480]}"#),
            "the persisted editor-state JSON keeps its existing shape"
        );

        params.editor_state.set_size((900, 600));
        let fields = params.serialize_fields();
        let restored = PluginParams::default();
        restored.deserialize_fields(&fields);
        assert_eq!(restored.editor_state.size(), (900, 600));
    }

    #[test]
    fn saved_state_records_the_processing_topology_version() {
        let params = PluginParams::default();
        let fields = params.serialize_fields();
        assert_eq!(
            fields.get("processing-topology").map(String::as_str),
            Some("2"),
            "every save must carry the topology version"
        );
    }

    /// A session saved before the topology field existed has no
    /// `processing-topology` key. Restoring it must succeed, leave the field at
    /// the current version, and keep every other persisted field intact.
    #[test]
    fn pre_version_session_state_restores_with_the_current_topology() {
        // Fixture: the persisted fields of a session saved before the field existed.
        let mut old_fields = std::collections::BTreeMap::new();
        // Persisted `Mutex<String>` fields are stored as JSON strings.
        old_fields.insert(
            "profile-settings".to_string(),
            serde_json::to_string(&ProfileSelection::default().to_json()).expect("serialises"),
        );
        old_fields.insert(
            "correction-json".to_string(),
            serde_json::to_string(&default_correction_json()).expect("serialises"),
        );

        let params = PluginParams::default();
        params.deserialize_fields(&old_fields);

        assert_eq!(
            *params.processing_topology.lock().expect("lock"),
            PROCESSING_TOPOLOGY_VERSION
        );
        assert_eq!(params.profile_selection(), ProfileSelection::default());
        assert_eq!(params.correction_json_string(), default_correction_json());
    }

    #[test]
    fn processing_topology_round_trips_through_the_persisted_field() {
        let params = PluginParams::default();
        let fields = params.serialize_fields();
        let restored = PluginParams::default();
        *restored.processing_topology.lock().expect("lock") = 7;
        restored.deserialize_fields(&fields);
        assert_eq!(
            *restored.processing_topology.lock().expect("lock"),
            PROCESSING_TOPOLOGY_VERSION
        );
    }
}
