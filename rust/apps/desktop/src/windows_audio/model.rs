//! Plain types for the Windows live session: the output, whether the effect
//! is set up there, and what the app reports. No Windows calls live here.

use nf_audio_windows::state::{EffectState, SettingsStatus, CORRECTED_CHANNELS, CORRECTED_RATES};

/// One render output the session follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputInfo {
    pub id: String,
    pub name: String,
    pub sample_rate_hz: u32,
    pub channels: u32,
    /// The user turned its audio enhancements off, so Windows loads no effect on it.
    pub enhancements_off: bool,
}

/// Whether the effect is installed and set up on an output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupState {
    NoOutput,
    NotInstalled {
        output_id: String,
        output_name: String,
    },
    NotSetUp {
        output_id: String,
        output_name: String,
    },
    SetUp,
}

impl SetupState {
    pub fn is_set_up(&self) -> bool {
        matches!(self, Self::SetUp)
    }
}

/// What the app shows about live correction on Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveState {
    NotInstalled {
        output_id: String,
        output_name: String,
    },
    NotSetUp {
        output_id: String,
        output_name: String,
    },
    /// The effect is set up, but the user turned the output's audio enhancements off.
    EnhancementsOff {
        output_name: String,
    },
    NoOutput,
    /// No live session is running.
    Stopped,
    /// The app wrote the settings and holds the lock; Windows has not started processing yet.
    Ready,
    /// The effect loaded, accepted the settings and is processing.
    Live {
        sample_rate: u32,
        channels: u16,
        block_frames: u32,
    },
    /// The effect refused the settings file; `kind` is the short error kind.
    Refused {
        kind: String,
    },
    /// The effect or the writer failed; `detail` is a short reason.
    Fault {
        detail: String,
    },
    /// Sound plays but the effect has not reported itself for two seconds.
    NotLoaded,
    /// The output plays in a format the effect passes through unchanged.
    UnsupportedFormat {
        sample_rate: u32,
        channels: u32,
    },
}

impl LiveState {
    /// Stable code for the UI and the remote protocol.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotInstalled { .. } => "not_installed",
            Self::NotSetUp { .. } => "not_set_up",
            Self::EnhancementsOff { .. } => "enhancements_off",
            Self::NoOutput => "no_output",
            Self::Stopped => "stopped",
            Self::Ready => "ready",
            Self::Live { .. } => "live",
            Self::Refused { .. } => "refused",
            Self::Fault { .. } => "fault",
            Self::NotLoaded => "not_loaded",
            Self::UnsupportedFormat { .. } => "unsupported_format",
        }
    }

    /// The message shown under Correction, in the tray and by the CLI.
    pub fn message(&self) -> String {
        match self {
            Self::NotInstalled { output_name, .. } | Self::NotSetUp { output_name, .. } => {
                format!("Correction is not set up on {output_name}.")
            }
            Self::EnhancementsOff { output_name } => {
                nf_audio_windows::enhancements_off_text(output_name)
            }
            Self::NoOutput => "No output device is connected.".to_string(),
            Self::Stopped => {
                "Preview only — start system audio to apply EQ to playback.".to_string()
            }
            Self::Ready => "Ready. Correction starts with the next sound.".to_string(),
            Self::Live { .. } => "System audio is routed through Neutrafi.".to_string(),
            Self::Refused { kind } => format!(
                "Windows refused the correction settings ({kind}). Restart correction to try again."
            ),
            Self::Fault { detail } if !detail.is_empty() => {
                let reason = detail.trim_end_matches('.');
                format!("{reason}. Restart correction to try again.")
            }
            Self::Fault { .. } => {
                "Correction stopped after an internal error. Restart correction to try again."
                    .to_string()
            }
            Self::NotLoaded => "Windows has not loaded the effect on this output.".to_string(),
            Self::UnsupportedFormat {
                sample_rate,
                channels,
            } => format!(
                "This output plays {channels} {} at {} kHz. Correction needs {} to {} channels and at most {} kHz, so sound passes through unchanged.",
                if *channels == 1 { "channel" } else { "channels" },
                f64::from(*sample_rate) / 1_000.0,
                CORRECTED_CHANNELS.start(),
                CORRECTED_CHANNELS.end(),
                CORRECTED_RATES.end() / 1_000,
            ),
        }
    }

    /// True while a live session is active (even before Windows loads the effect).
    pub fn is_running(&self) -> bool {
        matches!(
            self,
            Self::Ready
                | Self::Live { .. }
                | Self::Refused { .. }
                | Self::Fault { .. }
                | Self::NotLoaded
        )
    }

    /// True when the effect really processes sound right now.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_live(&self) -> bool {
        matches!(self, Self::Live { .. })
    }

    /// True when the error state with Restart applies.
    pub fn is_faulted(&self) -> bool {
        matches!(
            self,
            Self::Refused { .. } | Self::Fault { .. } | Self::NotLoaded
        )
    }

    /// The output the Set up button acts on, when the effect is missing.
    pub fn setup_target(&self) -> Option<(&str, &str)> {
        match self {
            Self::NotInstalled {
                output_id,
                output_name,
            }
            | Self::NotSetUp {
                output_id,
                output_name,
            } => Some((output_id, output_name)),
            _ => None,
        }
    }
}

/// Inputs to [`classify`].
pub struct Inputs<'a> {
    pub active: bool,
    pub output: Option<&'a OutputInfo>,
    pub setup: &'a SetupState,
    pub effect: Option<&'a EffectState>,
    pub state_error: Option<&'a str>,
    pub writer_error: Option<&'a str>,
    pub not_loaded: bool,
}

/// Turns the session's inputs into the state the app shows. Pure, so every
/// combination is tested on Linux.
pub fn classify(inputs: Inputs<'_>) -> LiveState {
    let Some(output) = inputs.output else {
        return LiveState::NoOutput;
    };
    match inputs.setup {
        SetupState::NoOutput => return LiveState::NoOutput,
        SetupState::NotInstalled { .. } => {
            return LiveState::NotInstalled {
                output_id: output.id.clone(),
                output_name: output.name.clone(),
            }
        }
        SetupState::NotSetUp { .. } => {
            return LiveState::NotSetUp {
                output_id: output.id.clone(),
                output_name: output.name.clone(),
            }
        }
        SetupState::SetUp => {}
    }
    let locked = inputs.effect.filter(|effect| effect.locked);
    if output.enhancements_off && locked.is_none() {
        return LiveState::EnhancementsOff {
            output_name: output.name.clone(),
        };
    }
    if !inputs.active {
        return LiveState::Stopped;
    }
    // What the effect locked is newer than the format read when the session started.
    let sample_rate = locked
        .and_then(|effect| effect.sample_rate)
        .unwrap_or(output.sample_rate_hz);
    let channels = locked
        .and_then(|effect| effect.channels)
        .map_or(output.channels, u32::from);
    if !CORRECTED_RATES.contains(&sample_rate) || !CORRECTED_CHANNELS.contains(&channels) {
        return LiveState::UnsupportedFormat {
            sample_rate,
            channels,
        };
    }
    if let Some(error) = inputs.writer_error {
        return LiveState::Fault {
            detail: format!("Could not write the correction settings: {error}."),
        };
    }
    if let Some(error) = inputs.state_error {
        return LiveState::Fault {
            detail: error.to_string(),
        };
    }
    if inputs.not_loaded {
        return LiveState::NotLoaded;
    }
    let Some(effect) = inputs.effect else {
        return LiveState::Ready;
    };
    if !effect.locked {
        return LiveState::Ready;
    }
    if effect.fault.is_some() {
        return LiveState::Fault {
            detail: "Correction stopped after an internal error.".to_string(),
        };
    }
    if effect.settings == SettingsStatus::Refused {
        return LiveState::Refused {
            kind: effect
                .settings_error
                .clone()
                .unwrap_or_else(|| "invalid".to_string()),
        };
    }
    if effect.settings == SettingsStatus::Accepted && effect.processing {
        if let (Some(sample_rate), Some(channels), Some(block_frames)) =
            (effect.sample_rate, effect.channels, effect.block_frames)
        {
            return LiveState::Live {
                sample_rate,
                channels,
                block_frames,
            };
        }
    }
    LiveState::Ready
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_audio_windows::state::{EffectState, SettingsStatus, STATE_VERSION};

    fn output() -> OutputInfo {
        OutputInfo {
            id: "{0.0.0.00000000}.{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}".to_string(),
            name: "Speakers".to_string(),
            sample_rate_hz: 48_000,
            channels: 2,
            enhancements_off: false,
        }
    }

    fn effect() -> EffectState {
        EffectState {
            version: STATE_VERSION,
            locked: true,
            processing: true,
            sample_rate: Some(48_000),
            channels: Some(2),
            block_frames: Some(512),
            settings: SettingsStatus::Accepted,
            settings_stamp: Some("a:0".to_string()),
            settings_error: None,
            fault: None,
            clips: 0,
        }
    }

    fn inputs<'a>(
        output: &'a OutputInfo,
        setup: &'a SetupState,
        effect: &'a EffectState,
    ) -> Inputs<'a> {
        Inputs {
            active: true,
            output: Some(output),
            setup,
            effect: Some(effect),
            state_error: None,
            writer_error: None,
            not_loaded: false,
        }
    }

    #[test]
    fn setup_states_name_the_output() {
        let output = output();
        let effect = effect();
        let not_installed = SetupState::NotInstalled {
            output_id: output.id.clone(),
            output_name: output.name.clone(),
        };
        let state = classify(inputs(&output, &not_installed, &effect));
        assert_eq!(state.code(), "not_installed");
        assert_eq!(state.message(), "Correction is not set up on Speakers.");
        assert_eq!(state.setup_target(), Some((output.id.as_str(), "Speakers")));
        assert!(!state.is_running());

        let not_set_up = SetupState::NotSetUp {
            output_id: output.id.clone(),
            output_name: output.name.clone(),
        };
        let state = classify(inputs(&output, &not_set_up, &effect));
        assert_eq!(state.code(), "not_set_up");
        assert!(!state.is_running());
    }

    #[test]
    fn no_output_and_stopped_have_their_own_states() {
        let state = classify(Inputs {
            active: false,
            output: None,
            setup: &SetupState::NoOutput,
            effect: None,
            state_error: None,
            writer_error: None,
            not_loaded: false,
        });
        assert_eq!(state, LiveState::NoOutput);
        let output = output();
        let setup = SetupState::SetUp;
        let state = classify(Inputs {
            active: false,
            output: Some(&output),
            setup: &setup,
            effect: None,
            state_error: None,
            writer_error: None,
            not_loaded: false,
        });
        assert_eq!(state, LiveState::Stopped);
    }

    #[test]
    fn ready_live_refused_and_fault_follow_the_effect_state() {
        let output = output();
        let setup = SetupState::SetUp;
        let mut effect = effect();
        assert_eq!(
            classify(inputs(&output, &setup, &effect)),
            LiveState::Live {
                sample_rate: 48_000,
                channels: 2,
                block_frames: 512
            }
        );
        let live = classify(inputs(&output, &setup, &effect));
        assert!(live.is_live() && live.is_running() && !live.is_faulted());

        effect.processing = false;
        assert_eq!(classify(inputs(&output, &setup, &effect)), LiveState::Ready);
        assert_eq!(
            LiveState::Ready.message(),
            "Ready. Correction starts with the next sound."
        );

        effect.processing = true;
        effect.settings = SettingsStatus::Refused;
        effect.settings_error = Some("bad_json".to_string());
        let refused = classify(inputs(&output, &setup, &effect));
        assert_eq!(
            refused,
            LiveState::Refused {
                kind: "bad_json".to_string()
            }
        );
        assert!(refused.is_faulted() && !refused.is_live());

        effect.settings = SettingsStatus::Accepted;
        effect.settings_error = None;
        effect.fault = Some("processing fault".to_string());
        let fault = classify(inputs(&output, &setup, &effect));
        assert_eq!(fault.code(), "fault");
        assert!(fault.is_faulted());

        effect.fault = None;
        effect.locked = false;
        assert_eq!(classify(inputs(&output, &setup, &effect)), LiveState::Ready);
    }

    #[test]
    fn switched_off_enhancements_are_named_unless_the_effect_runs() {
        let mut output = output();
        output.enhancements_off = true;
        let setup = SetupState::SetUp;
        let running = effect();
        assert!(classify(inputs(&output, &setup, &running)).is_live());

        // Also before a session starts, and before a guess about why nothing loaded.
        for (active, not_loaded) in [(true, false), (true, true), (false, false)] {
            let state = classify(Inputs {
                active,
                effect: None,
                not_loaded,
                ..inputs(&output, &setup, &running)
            });
            assert_eq!(state.code(), "enhancements_off");
            assert_eq!(
                state.message(),
                "Audio enhancements are off for Speakers. Turn them on in the Windows Sound settings to use Correction."
            );
            assert!(!state.is_running() && !state.is_faulted());
        }
    }

    #[test]
    fn a_format_the_effect_passes_through_is_never_called_live() {
        let setup = SetupState::SetUp;
        let state_of = |output: &OutputInfo, effect: Option<&EffectState>, not_loaded| {
            classify(Inputs {
                active: true,
                output: Some(output),
                setup: &setup,
                effect,
                state_error: None,
                writer_error: None,
                not_loaded,
            })
        };
        // What the effect locked wins over the format read when the session started.
        let mut mono = effect();
        mono.channels = Some(1);
        let state = state_of(&output(), Some(&mono), false);
        assert_eq!(state.code(), "unsupported_format");
        assert_eq!(
            state.message(),
            "This output plays 1 channel at 48 kHz. Correction needs 2 to 8 channels and at most 384 kHz, so sound passes through unchanged."
        );
        assert!(!state.is_running() && !state.is_faulted());

        // The effect builds no chain above 384 kHz, so it reports nothing at all.
        let mut fast = output();
        fast.sample_rate_hz = 705_600;
        let state = state_of(&fast, None, true);
        assert_eq!(state.code(), "unsupported_format");
        assert!(state.message().contains("2 channels at 705.6 kHz"));
        let slowed = effect();
        assert!(state_of(&fast, Some(&slowed), false).is_live());
    }

    #[test]
    fn not_loaded_and_errors_are_faults() {
        let output = output();
        let setup = SetupState::SetUp;
        let effect = effect();
        let mut i = inputs(&output, &setup, &effect);
        i.not_loaded = true;
        let state = classify(i);
        assert_eq!(
            state.message(),
            "Windows has not loaded the effect on this output."
        );
        assert!(state.is_faulted());

        let i = Inputs {
            writer_error: Some("disk full"),
            ..inputs(&output, &setup, &effect)
        };
        assert_eq!(classify(i).code(), "fault");

        let i = Inputs {
            state_error: Some("bad size"),
            ..inputs(&output, &setup, &effect)
        };
        assert!(classify(i).is_faulted());
    }
}
