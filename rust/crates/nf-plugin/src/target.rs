//! The target curve selected in the plugin editor.
//!
//! The desktop profile already carries a target stage. The editor can replace
//! that stage with the user's Preference/Flat/Custom choice without touching
//! the correction itself; the replacement is performed off the audio thread
//! when the profile worker composes the next `nf-eq` document.
//!
//! All of this is host-visible parameter state: it persists with the normal
//! plugin state and is safe to read from the audio thread (the values are
//! copied into [`crate::params::PluginParams::target_settings`] before the
//! worker builds a bank).

use nf_profile::TargetRef;
use nf_target::{TargetParams, TargetPreset, TargetShape};
use nice_plug::prelude::Enum;

/// Which target curve the plugin should apply.
#[derive(Enum, Debug, Default, PartialEq, Eq, Clone, Copy)]
pub enum TargetMode {
    /// Keep the target embedded in the desktop profile (the pre-editor
    /// behaviour, and the safe default for sessions created elsewhere).
    #[id = "profile"]
    #[name = "Profile"]
    #[default]
    Profile,
    /// Neutrafi's Preference target with the bass/tilt amounts from the
    /// editor.
    #[id = "preference"]
    #[name = "Preference"]
    Preference,
    /// A literal 0 dB target (no ear-gain placeholder).
    #[id = "flat"]
    #[name = "Flat"]
    Flat,
    /// Bass, tilt and treble set by hand, and nothing else.
    #[id = "custom"]
    #[name = "Custom"]
    Custom,
}

impl TargetMode {
    /// Display label used by the editor and status text.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Profile => "Profile",
            Self::Preference => "Preference",
            Self::Flat => "Flat",
            Self::Custom => "Custom",
        }
    }

    /// Whether the bass/tilt controls apply to this mode.
    pub const fn uses_bass_tilt(self) -> bool {
        matches!(self, Self::Preference | Self::Custom)
    }

    /// Whether the treble control applies to this mode.
    pub const fn uses_treble(self) -> bool {
        matches!(self, Self::Custom)
    }
}

/// Values needed to resolve a target off the audio thread.
///
/// The four values map one-to-one to the `target`, `tbass`, `ttilt` and
/// `ttreb` host parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetSettings {
    /// Selected target mode.
    pub mode: TargetMode,
    /// Preference low-shelf gain at 105 Hz.
    pub bass_db: f32,
    /// Preference tilt at 20 kHz, anchored at 1 kHz.
    pub tilt_db_at_20k: f32,
    /// Custom treble shelf gain at 10 kHz.
    pub treble_db: f32,
}

impl Default for TargetSettings {
    fn default() -> Self {
        Self {
            mode: TargetMode::Profile,
            bass_db: 6.0,
            tilt_db_at_20k: -6.0,
            treble_db: 0.0,
        }
    }
}

impl TargetSettings {
    /// Resolve to an `nf-profile` target reference.
    ///
    /// `profile_target` is the target embedded in the loaded desktop profile,
    /// if any. It is only used by [`TargetMode::Profile`]; the other modes
    /// deliberately replace it. Returns `None` when there is nothing to add
    /// (Profile mode with no desktop profile).
    pub fn resolved(&self, profile_target: Option<&TargetRef>) -> Option<TargetRef> {
        match self.mode {
            TargetMode::Profile => profile_target.cloned(),
            TargetMode::Preference => Some(TargetRef::with_params(
                TargetPreset::Preference,
                TargetParams {
                    bass_db: f64::from(self.bass_db),
                    tilt_db_at_20k: f64::from(self.tilt_db_at_20k),
                    treble_db: 0.0,
                },
            )),
            TargetMode::Flat => Some(TargetRef::from_preset(TargetPreset::Flat)),
            TargetMode::Custom => Some(TargetRef {
                preset: TargetPreset::Preference,
                params: Some(TargetParams {
                    bass_db: f64::from(self.bass_db),
                    tilt_db_at_20k: f64::from(self.tilt_db_at_20k),
                    treble_db: f64::from(self.treble_db),
                }),
                // The three sliders are the whole curve: the ear gain of
                // Preference has no control here, so it does not play.
                shape: Some(TargetShape { ear_gain_db: 0.0 }),
            }),
        }
    }

    /// Target magnitude response at one frequency, in dB.
    ///
    /// Returns 0 dB when no target applies. This is a pure function and is
    /// called by the profile worker when it fills the editor snapshot, never
    /// from `process()`.
    #[allow(dead_code)] // used by tests; the worker evaluates the resolved TargetRef directly
    pub fn response_db(&self, profile_target: Option<&TargetRef>, frequency_hz: f64) -> f64 {
        self.resolved(profile_target)
            .map(|target| target.response_db(frequency_hz))
            .unwrap_or(0.0)
    }

    /// Stable label for the status/snapshot text.
    pub fn label(&self) -> &'static str {
        self.mode.label()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_profile_target_for_old_sessions() {
        let settings = TargetSettings::default();
        assert_eq!(settings.mode, TargetMode::Profile);
        assert!(settings.resolved(None).is_none());
        assert_eq!(settings.response_db(None, 20.0), 0.0);
    }

    #[test]
    fn preference_uses_the_editor_bass_and_tilt_amounts() {
        let settings = TargetSettings {
            mode: TargetMode::Preference,
            bass_db: 4.0,
            tilt_db_at_20k: -3.0,
            treble_db: 0.0,
        };
        // The default Preference target is +6 dB at 20 Hz; scaling the shelf
        // to +4 dB must produce a lower but still positive bass response.
        let default = TargetSettings {
            mode: TargetMode::Preference,
            ..TargetSettings::default()
        };
        let bass = settings.response_db(None, 20.0);
        assert!(bass > 2.0 && bass < default.response_db(None, 20.0));
        // The 1 kHz anchor is always 0 dB.
        assert!(settings.response_db(None, 1_000.0).abs() < 0.001);
    }

    #[test]
    fn flat_is_literally_zero_db() {
        let settings = TargetSettings {
            mode: TargetMode::Flat,
            ..TargetSettings::default()
        };
        for frequency in [20.0, 105.0, 1_000.0, 10_000.0, 20_000.0] {
            assert!(settings.response_db(None, frequency).abs() < 0.001);
        }
    }

    #[test]
    fn custom_uses_the_treble_shelf() {
        let flat_treble = TargetSettings {
            mode: TargetMode::Custom,
            treble_db: 0.0,
            ..TargetSettings::default()
        };
        let lifted_treble = TargetSettings {
            mode: TargetMode::Custom,
            treble_db: 6.0,
            ..TargetSettings::default()
        };
        assert!(
            lifted_treble.response_db(None, 10_000.0)
                > flat_treble.response_db(None, 10_000.0) + 1.0
        );
    }

    #[test]
    fn custom_with_every_slider_at_0_is_flat() {
        let zero = TargetSettings {
            mode: TargetMode::Custom,
            bass_db: 0.0,
            tilt_db_at_20k: 0.0,
            treble_db: 0.0,
        };
        for frequency in [20.0, 105.0, 1_000.0, 3_000.0, 10_000.0, 20_000.0] {
            let played = zero.response_db(None, frequency);
            assert!(played.abs() < 0.001, "{frequency} Hz plays {played} dB");
        }
    }

    #[test]
    fn profile_mode_uses_the_profile_target_when_present() {
        let profile_target = TargetRef::from_preset(TargetPreset::Flat);
        let settings = TargetSettings::default();
        assert_eq!(
            settings.resolved(Some(&profile_target)),
            Some(profile_target)
        );
    }
}
