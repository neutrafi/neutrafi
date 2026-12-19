//! Close hides the main window to the tray. The first Close first explains
//! that, once: the UI shows the notice, and the window hides when the person
//! accepts it, or after a short wait when the UI never answers.

use super::{device_commands, AppHandle, Emitter, Manager, Window, MAIN_WINDOW};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Event the main window shows the tray notice on.
pub const CLOSE_NOTICE_EVENT: &str = "window://close-notice";

/// How long the UI has to say it showed the notice before the window hides anyway.
const NOTICE_REPLY: Duration = Duration::from_secs(3);

/// The notice is on its way to the UI and no reply has come yet.
static NOTICE_PENDING: AtomicBool = AtomicBool::new(false);

/// What a Close does: hide now, or ask the UI to explain the tray first.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum CloseAction {
    Hide,
    Ask,
}

pub(super) fn close_action(notice_shown: bool) -> CloseAction {
    if notice_shown {
        CloseAction::Hide
    } else {
        CloseAction::Ask
    }
}

/// Take the pending flag: true when no reply came and the window must hide.
pub(super) fn fallback_hides(pending: &AtomicBool) -> bool {
    pending.swap(false, Ordering::SeqCst)
}

/// Hide the main window for a Close, asking the UI first while the notice is unseen.
pub(super) fn close_to_tray(app: &AppHandle, window: &Window) {
    if close_action(device_commands::tray_close_notice_shown(app)) == CloseAction::Hide {
        let _ = window.hide();
        return;
    }
    NOTICE_PENDING.store(true, Ordering::SeqCst);
    if window.emit(CLOSE_NOTICE_EVENT, ()).is_err() {
        NOTICE_PENDING.store(false, Ordering::SeqCst);
        let _ = window.hide();
        return;
    }
    let window = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(NOTICE_REPLY);
        if fallback_hides(&NOTICE_PENDING) {
            let _ = window.hide();
        }
    });
}

/// The UI has the notice on screen: the window stays up until the person answers.
#[tauri::command]
pub fn tray_close_notice_seen() {
    NOTICE_PENDING.store(false, Ordering::SeqCst);
}

/// The person accepted the notice: remember it and hide the window.
#[tauri::command]
pub fn tray_close_notice_accept(app: AppHandle) {
    NOTICE_PENDING.store(false, Ordering::SeqCst);
    if let Err(error) = device_commands::save_tray_close_notice_shown(&app) {
        tracing::warn!("could not save the tray notice: {}", error.message);
    }
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.hide();
    }
}

#[cfg(test)]
mod tests;
