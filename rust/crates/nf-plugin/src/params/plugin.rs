//! The host parameter set and its defaults.
#![allow(clippy::wildcard_imports)]

use super::*;

#[derive(Params)]
pub struct PluginParams {
    /// The correction stage switch. For legacy stored-correction documents,
    /// turning this off is a bit-exact pass-through, independent of `bypass`.
    /// For desktop profiles it selects the same level-matched preamp-only path
    /// as `bypass`; the EQ stage keeps running.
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

/// Version of the Correction/EQ/dry-wet topology written by this build.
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
            bypass: BoolParam::new("Bypass", false).make_bypass(),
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
mod tests;
