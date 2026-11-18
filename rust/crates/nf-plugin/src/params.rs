//! Host parameters for Neutrafi Monitor Correction.
//!
//! Parameter IDs are stable and must not change: hosts store automation by
//! ID. The parameter names contain no "VST" trademark, and the product name is
//! "Neutrafi Monitor Correction".

use std::sync::Mutex;

use nih_plug::prelude::*;

use crate::correction::default_correction_json;
use crate::processor::SoloMode;
use crate::profile::ProfileSelection;

/// Latency modes exposed to the host.
///
/// Only [`LatencyMode::ZeroLatency`] changes processing today. The other two
/// modes are reserved so hosts and sessions can store the user's choice before
/// the corresponding engines land; they currently use the same zero-latency
/// path and the plugin reports 0 samples of latency for every mode.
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
    /// Latency reported to the host for every mode. Zero until a future
    /// linear-phase mode actually introduces a delay line.
    pub const fn latency_samples(self) -> u32 {
        0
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
    /// The correction stage itself. Turning this off is a bit-exact
    /// pass-through, independently of the bypass parameter.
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
}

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
            correction_json: Mutex::new(default_correction_json()),
            profile_settings: Mutex::new(ProfileSelection::default().to_json()),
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
                nih_plug::log::error!(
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
    fn only_zero_latency_is_implemented_and_all_report_zero() {
        for mode in [
            LatencyMode::ZeroLatency,
            LatencyMode::Balanced,
            LatencyMode::LinearPhase,
        ] {
            assert_eq!(mode.latency_samples(), 0);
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
}
