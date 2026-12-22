//! Live correction on Windows: the app writes each output's settings file,
//! holds its lock open and follows the effect's state file. The DLL corrects
//! the default render output; when the app stops, the lock closes and sound
//! passes through within about a second.
//!
//! The platform-neutral state machine, writer and file handling compile and
//! are tested on Linux; only `platform_windows` calls Windows.

pub(crate) mod model;
mod platform;
#[cfg(windows)]
pub(crate) mod platform_windows;
mod session;
mod store;
mod writer;

#[cfg(test)]
mod tests;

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

/// Marks measurement suspension on or off. Set before the measurement
/// publishes `process: false`; cleared before restore republishes.
pub(crate) fn set_measurement_suspended(suspended: bool) {
    MEASUREMENT_SUSPENDED.store(suspended, Ordering::Release);
}

/// Hands changed correction settings to the writer thread. Called from
/// `CorrectionControl` while its lock is held, so this only sends a message.
pub(crate) fn publish_live(params: nf_live::LiveParams) {
    writer::publish_live(unless_measuring(params));
}

/// Turns processing off in `params` while a measurement runs.
fn unless_measuring(mut params: nf_live::LiveParams) -> nf_live::LiveParams {
    params.process &= !MEASUREMENT_SUSPENDED.load(Ordering::Acquire);
    params
}

/// Publishes the settings as they are now. The correction lock stays held until
/// they are sent, so they cannot overtake or undo a change made meanwhile.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn publish_current(correction: &Mutex<CorrectionControl>) {
    let control = correction.lock().unwrap_or_else(PoisonError::into_inner);
    publish_live(control.live_params());
}

#[cfg(windows)]
/// Starts the Windows live session for the current default output.
pub(crate) fn start_session(
    app: &AppHandle,
    runtime: CorrectionRuntime,
) -> Result<WindowsLiveSession, String> {
    let state = app.state::<crate::AppState>();
    let params = unless_measuring(
        state
            .correction
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .live_params(),
    );
    let notify = notify_for(app);
    WindowsLiveSession::start(params, notify)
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
    let state = app.state::<crate::AppState>();
    let session = state.live.lock().ok().and_then(|mut live| live.take());
    if let Some(session) = session {
        session.stop();
    }
}

/// Follows the default output with the sound that `correction` has for it.
/// Returns whether another output plays now. A change made while the output
/// moves finds no writer, so the newest settings go out again.
#[cfg_attr(not(windows), allow(dead_code))]
fn follow_output(
    session: &session::WindowsLiveSession,
    correction: &Mutex<CorrectionControl>,
) -> Result<bool, String> {
    let mut moved = false;
    let followed = session.refresh_output(|output| {
        let mut control = correction.lock().unwrap_or_else(PoisonError::into_inner);
        moved = control.play_on(output);
        unless_measuring(control.live_params())
    });
    publish_current(correction);
    followed.map(|()| moved)
}

#[cfg(windows)]
/// Device event: if the default output changed, move settings and lock to the
/// new output and let the old one go. Format changes reach the app through
/// the DLL's state file, not through this path.
pub(crate) fn on_device_event(app: &AppHandle) {
    let state = app.state::<crate::AppState>();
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
