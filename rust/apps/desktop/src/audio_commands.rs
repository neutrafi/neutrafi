use super::{AppHandle, AppState, AudioStatus, CommandError, Manager, State};
#[cfg(target_os = "macos")]
use crate::app_state::LiveEqProcessor;
use crate::app_state::LiveSession;
use crate::correction_commands::default_output;
use crate::tray;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The output an automatic restart failed on. The outer `Option` is empty
/// when nothing waits for a retry; the inner one when no output was in use.
static RETRY_AFTER: Mutex<Option<Option<String>>> = Mutex::new(None);

fn retry_after() -> MutexGuard<'static, Option<Option<String>>> {
    RETRY_AFTER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the last start failed, for a window that opens later.
static START_ERROR: Mutex<Option<String>> = Mutex::new(None);

fn start_error() -> MutexGuard<'static, Option<String>> {
    START_ERROR.lock().unwrap_or_else(PoisonError::into_inner)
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
    if stale.is_none() && !needs_audio(app) {
        return;
    }
    let waiting = retry_after().clone();
    if !must_restart(stale, waiting, default_output) {
        return;
    }
    tracing::info!("The output in use changed. Starting system audio on it.");
    start_unasked(app);
}

/// Start audio on the output in use without a click. Blocking. A failure stays
/// in the status and waits for another output.
fn start_unasked(app: &AppHandle) {
    let started = tauri::async_runtime::block_on(restart_audio(app.clone(), app.state()));
    try_later(app, started);
}

/// Start audio again after a test sound, unless it runs. Blocking.
pub(crate) fn start_after_a_sound(app: &AppHandle) {
    let started = tauri::async_runtime::block_on(start_audio(app.clone(), app.state()));
    try_later(app, started);
}

/// Try a start that failed again when its reason may be gone.
fn try_later(app: &AppHandle, started: Result<AudioStatus, CommandError>) {
    let Err(error) = started else {
        return;
    };
    if error.code == STEPPED_ASIDE {
        crate::bit_perfect::start_later(app);
        return;
    }
    tracing::warn!("Could not start system audio: {}", error.message);
    *retry_after() = Some(default_output());
}

/// The main switch.
pub(crate) fn switch_is_on(state: &AppState) -> bool {
    state
        .correction
        .lock()
        .is_ok_and(|control| control.is_enabled())
}

/// Whether the sound needs Neutrafi: the main switch is on, or an output is
/// used with a route that only Neutrafi can play. Blocking.
fn needs_audio(app: &AppHandle) -> bool {
    switch_is_on(&app.state::<AppState>()) || crate::correction_commands::route_needs_audio(app)
}

fn starts_by_itself(explained: bool, needed: bool, running: bool) -> bool {
    explained && needed && !running
}

/// Start live audio unless it runs, if the sound needs it. Does nothing where
/// live correction is not available, and nothing before first launch explained
/// why macOS asks about system audio (`audio_explained`). Blocking.
fn start_if_needed(app: &AppHandle) {
    // Not `live_tap_running`: a Windows session also plays on other outputs while
    // the default one has no effect, and a start would interrupt them.
    let running = app
        .state::<AppState>()
        .live
        .lock()
        .is_ok_and(|live| live.as_ref().is_some_and(|session| !has_ended(session)));
    let start = starts_by_itself(
        crate::device_commands::system_audio_explained(app),
        needs_audio(app),
        running,
    );
    if start && crate::host_commands::live_correction_supported() {
        start_unasked(app);
    }
}

/// Start live audio when the app starts. Call it once in setup, after the main
/// switch has its saved position.
pub(crate) fn start_at_launch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::device_commands::load_routes(&app);
        start_if_needed(&app);
    });
}

/// The user chose how an output is used. Live audio may be stopped, and a route
/// that only Neutrafi can play is not heard without it.
pub(crate) fn start_for_route(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if crate::correction_commands::route_needs_audio(&app) {
            start_if_needed(&app);
        }
    });
}

/// First launch explained why the system may ask about system audio, so audio
/// starts now if the main switch is on, and by itself from the next launch on.
#[tauri::command]
pub(crate) fn audio_explained(app: AppHandle) -> Result<(), CommandError> {
    if !crate::device_commands::system_audio_explained(&app) {
        crate::device_commands::save_system_audio_explained(&app)?;
        start_at_launch(&app);
    }
    Ok(())
}

/// True while the live system-audio path runs, for the output in use or for a
/// group. Software volume reaches the output only then (not on Windows, where
/// the device keeps its own volume).
pub(crate) fn live_tap_running(state: &AppState) -> bool {
    crate::device_commands::running_group_id().is_some() || session_running(state)
}

fn session_running(state: &AppState) -> bool {
    state
        .live
        .lock()
        .ok()
        .and_then(|live| live.as_ref().map(|session| session.is_running()))
        .unwrap_or(false)
}

/// Starts the macOS tap session around the live chain.
#[cfg(target_os = "macos")]
fn start_session(
    _app: &AppHandle,
    runtime: crate::correction_commands::CorrectionRuntime,
) -> Result<LiveSession, String> {
    nf_audio_macos::MacAudioSession::start(Box::new(LiveEqProcessor::new(runtime)))
        .map_err(|error| format!("{error}"))
}

/// Starts the Linux session with the restore file, the device's volume and
/// the sink's volume callback.
#[cfg(target_os = "linux")]
fn start_session(
    app: &AppHandle,
    runtime: crate::correction_commands::CorrectionRuntime,
) -> Result<LiveSession, String> {
    crate::linux_audio::start_session(app, runtime)
}

/// Starts the Windows session: settings file, lock and state watcher.
#[cfg(target_os = "windows")]
fn start_session(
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
        1 => format!("{base} One app sends a bitstream straight to the device, unchanged."),
        count => {
            format!("{base} {count} apps send a bitstream straight to the device, unchanged.")
        }
    }
}

/// The status message for a Windows session.
#[cfg(target_os = "windows")]
fn live_message(info: &crate::windows_audio::LiveInfo) -> String {
    crate::windows_audio::live_message(info)
}

pub(super) fn live_audio_status(state: &AppState) -> Result<AudioStatus, CommandError> {
    let (correction_latency_samples, switch_on) = state
        .correction
        .lock()
        .map(|control| (control.latency_samples(), control.is_enabled()))
        .unwrap_or((0, false));
    let starting = crate::audio_start::message();
    let live = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?;
    let latency_of = |sample_rate: f64| {
        let samples = nf_live::chain_latency_samples(sample_rate, correction_latency_samples);
        let ms = if sample_rate > 0.0 {
            samples as f32 / sample_rate as f32 * 1_000.0
        } else {
            0.0
        };
        (samples, ms)
    };
    // A group has an engine of its own and takes the place of the live session.
    #[cfg(target_os = "macos")]
    if let Some((info, correction_faulted)) = crate::device_commands::group_sound() {
        let (latency_samples, latency_ms) = latency_of(info.sample_rate);
        return Ok(AudioStatus {
            running: true,
            sample_rate: info.sample_rate,
            buffer_frames: info.buffer_frames,
            latency_samples,
            latency_ms,
            message: "An output group plays through Neutrafi.".to_string(),
            correction_faulted,
            ..AudioStatus::default()
        });
    }
    match live.as_ref() {
        Some(session) => {
            let info = session.info();
            let (latency_samples, latency_ms) = latency_of(info.sample_rate);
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
                starting: false,
                measuring: false,
                start_error: None,
            })
        }
        None => {
            let failed = start_error().clone().filter(|_| switch_on);
            let measuring = crate::audio_start::test_sound_plays();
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
                    message: starting.map_or_else(|| idle.message(), str::to_string),
                    correction_faulted: false,
                    stepped_aside: crate::bit_perfect::stepped_aside(),
                    effect_state: Some(idle.code().to_string()),
                    setup_output_id: id,
                    setup_output_name: name,
                    starting: starting.is_some(),
                    measuring,
                    start_error: failed,
                })
            }
            #[cfg(not(target_os = "windows"))]
            Ok(AudioStatus {
                running: false,
                sample_rate: 0.0,
                buffer_frames: 0,
                latency_samples: 0,
                latency_ms: 0.0,
                message: starting
                    .unwrap_or(if measuring {
                        crate::audio_start::MEASUREMENT_RUNS
                    } else {
                        crate::audio_start::NOT_RUNNING
                    })
                    .to_string(),
                correction_faulted: false,
                stepped_aside: crate::bit_perfect::stepped_aside(),
                effect_state: None,
                setup_output_id: None,
                setup_output_name: None,
                starting: starting.is_some(),
                measuring,
                start_error: failed,
            })
        }
    }
}

async fn start_live(
    app: &AppHandle,
    state: &State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    let _one_at_a_time = crate::audio_start::one_at_a_time().lock().await;
    if crate::device_commands::running_group_id().is_some() {
        return live_audio_status(state.inner());
    }
    if crate::bit_perfect::blocks_start(app).await {
        return Err(CommandError::new(
            STEPPED_ASIDE,
            "Neutrafi is out of the audio path while it is off. Turn Neutrafi on to start system audio.",
        ));
    }
    let ended = {
        let mut live = state
            .live
            .lock()
            .map_err(|_| CommandError::internal("live audio lock poisoned"))?;
        if live.as_ref().is_some_and(|session| !has_ended(session)) {
            drop(live);
            return status_after_start(state.inner());
        }
        live.take()
    };
    // A session that ended by itself still holds the engine.
    drop(ended);
    crate::audio_start::refuse_in_a_measurement()?;
    // A start fails on an output that is not set up, and changes nothing there.
    // The next device change tries again, so another output needs no click.
    #[cfg(target_os = "windows")]
    {
        *retry_after() = Some(None);
    }
    let (probe, output) =
        tauri::async_runtime::spawn_blocking(|| (LiveSession::probe(), default_output()))
            .await
            .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?;
    let probe = probe.map_err(|error| CommandError::new("audio.start", error.to_string()))?;
    let sample_rate = probe.sample_rate.round() as u32;
    let runtime = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        // Before the first block: the old output's sound must not play here.
        if output.is_some_and(|output| control.play_on(&output)) {
            crate::correction_commands::announce_later(app);
        }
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
    let started = tauri::async_runtime::spawn_blocking(move || {
        let _starting = crate::audio_start::begin(&start_app);
        start_session(&start_app, runtime)
    })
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
    tray::audio_changed(app);
    status_after_start(state.inner())
}

/// The status after a start. On Windows the session runs for every output that
/// has the effect; when the output in use has none, the start did not do what
/// the user asked for, and the error says so.
fn status_after_start(state: &AppState) -> Result<AudioStatus, CommandError> {
    let status = live_audio_status(state)?;
    if status.setup_output_id.is_some() {
        return Err(CommandError::new("audio.start", status.message));
    }
    Ok(status)
}

/// The error code while Neutrafi keeps out of the audio path on purpose.
const STEPPED_ASIDE: &str = "audio.stepped_aside";

/// Keep why a start failed. Staying out of the audio path is no failure, and
/// neither is waiting for the end of a measurement.
fn remember_failure(error: Option<&CommandError>) {
    *start_error() = error
        .filter(|error| {
            ![STEPPED_ASIDE, crate::audio_start::MEASURING].contains(&error.code.as_str())
        })
        .map(|error| error.message.clone());
}

/// Start live audio, and keep the reason when it fails.
#[tauri::command]
pub(crate) async fn start_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    let started = start_live(&app, &state).await;
    remember_failure(started.as_ref().err());
    if started.is_err() {
        tray::audio_changed(&app);
    } else if !crate::device_commands::system_audio_explained(&app) {
        // Audio runs, so there is nothing left that macOS could ask.
        if let Err(error) = crate::device_commands::save_system_audio_explained(&app) {
            tracing::warn!("could not save that audio ran: {}", error.message);
        }
    }
    started
}

#[tauri::command]
pub(crate) fn stop_audio(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AudioStatus, CommandError> {
    *retry_after() = None;
    remember_failure(None);
    crate::audio_start::stopped();
    #[cfg(target_os = "macos")]
    crate::device_commands::stop_group(&app);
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
    #[cfg(target_os = "macos")]
    {
        let group_app = app.clone();
        let restarted = tauri::async_runtime::spawn_blocking(move || {
            crate::device_commands::restart_group(&group_app)
        })
        .await
        .map_err(|error| CommandError::internal(format!("audio worker failed: {error}")))?;
        if let Some(restarted) = restarted {
            return restarted.and_then(|()| live_audio_status(state.inner()));
        }
    }
    let session = state
        .live
        .lock()
        .map_err(|_| CommandError::internal("live audio lock poisoned"))?
        .take();
    if let Some(session) = session {
        session.stop();
        #[cfg(target_os = "linux")]
        crate::linux_audio::session_ended();
    }
    if let Ok(mut control) = state.correction.lock() {
        control.clear_session();
    }
    start_audio(app, state).await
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
    fn audio_starts_by_itself_only_when_explained_and_needed() {
        assert!(starts_by_itself(true, true, false));
        assert!(!starts_by_itself(false, true, false), "macOS would ask");
        assert!(!starts_by_itself(true, false, false));
        assert!(!starts_by_itself(true, true, true));
    }

    #[test]
    fn the_status_says_why_the_last_start_failed_while_the_switch_is_on() {
        let state = AppState::default();
        let set_switch = |on: bool| {
            let mut control = state.correction.lock().unwrap();
            let mut settings = control.snapshot().settings;
            settings.enabled = on;
            control.set_settings(settings).unwrap();
        };
        let error = || live_audio_status(&state).unwrap().start_error;
        set_switch(true);
        remember_failure(Some(&CommandError::new("audio.start", "No output.")));
        assert_eq!(error().as_deref(), Some("No output."));
        set_switch(false);
        assert_eq!(error(), None, "nothing is wrong with a switch that is off");
        set_switch(true);
        remember_failure(Some(&CommandError::new(STEPPED_ASIDE, "Out of the path.")));
        assert_eq!(error(), None);
        remember_failure(Some(&CommandError::new("audio.start", "No output.")));
        remember_failure(None);
        assert_eq!(error(), None);
    }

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
            "System audio is routed through Neutrafi. One app sends a bitstream straight to the device, unchanged."
        );
        assert_eq!(
            live_message(&info(3)),
            "System audio is routed through Neutrafi. 3 apps send a bitstream straight to the device, unchanged."
        );
    }
}
