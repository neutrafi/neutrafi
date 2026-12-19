use super::{AppHandle, AppState, AudioStatus, CommandError, State};
#[cfg(target_os = "macos")]
use crate::app_state::LiveEqProcessor;
#[cfg(target_os = "macos")]
use crate::eq_commands::current_settings;
#[cfg(target_os = "macos")]
use crate::{live_chain, tray};
#[cfg(target_os = "macos")]
use nf_audio_macos::MacAudioSession;

/// True while the live system-audio tap runs. Software volume reaches the output only then.
pub(crate) fn live_tap_running(state: &AppState) -> bool {
    #[cfg(target_os = "macos")]
    {
        state
            .live
            .lock()
            .ok()
            .and_then(|live| live.as_ref().map(|session| session.is_running()))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        false
    }
}

#[cfg(target_os = "macos")]
pub(super) fn mac_audio_status(state: &AppState) -> Result<AudioStatus, CommandError> {
    let correction_latency_samples = state
        .correction
        .lock()
        .map(|control| control.latency_samples())
        .unwrap_or(0);
    let live = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?;
    match live.as_ref() {
        Some(session) => {
            let info = session.info();
            let latency_samples =
                live_chain::chain_latency_samples(info.sample_rate, correction_latency_samples);
            let latency_ms = if info.sample_rate > 0.0 {
                latency_samples as f32 / info.sample_rate as f32 * 1_000.0
            } else {
                0.0
            };
            Ok(AudioStatus {
                running: session.is_running(),
                sample_rate: info.sample_rate,
                buffer_frames: info.buffer_frames,
                latency_samples,
                latency_ms,
                message: if nf_audio_macos::app_taps_degraded() {
                    "System audio is routed through Neutrafi. Per-app levels are off: the app taps could not start."
                } else {
                    "System audio is routed through Neutrafi."
                }
                .to_string(),
                correction_faulted: session.faulted(),
                stepped_aside: crate::bit_perfect::stepped_aside(),
            })
        }
        None => Ok(AudioStatus {
            running: false,
            sample_rate: 0.0,
            buffer_frames: 0,
            latency_samples: 0,
            latency_ms: 0.0,
            message: "Preview only — start system audio to apply EQ to playback.".to_string(),
            correction_faulted: false,
            stepped_aside: crate::bit_perfect::stepped_aside(),
        }),
    }
}

#[tauri::command]
pub(crate) async fn start_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        if crate::bit_perfect::blocks_start(&app) {
            return Err(CommandError::new(
                "audio.stepped_aside",
                "Neutrafi is out of the audio path while Correction is off. Turn Correction on to start system audio.",
            ));
        }
        if state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?
            .is_some()
        {
            return mac_audio_status(state.inner());
        }
        let settings = current_settings(&state)?;
        if let Ok(mut control) = state.correction.lock() {
            control.set_eq(settings);
        }
        let probe = tauri::async_runtime::spawn_blocking(MacAudioSession::probe)
            .await
            .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?
            .map_err(|error| CommandError::new("audio.start", format!("{error}")))?;
        let sample_rate = probe.sample_rate.round() as u32;
        let runtime = {
            let mut control = state
                .correction
                .lock()
                .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
            control
                .prepare_session(sample_rate)
                .map_err(|message| CommandError::new("audio.start", message))?
        };
        // Tell the chain which controls the output owns before audio flows.
        let sync_app = app.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            crate::volume_control::emit_current(&sync_app, None)
        })
        .await;
        let started = tauri::async_runtime::spawn_blocking(move || {
            MacAudioSession::start(Box::new(LiveEqProcessor::new(runtime)))
        })
        .await
        .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?;
        let session = match started {
            Ok(session) => session,
            Err(error) => {
                if let Ok(mut control) = state.correction.lock() {
                    control.clear_session();
                }
                return Err(CommandError::new("audio.start", format!("{error}")));
            }
        };
        // Core Audio may have settled on a rate other than the probe's; have
        // the control side rebuild bank, EQ and headroom at the live rate.
        if let Ok(mut control) = state.correction.lock() {
            control.refresh_after_start();
        }
        *state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))? = Some(session);
        tray::audio_changed(&app);
        mac_audio_status(state.inner())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            "Live system audio is implemented for macOS in this slice.",
        ))
    }
}

#[tauri::command]
pub(crate) fn stop_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        if let Some(session) = state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?
            .take()
        {
            session.stop();
            tray::audio_changed(&app);
        }
        if let Ok(mut control) = state.correction.lock() {
            control.clear_session();
        }
        mac_audio_status(state.inner())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            "Live system audio is implemented for macOS in this slice.",
        ))
    }
}

#[tauri::command]
pub(super) async fn restart_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        if let Some(session) = state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?
            .take()
        {
            session.stop();
        }
        if let Ok(mut control) = state.correction.lock() {
            control.clear_session();
        }
        start_audio(app, state).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            "Live system audio is implemented for macOS in this slice.",
        ))
    }
}

pub(crate) fn audio_status_for(state: &AppState) -> Result<AudioStatus, CommandError> {
    #[cfg(target_os = "macos")]
    {
        mac_audio_status(state)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        Ok(AudioStatus {
            running: false,
            sample_rate: 0.0,
            buffer_frames: 0,
            latency_samples: 0,
            latency_ms: 0.0,
            message: "Live system audio is implemented for macOS in this slice.".to_string(),
            correction_faulted: false,
            stepped_aside: false,
        })
    }
}

#[tauri::command]
pub(super) fn audio_status(state: State<'_, AppState>) -> Result<AudioStatus, CommandError> {
    audio_status_for(state.inner())
}
