#[cfg(any(target_os = "macos", target_os = "linux"))]
use super::Manager;
use super::{AppHandle, AppState, AudioStatus, CommandError, State};
#[cfg(target_os = "macos")]
use crate::app_state::LiveEqProcessor;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::app_state::LiveSession;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::eq_commands::current_settings;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::tray;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::{Mutex, MutexGuard, PoisonError};

/// One start at a time. Turning Correction on while Neutrafi is out of the
/// audio path starts audio twice: from the switch and from `bit_perfect`. The
/// slower start would fail and detach the running session from its controls.
#[cfg(any(target_os = "macos", target_os = "linux"))]
static STARTING: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// The output an automatic restart failed on. The outer `Option` is empty
/// when nothing waits for a retry; the inner one when no output was in use.
#[cfg(any(target_os = "macos", target_os = "linux"))]
static RETRY_AFTER: Mutex<Option<Option<String>>> = Mutex::new(None);

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn retry_after() -> MutexGuard<'static, Option<Option<String>>> {
    RETRY_AFTER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the live session must start again to serve the output in use.
/// `stale` is empty when no session exists.
#[cfg(any(target_os = "macos", target_os = "linux"))]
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

/// True when the session no longer plays on the output in use. The Linux
/// engine follows the output itself and only ends when PipeWire goes away.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn is_stale(session: &LiveSession) -> bool {
    #[cfg(target_os = "macos")]
    let changed = session.output_changed();
    #[cfg(not(target_os = "macos"))]
    let changed = false;
    changed || !session.is_running()
}

/// Keep live audio on the output in use. The device watcher calls this on its
/// own thread after every device change.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn follow_output(app: &AppHandle) {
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

/// Plain reason where live system audio cannot run. The UI has the same text.
#[cfg_attr(any(target_os = "macos", target_os = "linux"), allow(dead_code))]
const LIVE_CORRECTION_UNAVAILABLE: &str =
    "Live correction needs macOS 14.2 or newer, or PipeWire on Linux.";

/// True while the live system-audio tap runs. Software volume reaches the output only then.
pub(crate) fn live_tap_running(state: &AppState) -> bool {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        state
            .live
            .lock()
            .ok()
            .and_then(|live| live.as_ref().map(|session| session.is_running()))
            .unwrap_or(false)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = state;
        false
    }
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

/// The status message for a live session. Linux names any bitstream that
/// bypasses the correction, because it is not corrected.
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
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
            Ok(AudioStatus {
                running: session.is_running(),
                sample_rate: info.sample_rate,
                buffer_frames: info.buffer_frames,
                latency_samples,
                latency_ms,
                message: live_message(&info),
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
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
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
            if live.as_ref().is_some_and(LiveSession::is_running) {
                drop(live);
                return live_audio_status(state.inner());
            }
            live.take()
        };
        // A session that ended by itself, such as after a PipeWire restart,
        // still holds the engine.
        drop(ended);
        let settings = current_settings(&state)?;
        if let Ok(mut control) = state.correction.lock() {
            control.set_eq(settings);
        }
        let probe = tauri::async_runtime::spawn_blocking(LiveSession::probe)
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
        let start_app = app.clone();
        let started =
            tauri::async_runtime::spawn_blocking(move || start_session(&start_app, runtime))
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
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            LIVE_CORRECTION_UNAVAILABLE,
        ))
    }
}

#[tauri::command]
pub(crate) fn stop_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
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
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            LIVE_CORRECTION_UNAVAILABLE,
        ))
    }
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

#[tauri::command]
pub(super) async fn restart_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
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
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (app, state);
        Err(CommandError::new(
            "audio.unsupported",
            LIVE_CORRECTION_UNAVAILABLE,
        ))
    }
}

pub(crate) fn audio_status_for(state: &AppState) -> Result<AudioStatus, CommandError> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        live_audio_status(state)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = state;
        Ok(AudioStatus {
            running: false,
            sample_rate: 0.0,
            buffer_frames: 0,
            latency_samples: 0,
            latency_ms: 0.0,
            message: LIVE_CORRECTION_UNAVAILABLE.to_string(),
            correction_faulted: false,
            stepped_aside: false,
        })
    }
}

#[tauri::command]
pub(super) fn audio_status(state: State<'_, AppState>) -> Result<AudioStatus, CommandError> {
    audio_status_for(state.inner())
}

#[cfg(all(test, target_os = "linux"))]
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
