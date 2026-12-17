//! Host parameters for Neutrafi Monitor Correction.
//!
//! Parameter IDs are stable and must not change: hosts store automation by
//! ID. The parameter names contain no "VST" trademark, and the product name is
//! "Neutrafi Monitor Correction".

use std::sync::Mutex;

use nice_plug::params::persist::PersistentField;
use nice_plug::prelude::*;
use serde::{Deserialize, Serialize};

use crate::correction::default_correction_json;
use crate::processor::SoloMode;
use crate::profile::ProfileSelection;
use crate::target::{TargetMode, TargetSettings};
use crate::theme::AppearanceSettings;

/// Persisted editor window size, stored as `{"size":[width,height]}` in the
/// `editor-state` plugin-state field. The JSON shape matches the old
/// old `EguiState` serialization so existing DAW projects load and
/// save the same state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditorStateSize {
    size: (u32, u32),
}

impl Default for EditorStateSize {
    fn default() -> Self {
        Self { size: (760, 480) }
    }
}

/// Thread-safe persisted editor size with the old `EguiState` JSON shape.
#[derive(Debug)]
pub struct PersistedEditorState {
    size: Mutex<(u32, u32)>,
}

impl Default for PersistedEditorState {
    fn default() -> Self {
        Self {
            size: Mutex::new(EditorStateSize::default().size),
        }
    }
}

impl PersistedEditorState {
    pub fn size(&self) -> (u32, u32) {
        match self.size.lock() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    pub fn set_size(&self, size: (u32, u32)) {
        match self.size.lock() {
            Ok(mut guard) => *guard = size,
            Err(poisoned) => *poisoned.into_inner() = size,
        }
    }
}

impl<'a> PersistentField<'a, EditorStateSize> for PersistedEditorState {
    fn set(&self, new_value: EditorStateSize) {
        self.set_size(new_value.size);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&EditorStateSize) -> R,
    {
        f(&EditorStateSize { size: self.size() })
    }
}

/// Latency modes exposed to the host.
///
/// Only [`LatencyMode::ZeroLatency`] changes processing today. The other two
/// modes are reserved so hosts and sessions can store the user's choice before
/// the corresponding engines land; they currently use the same path. Every
/// mode reports the active correction bank's latency: zero without speaker
/// delay, the fixed windowed-sinc bulk latency with it.
#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum LatencyMode {
    #[id = "zero"]
    ZeroLatency,
    #[id = "balanced"]
    Balanced,
    #[id = "linear"]
    LinearPhase,
}

impl LatencyMode {
    /// Latency reported to the host for every mode: the active correction
    /// bank's latency in samples (0 without speaker delay, 24 with it).
    pub const fn latency_samples(self, correction_latency_samples: u32) -> u32 {
        let _ = self;
        correction_latency_samples
    }

    pub const fn is_implemented(self) -> bool {
        matches!(self, Self::ZeroLatency)
    }
}

/// L/R solo, as a host enum parameter.
#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum SoloModeParam {
    #[id = "off"]
    Off,
    #[id = "left"]
    #[name = "Solo left"]
    Left,
    #[id = "right"]
    #[name = "Solo right"]
    Right,
}

impl From<SoloModeParam> for SoloMode {
    fn from(value: SoloModeParam) -> Self {
        match value {
            SoloModeParam::Off => Self::Off,
            SoloModeParam::Left => Self::Left,
            SoloModeParam::Right => Self::Right,
        }
    }
}

#[derive(Params)]
pub struct PluginParams {
    /// The correction stage switch. For legacy stored-correction documents,
    /// turning this off is a bit-exact pass-through, independent of `bypass`.
    /// For desktop profiles it selects the same level-matched preamp-only path
    /// as `bypass`; the tone stage keeps running.
    #[id = "corr"]
    pub correction_enabled: BoolParam,

    /// A/B bypass. This never changes `correction_enabled`, and it is a
    /// bit-exact pass-through.
    #[id = "bypass"]
    pub bypass: BoolParam,

    /// Output trim after correction/monitoring.
    #[id = "trim"]
    pub output_trim_db: FloatParam,

    /// Preamp / auto-headroom applied to the correction path.
    #[id = "preamp"]
    pub preamp_db: FloatParam,

    /// Reserved latency mode. Only zero-latency is implemented.
    #[id = "latmod"]
    pub latency_mode: EnumParam<LatencyMode>,

    /// Correction dry/wet, 0–100 %.
    #[id = "drywet"]
    pub dry_wet: FloatParam,

    /// Fold both channels to mono before the output trim.
    #[id = "mono"]
    pub mono: BoolParam,

    /// Solo the left or right channel.
    #[id = "solo"]
    pub solo: EnumParam<SoloModeParam>,

    /// The complete `nf-eq` correction document. Stored with the plugin state
    /// so a session reopens without sidecar files; it is not a path parameter.
    #[persist = "correction-json"]
    pub correction_json: Mutex<String>,

    /// Which correction source to apply, plus the fixed profile id. Stored as
    /// a small validated JSON document (see `profile::ProfileSelection`).
    #[persist = "profile-settings"]
    pub profile_settings: Mutex<String>,

    /// File name of the correction loaded with Load file… in the editor.
    /// Empty when no file was loaded; saved so the header shows it again after
    /// the project reopens.
    #[persist = "correction-file"]
    pub correction_file: Mutex<String>,

    /// Which target curve to apply and the Preference bass/tilt amounts.
    #[id = "target"]
    pub target_mode: EnumParam<TargetMode>,

    /// Preference low-shelf gain at 105 Hz.
    #[id = "tbass"]
    pub target_bass_db: FloatParam,

    /// Preference tilt at 20 kHz, anchored at 1 kHz.
    #[id = "ttilt"]
    pub target_tilt_db: FloatParam,

    /// Custom treble shelf gain at 10 kHz.
    #[id = "ttreb"]
    pub target_treble_db: FloatParam,

    /// Accent, contrast and light/dark peer. This is plugin state, not a host
    /// parameter: appearance is not audio automation.
    #[persist = "editor-appearance"]
    pub appearance: Mutex<AppearanceSettings>,

    /// Editor size, persisted so reopening a session keeps the user's resize.
    #[persist = "editor-state"]
    pub editor_state: PersistedEditorState,

    /// Processing topology the saved session was written with. Written as
    /// [`PROCESSING_TOPOLOGY_VERSION`] on every save.
    ///
    /// Sessions saved before this field existed have no key. nice-plug leaves
    /// an absent persisted field at its default, so they load as the current
    /// topology. The pre-split topology cannot be recovered from the state; see
    /// the "Dry/wet topology" section of the plugin README.
    #[persist = "processing-topology"]
    pub processing_topology: Mutex<u32>,
}

/// Version of the Correction/Tone/dry-wet topology written by this build.
///
/// * `1`: before the Correction stage split (`5742325`). The dry branch was the
///   uncorrected input, and the wet branch was the whole merged chain.
/// * `2`: the dedicated Correction stage runs first, so the dry branch is the
///   corrected signal and the Correction is applied at every dry/wet value.
///
/// Version 1 is not written by any current build, and it cannot be detected
/// from saved state, so no migration is attempted.
pub const PROCESSING_TOPOLOGY_VERSION: u32 = 2;

impl Default for PluginParams {
    fn default() -> Self {
        Self {
            correction_enabled: BoolParam::new("Correction enabled", true),
            bypass: BoolParam::new("Bypass", false),
            output_trim_db: FloatParam::new(
                "Output trim",
                0.0,
                FloatRange::Linear {
                    min: -24.0,
                    max: 12.0,
                },
            )
            .with_unit(" dB")
            .with_step_size(0.1),
            preamp_db: FloatParam::new(
                "Preamp / auto-headroom",
                0.0,
                FloatRange::Linear {
                    min: -24.0,
                    max: 12.0,
                },
            )
            .with_unit(" dB")
            .with_step_size(0.1),
            latency_mode: EnumParam::new("Latency mode", LatencyMode::ZeroLatency),
            dry_wet: FloatParam::new(
                "Dry/wet",
                100.0,
                FloatRange::Linear {
                    min: 0.0,
                    max: 100.0,
                },
            )
            .with_unit(" %")
            .with_step_size(1.0),
            mono: BoolParam::new("Mono check", false),
            solo: EnumParam::new("Solo", SoloModeParam::Off),
            target_mode: EnumParam::new("Target", TargetMode::Profile),
            target_bass_db: FloatParam::new(
                "Target bass",
                6.0,
                FloatRange::Linear {
                    min: -6.0,
                    max: 12.0,
                },
            )
            .with_unit(" dB")
            .with_step_size(0.1),
            target_tilt_db: FloatParam::new(
                "Target tilt",
                -6.0,
                FloatRange::Linear {
                    min: -12.0,
                    max: 6.0,
                },
            )
            .with_unit(" dB")
            .with_step_size(0.1),
            target_treble_db: FloatParam::new(
                "Target treble",
                0.0,
                FloatRange::Linear {
                    min: -6.0,
                    max: 6.0,
                },
            )
            .with_unit(" dB")
            .with_step_size(0.1),
            correction_json: Mutex::new(default_correction_json()),
            profile_settings: Mutex::new(ProfileSelection::default().to_json()),
            correction_file: Mutex::new(String::new()),
            appearance: Mutex::new(AppearanceSettings::default()),
            editor_state: PersistedEditorState::default(),
            processing_topology: Mutex::new(PROCESSING_TOPOLOGY_VERSION),
        }
    }
}

impl PluginParams {
    /// Read the current processing values. This is called once per block and
    /// only performs atomic loads (plus a couple of enum conversions).
    pub fn monitor_settings(&self) -> crate::processor::MonitorSettings {
        crate::processor::MonitorSettings {
            correction_enabled: self.correction_enabled.value(),
            bypass: self.bypass.value(),
            output_trim_db: self.output_trim_db.value(),
            preamp_db: self.preamp_db.value(),
            dry_wet: self.dry_wet.value() / 100.0,
            mono: self.mono.value(),
            solo: self.solo.value().into(),
        }
    }

    /// Resolve the target controls for the profile worker.
    pub fn target_settings(&self) -> TargetSettings {
        TargetSettings {
            mode: self.target_mode.value(),
            bass_db: self.target_bass_db.value(),
            tilt_db_at_20k: self.target_tilt_db.value(),
            treble_db: self.target_treble_db.value(),
        }
    }

    /// Read the persisted appearance settings.
    pub fn appearance(&self) -> AppearanceSettings {
        match self.appearance.lock() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    /// Replace the persisted appearance settings.
    pub fn set_appearance(&self, settings: AppearanceSettings) {
        let settings = settings.clamped();
        match self.appearance.lock() {
            Ok(mut guard) => *guard = settings,
            Err(poisoned) => *poisoned.into_inner() = settings,
        }
    }

    /// Copy the stored correction document out of the params lock.
    ///
    /// Control thread only. The returned string is handed to the background
    /// profile worker; the audio thread never sees it.
    pub fn correction_json_string(&self) -> String {
        match self.correction_json.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// File name saved with the loaded correction, if any.
    pub fn correction_file_name(&self) -> Option<String> {
        let name = match self.correction_file.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        (!name.is_empty()).then_some(name)
    }

    /// Store a validated correction read from a file and switch to the stored
    /// correction mode. Worker thread only; the caller has already parsed and
    /// compiled the document.
    pub fn set_loaded_correction(&self, json: &str, file_name: &str) {
        let settings = ProfileSelection::default().to_json();
        match self.correction_json.lock() {
            Ok(mut guard) => *guard = json.to_string(),
            Err(poisoned) => *poisoned.into_inner() = json.to_string(),
        }
        match self.correction_file.lock() {
            Ok(mut guard) => *guard = file_name.to_string(),
            Err(poisoned) => *poisoned.into_inner() = file_name.to_string(),
        }
        match self.profile_settings.lock() {
            Ok(mut guard) => *guard = settings.clone(),
            Err(poisoned) => *poisoned.into_inner() = settings.clone(),
        }
    }

    /// Parse the persisted profile selection.
    ///
    /// An invalid or oversized persisted value falls back to the compatible
    /// [`ProfileSelection::default`] rather than failing state load.
    pub fn profile_selection(&self) -> ProfileSelection {
        let text = match self.profile_settings.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        match ProfileSelection::from_json(&text) {
            Ok(selection) => selection,
            Err(error) => {
                nice_plug::nice_error!(
                    "Neutrafi Monitor Correction: persisted profile settings are invalid \
                     ({error}); using the stored correction instead"
                );
                ProfileSelection::default()
            }
        }
    }

    /// Validate and replace the persisted profile selection.
    ///
    /// This is the entry point a future editor will call. The audio thread is
    /// unaffected; the caller sends the new selection to the profile worker.
    #[allow(dead_code)] // Reserved for the plugin editor; exercised by unit tests.
    pub fn set_profile_selection(
        &self,
        selection: &ProfileSelection,
    ) -> Result<(), crate::profile::ProfileLoadError> {
        let mut selection = selection.clone();
        selection.validate()?;
        let text = selection.to_json();
        if text.len() > crate::profile::MAX_PROFILE_SETTINGS_BYTES {
            return Err(crate::profile::ProfileLoadError::TooLarge {
                path: "profile-settings".to_string(),
                len: text.len(),
                max: crate::profile::MAX_PROFILE_SETTINGS_BYTES,
            });
        }
        match self.profile_settings.lock() {
            Ok(mut guard) => *guard = text,
            Err(poisoned) => {
                let mut guard = poisoned.into_inner();
                *guard = text;
            }
        }
        Ok(())
    }
}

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
