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
#[cfg(windows)]
use tauri::{Emitter, Listener, Manager};

#[cfg(windows)]
pub(crate) use session::LiveInfo;
#[cfg(any(windows, test))]
pub(crate) use writer::Notify;

/// Measurement has asked the effect to pass sound through: keep it off even
/// while settings change, until the measurement restores processing.
static MEASUREMENT_SUSPENDED: AtomicBool = AtomicBool::new(false);

/// Marks measurement suspension on or off. Set before the measurement
/// publishes `process: false`; cleared before restore republishes.
pub(crate) fn set_measurement_suspended(suspended: bool) {
    MEASUREMENT_SUSPENDED.store(suspended, Ordering::Release);
}

/// Hands changed correction settings to the writer thread. Called from
/// `CorrectionControl` while its lock is held, so this only sends a message.
pub(crate) fn publish_live(mut params: nf_live::LiveParams) {
    if MEASUREMENT_SUSPENDED.load(Ordering::Acquire) {
        params.process = false;
    }
    writer::publish_live(params);
}

#[cfg(windows)]
/// Starts the Windows live session for the current default output.
pub(crate) fn start_session(
    app: &AppHandle,
    _runtime: CorrectionRuntime,
) -> Result<WindowsLiveSession, String> {
    let state = app.state::<crate::AppState>();
    let params = state.live_params();
    let notify = notify_for(app);
    WindowsLiveSession::start(params, notify)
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

#[cfg(windows)]
/// Device event: if the default output changed, move settings and lock to the
/// new output and let the old one go. Format changes reach the app through
/// the DLL's state file, not through this path.
pub(crate) fn on_device_event(app: &AppHandle) {
    let state = app.state::<crate::AppState>();
    let params = state.live_params();
    let Ok(live) = state.live.lock() else {
        return;
    };
    if let Some(session) = live.as_ref() {
        session.refresh_output(params);
    }
}

#[cfg(windows)]
/// Watches the existing device events for output changes while Windows runs.
pub(crate) fn install(app: &AppHandle) {
    let handle = app.clone();
    app.listen_any(crate::device_commands::DEVICE_EVENT, move |_| {
        on_device_event(&handle);
    });
}
