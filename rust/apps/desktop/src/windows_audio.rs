//! Live correction on Windows. Every output that has the effect plays its own
//! sound: the app writes the settings file of each one and holds its lock open.
//! It shows the state of the default output, from that effect's state file. When
//! the app stops, the locks close and sound passes through within about a second.
//!
//! The platform-neutral state machine, writer and file handling compile and
//! are tested on Linux; only `platform_windows` calls Windows.

pub(crate) mod model;
mod outputs;
mod platform;
#[cfg(windows)]
pub(crate) mod platform_windows;
mod session;
mod store;
mod writer;

#[cfg(test)]
mod tests;

use crate::app_state::AppState;
use crate::correction_commands::CorrectionControl;
#[cfg(windows)]
use crate::correction_commands::CorrectionRuntime;
#[cfg(windows)]
use crate::AppHandle;
#[cfg(windows)]
use model::LiveState;
#[cfg(windows)]
pub(crate) use session::WindowsLiveSession;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::Arc;
use std::sync::{Mutex, PoisonError};
#[cfg(windows)]
use tauri::{Emitter, Manager};

#[cfg(windows)]
pub(crate) use session::LiveInfo;
pub(crate) use writer::changed as sound_changed;
#[cfg(any(windows, test))]
pub(crate) use writer::Notify;

/// Measurement has asked the effect to pass sound through: keep it off even
/// while settings change, until the measurement restores processing.
static MEASUREMENT_SUSPENDED: AtomicBool = AtomicBool::new(false);

/// Pause before an output that could not be read is checked again.
#[cfg(windows)]
const RECHECK_AFTER: std::time::Duration = std::time::Duration::from_secs(2);
#[cfg(windows)]
static RECHECK_WAITS: AtomicBool = AtomicBool::new(false);

/// Makes every effect pass sound through while a measurement runs, on whatever
/// output it plays, and play again after it.
pub(crate) fn set_measurement_suspended(suspended: bool) {
    MEASUREMENT_SUSPENDED.store(suspended, Ordering::Release);
    sound_changed(None);
}

/// What the effect of `output` is to play now.
fn sound_of(state: &AppState, output: &str) -> nf_live::LiveParams {
    let mut params = state.live_params_of(output);
    params.process &= !MEASUREMENT_SUSPENDED.load(Ordering::Acquire);
    params
}

#[cfg(windows)]
/// Starts the Windows live session.
pub(crate) fn start_session(
    app: &AppHandle,
    runtime: CorrectionRuntime,
) -> Result<WindowsLiveSession, String> {
    let handle = app.clone();
    let sound = Arc::new(move |output: &str| sound_of(&handle.state::<AppState>(), output));
    WindowsLiveSession::start(sound, notify_for(app))
        .map(|session| session.count_clips(runtime.clip_blocks))
}

#[cfg(windows)]
fn notify_for(app: &AppHandle) -> Notify {
    let handle = app.clone();
    Arc::new(move || {
        let _ = handle.emit(crate::tray::AUDIO_EVENT, ());
        crate::tray::refresh(&handle);
    })
}

#[cfg(windows)]
/// The state to show when no session runs.
pub(crate) fn idle_state() -> LiveState {
    WindowsLiveSession::idle_state()
}

#[cfg(windows)]
/// Message and fields for the audio status of a Windows session.
pub(crate) fn live_message(info: &LiveInfo) -> String {
    info.state.message()
}

#[cfg(windows)]
/// Stops the session when the app quits, releasing the output's lock.
pub(crate) fn stop_on_exit(app: &AppHandle) {
    let state = app.state::<AppState>();
    let session = state.live.lock().ok().and_then(|mut live| live.take());
    if let Some(session) = session {
        session.stop();
    }
}

/// Follows the outputs, and loads the sound of the default one in `correction`.
/// Returns whether another output is the default now.
#[cfg_attr(not(windows), allow(dead_code))]
fn follow_output(
    session: &session::WindowsLiveSession,
    correction: &Mutex<CorrectionControl>,
) -> Result<bool, String> {
    let mut moved = false;
    session.refresh_output(|output| {
        let mut control = correction.lock().unwrap_or_else(PoisonError::into_inner);
        moved = control.play_on(output);
    })?;
    Ok(moved)
}

#[cfg(windows)]
/// Device event: an output came or went, or another one is the default. Format
/// changes reach the app through the DLL's state file, not through this path.
pub(crate) fn on_device_event(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(live) = state.live.lock() else {
        return;
    };
    let error = match live
        .as_ref()
        .map(|session| follow_output(session, &state.correction))
    {
        Some(Err(error)) => error,
        Some(Ok(true)) => return crate::correction_commands::announce_later(app),
        _ => return,
    };
    // No second event may come once Windows answers again, such as after its sound service starts.
    if RECHECK_WAITS.swap(true, Ordering::AcqRel) {
        return;
    }
    tracing::warn!("Could not check the output for correction: {error}");
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(RECHECK_AFTER);
        RECHECK_WAITS.store(false, Ordering::Release);
        on_device_event(&app);
    });
}
