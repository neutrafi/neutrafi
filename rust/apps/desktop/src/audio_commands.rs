use super::{AppHandle, AppState, AudioStatus, CommandError, Manager, State};
#[cfg(target_os = "macos")]
use crate::app_state::LiveEqProcessor;
use crate::app_state::LiveSession;
use crate::tray;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// One start at a time. Turning Correction on while Neutrafi is out of the
/// audio path starts audio twice: from the switch and from `bit_perfect`. The
/// slower start would fail and detach the running session from its controls.
static STARTING: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// The output an automatic restart failed on. The outer `Option` is empty
/// when nothing waits for a retry; the inner one when no output was in use.
static RETRY_AFTER: Mutex<Option<Option<String>>> = Mutex::new(None);

fn retry_after() -> MutexGuard<'static, Option<Option<String>>> {
    RETRY_AFTER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the live session must start again to serve the output in use.
/// `stale` is empty when no session exists.
fn must_restart(
    stale: Option<bool>,
    retry_after: Option<Option<String>>,
    output: impl FnOnce() -> Option<String>,
) -> bool {
    match stale {
        Some(stale) => stale,
        // A start that failed is tried again on another output only: each try
        // adds and removes a device, and that comes back as a device change.
        None => retry_after.is_some_and(|failed_on| failed_on != output()),
    }
}

/// True when the session ended by itself, such as after a PipeWire restart.
/// The Windows session never does: it stays to say why nothing is corrected.
fn has_ended(session: &LiveSession) -> bool {
    !cfg!(target_os = "windows") && !session.is_running()
}

/// True when the session no longer plays on the output in use. The Linux
/// engine and the Windows session follow the output themselves.
fn is_stale(session: &LiveSession) -> bool {
    #[cfg(target_os = "macos")]
    let changed = session.output_changed();
    #[cfg(not(target_os = "macos"))]
    let changed = false;
    changed || has_ended(session)
}

/// Keep live audio on the output in use. The device watcher calls this on its
/// own thread after every device change.
pub(crate) fn follow_output(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    crate::windows_audio::on_device_event(app);
    let state = app.state::<AppState>();
    let Ok(stale) = state.live.lock().map(|live| live.as_ref().map(is_stale)) else {
        return;
    };
    let output = || {
        crate::device_commands::service()
            .backend()
            .default_output_uid()
            .ok()
            .flatten()
    };
    // A measurement stopped the session itself and starts it again.
    if stale.is_none() && crate::measure_commands::measuring() {
        return;
    }
    let waiting = retry_after().clone();
    if !must_restart(stale, waiting, output) {
        return;
    }
    tracing::info!("The output in use changed. Starting system audio on it.");
    let restarted = tauri::async_runtime::block_on(restart_audio(app.clone(), app.state()));
    if let Err(error) = restarted {
        tracing::warn!("Could not start system audio: {}", error.message);
        *retry_after() = Some(output());
    }
}

/// True while the live system-audio path runs. Software volume reaches the
/// output only then (not on Windows, where the device keeps its own volume).
pub(crate) fn live_tap_running(state: &AppState) -> bool {
    state
        .live
        .lock()
        .ok()
        .and_then(|live| live.as_ref().map(|session| session.is_running()))
        .unwrap_or(false)
}

/// Starts the macOS tap session around the live chain.
#[cfg(target_os = "macos")]
pub(crate) fn start_session(
    _app: &AppHandle,
    runtime: crate::correction_commands::CorrectionRuntime,
) -> Result<LiveSession, String> {
    nf_audio_macos::MacAudioSession::start(Box::new(LiveEqProcessor::new(runtime)))
        .map_err(|error| format!("{error}"))
}

/// Starts the Linux session with the restore file, the device's volume and
/// the sink's volume callback.
#[cfg(target_os = "linux")]
pub(crate) fn start_session(
    app: &AppHandle,
    runtime: crate::correction_commands::CorrectionRuntime,
) -> Result<LiveSession, String> {
    crate::linux_audio::start_session(app, runtime)
}

/// Starts the Windows session: settings file, lock and state watcher.
#[cfg(target_os = "windows")]
pub(crate) fn start_session(
    app: &AppHandle,
    runtime: crate::correction_commands::CorrectionRuntime,
) -> Result<LiveSession, String> {
    crate::windows_audio::start_session(app, runtime)
}

/// The status message for a live session. macOS notes degraded app taps.
#[cfg(target_os = "macos")]
fn live_message(_info: &nf_audio_macos::LiveInfo) -> String {
    if nf_audio_macos::app_taps_degraded() {
        "System audio is routed through Neutrafi. Per-app levels are off: the app taps could not start."
    } else {
        "System audio is routed through Neutrafi."
    }
    .to_string()
}

/// The status message for a live session. Linux names any bitstream that
/// bypasses the correction, because it is not corrected.
#[cfg(target_os = "linux")]
fn live_message(info: &nf_audio_linux::LiveInfo) -> String {
    let base = "System audio is routed through Neutrafi.";
    match info.passthrough_streams {
        0 => base.to_string(),
        1 => format!("{base} One app sends a bitstream straight to the device, uncorrected."),
        count => {
            format!("{base} {count} apps send a bitstream straight to the device, uncorrected.")
        }
    }
}

/// The status message for a Windows session.
#[cfg(target_os = "windows")]
fn live_message(info: &crate::windows_audio::LiveInfo) -> String {
    crate::windows_audio::live_message(info)
}

pub(super) fn live_audio_status(state: &AppState) -> Result<AudioStatus, CommandError> {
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
                nf_live::chain_latency_samples(info.sample_rate, correction_latency_samples);
            let latency_ms = if info.sample_rate > 0.0 {
                latency_samples as f32 / info.sample_rate as f32 * 1_000.0
            } else {
                0.0
            };
            let message = live_message(&info);
            #[cfg(target_os = "windows")]
            let (effect_state, setup_output_id, setup_output_name) = {
                let state = info.state.code().to_string();
                let (id, name) = match info.state.setup_target() {
                    Some((id, name)) => (Some(id.to_string()), Some(name.to_string())),
                    None => (None, None),
                };
                (Some(state), id, name)
            };
            #[cfg(not(target_os = "windows"))]
            let (effect_state, setup_output_id, setup_output_name) = (None, None, None);
            Ok(AudioStatus {
                running: session.is_running(),
                sample_rate: info.sample_rate,
                buffer_frames: info.buffer_frames,
                latency_samples,
                latency_ms,
                message,
                correction_faulted: session.faulted(),
                stepped_aside: crate::bit_perfect::stepped_aside(),
                effect_state,
                setup_output_id,
                setup_output_name,
            })
        }
        None => {
            #[cfg(target_os = "windows")]
            {
                let idle = crate::windows_audio::idle_state();
                let (id, name) = match idle.setup_target() {
                    Some((id, name)) => (Some(id.to_string()), Some(name.to_string())),
                    None => (None, None),
                };
                Ok(AudioStatus {
                    running: false,
                    sample_rate: 0.0,
                    buffer_frames: 0,
                    latency_samples: 0,
                    latency_ms: 0.0,
                    message: idle.message(),
                    correction_faulted: false,
                    stepped_aside: crate::bit_perfect::stepped_aside(),
                    effect_state: Some(idle.code().to_string()),
                    setup_output_id: id,
                    setup_output_name: name,
                })
            }
            #[cfg(not(target_os = "windows"))]
            Ok(AudioStatus {
                running: false,
                sample_rate: 0.0,
                buffer_frames: 0,
                latency_samples: 0,
                latency_ms: 0.0,
                message: "Preview only — start system audio to apply EQ to playback.".to_string(),
                correction_faulted: false,
                stepped_aside: crate::bit_perfect::stepped_aside(),
                effect_state: None,
                setup_output_id: None,
                setup_output_name: None,
            })
        }
    }
}

#[tauri::command]
pub(crate) async fn start_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    let _one_at_a_time = STARTING.lock().await;
    if crate::bit_perfect::blocks_start(&app) {
        return Err(CommandError::new(
            "audio.stepped_aside",
            "Neutrafi is out of the audio path while Correction is off. Turn Correction on to start system audio.",
        ));
    }
    let ended = {
        let mut live = state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?;
        if live.as_ref().is_some_and(|session| !has_ended(session)) {
            drop(live);
            return live_audio_status(state.inner());
        }
        live.take()
    };
    // A session that ended by itself still holds the engine.
    drop(ended);
    // A start fails on an output that is not set up, and changes nothing there.
    // The next device change tries again, so another output needs no click.
    #[cfg(target_os = "windows")]
    {
        *retry_after() = Some(None);
    }
    let probe = tauri::async_runtime::spawn_blocking(LiveSession::probe)
        .await
        .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?
        .map_err(|error| CommandError::new("audio.start", error.to_string()))?;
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
    let start_app = app.clone();
    let started = tauri::async_runtime::spawn_blocking(move || start_session(&start_app, runtime))
        .await
        .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?;
    let session = match started {
        Ok(session) => session,
        Err(message) => {
            if let Ok(mut control) = state.correction.lock() {
                control.clear_session();
            }
            return Err(CommandError::new("audio.start", message));
        }
    };
    // The audio device may have settled on a rate other than the probe's;
    // have the control side rebuild bank, EQ and headroom at the live rate.
    if let Ok(mut control) = state.correction.lock() {
        control.refresh_after_start();
    }
    *state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))? = Some(session);
    *retry_after() = None;
    tray::audio_changed(&app);
    live_audio_status(state.inner())
}

#[tauri::command]
pub(crate) fn stop_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    *retry_after() = None;
    if let Some(session) = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?
        .take()
    {
        session.stop();
        #[cfg(target_os = "linux")]
        crate::linux_audio::session_ended();
        tray::audio_changed(&app);
    }
    if let Ok(mut control) = state.correction.lock() {
        control.clear_session();
    }
    live_audio_status(state.inner())
}

/// Stops a running Linux session when the app quits, so the default output
/// goes back before the process ends. The restore file covers a crash.
#[cfg(target_os = "linux")]
pub(crate) fn stop_on_exit(app: &AppHandle) {
    let state = app.state::<AppState>();
    let taken = state.live.lock().ok().and_then(|mut live| live.take());
    if let Some(session) = taken {
        session.stop();
        crate::linux_audio::session_ended();
    }
}

/// Stops a running Windows session when the app quits, releasing the lock.
#[cfg(target_os = "windows")]
pub(crate) fn stop_on_exit(app: &AppHandle) {
    crate::windows_audio::stop_on_exit(app);
}

#[tauri::command]
pub(super) async fn restart_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    if let Some(session) = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?
        .take()
    {
        session.stop();
        #[cfg(target_os = "linux")]
        crate::linux_audio::session_ended();
    }
    if let Ok(mut control) = state.correction.lock() {
        control.clear_session();
    }
    let started = start_audio(app.clone(), state).await;
    if started.is_err() {
        // The old session is gone: the windows and the tray must say so.
        tray::audio_changed(&app);
    }
    started
}

pub(crate) fn audio_status_for(state: &AppState) -> Result<AudioStatus, CommandError> {
    live_audio_status(state)
}

#[tauri::command]
pub(super) fn audio_status(state: State<'_, AppState>) -> Result<AudioStatus, CommandError> {
    audio_status_for(state.inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_that_left_the_output_in_use_starts_again() {
        let output = || Some("airpods".to_string());
        assert!(must_restart(Some(true), None, output));
        assert!(!must_restart(Some(false), None, output));
        assert!(
            !must_restart(None, None, output),
            "audio the user turned off stays off"
        );
    }

    #[test]
    fn a_failed_restart_is_tried_again_only_on_another_output() {
        let headphones = || Some("headphones".to_string());
        let speakers = || Some("speakers".to_string());
        assert!(!must_restart(None, Some(headphones()), headphones));
        assert!(must_restart(None, Some(headphones()), speakers));
        assert!(must_restart(None, Some(None), speakers));
        assert!(!must_restart(None, Some(None), || None));
    }

    #[cfg(target_os = "linux")]
    fn info(passthrough_streams: u32) -> nf_audio_linux::LiveInfo {
        nf_audio_linux::LiveInfo {
            sample_rate: 48_000.0,
            buffer_frames: 256,
            target: "alsa_output.test".to_string(),
            target_description: "Test output".to_string(),
            moved_streams: 1,
            passthrough_streams,
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn live_message_names_passthrough_bitstream_apps() {
        assert_eq!(
            live_message(&info(0)),
            "System audio is routed through Neutrafi."
        );
        assert_eq!(
            live_message(&info(1)),
            "System audio is routed through Neutrafi. One app sends a bitstream straight to the device, uncorrected."
        );
        assert_eq!(
            live_message(&info(3)),
            "System audio is routed through Neutrafi. 3 apps send a bitstream straight to the device, uncorrected."
        );
    }
}
