//! Keyboard volume keys (volume up, volume down, mute) while Neutrafi runs.
//!
//! The keys are captured before the system handles them, so macOS (or
//! Windows) neither changes the volume nor shows its own display. Each press
//! goes through [`crate::volume_control`] and shows Neutrafi's OSD.
//!
//! - macOS: a CoreGraphics event tap (`media_keys/macos.m`) on its own run-loop
//!   thread. Swallowing events needs the permission in [`Permission`]; without it the
//!   tap is not installed and trust is re-checked until it is granted.
//! - Windows: a `WH_KEYBOARD_LL` hook on its own message-loop thread.
//! - Linux: unsupported.
//!
//! The tap callback only decodes, decides and sends the action over a channel;
//! a worker thread does the slow device writes.

use crate::volume_control::{self, FINE_STEP, STEP};
use crate::CommandError;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{App, AppHandle, Emitter, Manager, WindowEvent};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

/// The volume-key permission or tap status changed.
pub const MEDIA_KEYS_EVENT: &str = "media-keys://changed";

// macOS and Windows have media-key backends; Linux only compiles the unit tests.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Mute,
}

// macOS and Windows have media-key backends; Linux only compiles the unit tests.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub down: bool,
    pub repeat: bool,
}

// macOS and Windows have media-key backends; Linux only compiles the unit tests.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Step(f32),
    ToggleMute,
}

/// Decode the `data1` field of a macOS NX_SYSDEFINED (subtype 8) event.
/// Returns `None` for every other key (brightness, play/pause, backlight) so
/// those keep their native behaviour.
#[cfg(any(target_os = "macos", test))]
pub fn decode(data1: i64) -> Option<KeyEvent> {
    let key = match (data1 & 0xFFFF_0000) >> 16 {
        0 => Key::Up,   // NX_KEYTYPE_SOUND_UP
        1 => Key::Down, // NX_KEYTYPE_SOUND_DOWN
        7 => Key::Mute, // NX_KEYTYPE_MUTE
        _ => return None,
    };
    let flags = data1 & 0xFFFF;
    let down = match (flags & 0xFF00) >> 8 {
        0xA => true,
        0xB => false,
        _ => return None,
    };
    Some(KeyEvent {
        key,
        down,
        repeat: flags & 0x1 != 0,
    })
}

/// Hold and repeat state for media keys.
// macOS and Windows have media-key backends; Linux only compiles the unit tests.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Default)]
struct Keys {
    held: Option<Key>,
    held_since: Option<Instant>,
    last_action: Option<Instant>,
}

impl Keys {
    /// Returns whether to swallow the event and the action to run, if any.
    // macOS and Windows have media-key backends; Linux only compiles the unit tests.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    fn handle(&mut self, event: KeyEvent, fine: bool, now: Instant) -> (bool, Option<Action>) {
        if !event.down {
            // Swallow a release only when its press was swallowed: an
            // unbalanced key-up leaves the system HUD stuck open.
            let swallow = self.held == Some(event.key);
            if swallow {
                self.held = None;
            }
            return (swallow, None);
        }
        let new_hold = self.held != Some(event.key);
        self.held = Some(event.key);
        if event.key == Key::Mute {
            return (true, new_hold.then_some(Action::ToggleMute));
        }
        // Acceleration restarts only when the held key changes: some keyboards
        // flag the very first key-down as a repeat.
        let since = match self.held_since {
            Some(since) if !new_hold => since,
            _ => {
                self.held_since = Some(now);
                self.last_action = None;
                now
            }
        };
        let held = now.duration_since(since);
        let interval = Duration::from_millis(if held > Duration::from_millis(1200) {
            80
        } else if held > Duration::from_millis(400) {
            120
        } else {
            200
        });
        let due = !event.repeat
            || self
                .last_action
                .is_none_or(|last| now.duration_since(last) >= interval);
        if !due {
            return (true, None);
        }
        self.last_action = Some(now);
        let step = if fine { FINE_STEP } else { STEP };
        let delta = if event.key == Key::Up { step } else { -step };
        (true, Some(Action::Step(delta)))
    }
}

/// Gates the tap callback; the tap itself may outlive a toggle by a moment.
static ENABLED: AtomicBool = AtomicBool::new(false);
static KEYS: Mutex<Keys> = Mutex::new(Keys {
    held: None,
    held_since: None,
    last_action: None,
});
static ACTIONS: OnceLock<Sender<Action>> = OnceLock::new();
/// The running hook thread, if any.
static HOOK: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

/// Called from the tap thread for every volume-key event. Must stay fast.
// macOS and Windows have media-key backends; Linux only compiles the unit tests.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn dispatch(event: KeyEvent, fine: bool) -> bool {
    if !ENABLED.load(Ordering::Relaxed) {
        return false;
    }
    let (swallow, action) = KEYS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .handle(event, fine, Instant::now());
    if let (Some(action), Some(sender)) = (action, ACTIONS.get()) {
        // Fails only once the worker has stopped, so the key cannot act.
        if sender.send(action).is_err() {
            tracing::warn!("volume key worker has stopped; key ignored");
        }
    }
    swallow
}

#[cfg(windows)]
fn held_key() -> Option<Key> {
    KEYS.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .held
}

/// Alt+Shift turns a volume-key step from 2 % to 1 %, as on macOS.
#[cfg_attr(not(windows), allow(dead_code))]
fn fine_from_state(alt: i16, shift: i16) -> bool {
    const DOWN: u16 = 0x8000;
    alt as u16 & DOWN != 0 && shift as u16 & DOWN != 0
}

/// The macOS permission the keys need, under the name System Settings gives it.
/// The system call is the same; the name and the way to allow it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    /// "Accessibility", with a switch for each app.
    Accessibility,
    /// "Device Control and Data Access" (27.0 to 27.2), with the same switch.
    DeviceControl,
    /// "System & App Protection Override" (27.3), with a list and no switch.
    Override,
}

impl Permission {
    fn on(macos: Option<&str>) -> Self {
        let from = |major, minor| {
            macos.is_some_and(|version| {
                crate::host_commands::version_at_least(version, major, minor)
            })
        };
        if from(27, 3) {
            Self::Override
        } else if from(27, 0) {
            Self::DeviceControl
        } else {
            Self::Accessibility
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaKeysStatus {
    pub(crate) enabled: bool,
    /// The macOS permission to take the keys; always true on Windows; false on Linux.
    pub(crate) trusted: bool,
    pub(crate) permission: Permission,
    /// The tap or hook is installed and receiving keys.
    pub(crate) active: bool,
    pub(crate) platform: &'static str,
}

/// Whether a status change needs the tray and windows updated.
fn status_changed(previous: &MediaKeysStatus, next: &MediaKeysStatus) -> bool {
    previous.enabled != next.enabled
        || previous.trusted != next.trusted
        || previous.active != next.active
}

fn emit_status(app: &AppHandle, status: MediaKeysStatus) {
    let _ = app.emit(MEDIA_KEYS_EVENT, status);
}

fn status() -> MediaKeysStatus {
    MediaKeysStatus {
        enabled: ENABLED.load(Ordering::Relaxed),
        trusted: platform::trusted(false),
        permission: Permission::on(crate::host_commands::macos_version()),
        active: hook_running() && platform::active(),
        platform: platform::NAME,
    }
}

fn hook_running() -> bool {
    HOOK.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .is_some_and(|handle| !handle.is_finished())
}

/// Install or remove the hook to match the setting and the permission.
fn refresh() {
    let mut hook = HOOK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let want = ENABLED.load(Ordering::Relaxed) && platform::trusted(false);
    let running = hook.as_ref().is_some_and(|handle| !handle.is_finished());
    if want && !running {
        if let Some(old) = hook.take() {
            let _ = old.join();
        }
        *hook = platform::start();
    } else if !want && hook.is_some() {
        platform::stop();
        if let Some(old) = hook.take() {
            let _ = old.join();
        }
        *KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Keys::default();
    }
}

/// Start the worker, apply the saved setting and keep re-checking trust.
pub fn install(app: &App) {
    let (sender, receiver) = mpsc::channel::<Action>();
    if ACTIONS.set(sender).is_err() {
        return;
    }
    let handle = app.handle().clone();
    std::thread::Builder::new()
        .name("neutrafi-volume-keys".into())
        .spawn(move || {
            for action in receiver {
                let result = match action {
                    Action::Step(delta) => volume_control::apply_step(&handle, delta),
                    Action::ToggleMute => volume_control::apply_toggle_mute(&handle),
                };
                match result {
                    Ok(_) => crate::osd::poke(),
                    Err(error) => {
                        tracing::warn!("volume key action failed: {}", error.message);
                        crate::osd::notify_error(&handle, &error.message);
                    }
                }
            }
        })
        .expect("spawn volume key worker");

    if !platform::SUPPORTED {
        return;
    }
    let enabled = crate::config::manager(app.handle())
        .config()
        .volume_keys
        .enabled;
    // Never ask here: the windows explain first, then call `media_keys_request_trust`.
    ENABLED.store(enabled, Ordering::Relaxed);
    refresh();

    // Trust granted in System Settings takes effect without a restart.
    if let Some(window) = app.get_webview_window("main") {
        window.on_window_event(|event| {
            if let WindowEvent::Focused(true) = event {
                refresh();
            }
        });
    }
    let tray_app = app.handle().clone();
    std::thread::Builder::new()
        .name("neutrafi-volume-keys-trust".into())
        .spawn(move || {
            let mut last = status();
            loop {
                std::thread::sleep(Duration::from_secs(3));
                if ENABLED.load(Ordering::Relaxed) {
                    refresh();
                }
                // The tray's Allow Volume Keys item and every volume-keys user follow the tap.
                let current = status();
                if status_changed(&last, &current) {
                    last = current;
                    crate::tray::refresh(&tray_app);
                    emit_status(&tray_app, current);
                }
            }
        })
        .expect("spawn volume key trust check");
}

/// Apply a saved or hand-edited volume-key setting to the live tap/hook.
pub(crate) fn apply_config(app: &AppHandle, enabled: bool) {
    if !platform::SUPPORTED {
        return;
    }
    ENABLED.store(enabled, Ordering::Relaxed);
    refresh();
    emit_status(app, status());
    crate::tray::refresh(app);
}

#[tauri::command]
pub fn media_keys_status() -> MediaKeysStatus {
    status()
}

/// Ask macOS for the permission. `clear` first: an entry from an earlier build
/// stays in the list and does not count. Asking puts Neutrafi in the list
/// `open` then shows.
fn ask_for_trust<E>(
    trusted: impl Fn(bool) -> bool,
    clear: impl FnOnce(),
    open: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    if trusted(false) {
        return Ok(());
    }
    clear();
    trusted(true);
    open()
}

/// Every "Allow" button for the volume keys. The window has explained the
/// permission and its steps before it calls this.
#[tauri::command]
pub async fn media_keys_request_trust(app: AppHandle) -> Result<MediaKeysStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        ask_for_trust(
            platform::trusted,
            || platform::clear_trust(&app.config().identifier),
            || crate::host_commands::host_open_system_settings("accessibility".to_string()),
        )?;
        refresh();
        Ok(status())
    })
    .await
    .map_err(|error| CommandError::internal(format!("volume key worker failed: {error}")))?
}

#[tauri::command]
pub async fn media_keys_set_enabled(
    app: AppHandle,
    enabled: bool,
) -> Result<MediaKeysStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = crate::config::manager(&app);
        let mut volume_keys = manager.config().volume_keys;
        volume_keys.enabled = enabled;
        crate::config::save_section(&app, "volume_keys", &volume_keys)?;
        refresh();
        let current = status();
        emit_status(&app, current);
        Ok(current)
    })
    .await
    .map_err(|error| CommandError::internal(format!("volume key worker failed: {error}")))?
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    pub const NAME: &str = "linux";
    pub const SUPPORTED: bool = false;

    pub fn trusted(_prompt: bool) -> bool {
        false
    }

    pub fn clear_trust(_identifier: &str) {}

    pub fn active() -> bool {
        false
    }

    pub fn start() -> Option<std::thread::JoinHandle<()>> {
        None
    }

    pub fn stop() {}
}

#[cfg(test)]
mod tests;
