//! Keyboard volume keys (volume up, volume down, mute) while Neutrafi runs.
//!
//! There are two ways, see [`Mode`]. Listening is the default on macOS: the
//! system handles every key first, and Neutrafi acts only for an output that
//! has no volume of its own. Taking over captures the keys before the system
//! handles them, so it neither changes the volume nor shows its own display.
//! An action goes through [`crate::volume_control`] and shows Neutrafi's OSD.
//!
//! - macOS: a CoreGraphics event tap (`media_keys/macos.m`) on its own run-loop
//!   thread. Each way needs its own [`Permission`]; without one the tap is not
//!   installed and the permission is checked again until it is granted.
//! - Windows: a `WH_KEYBOARD_LL` hook on its own message-loop thread. It always
//!   takes over.
//! - Linux: unsupported.
//!
//! The tap callback only decodes, decides and sends the action over a channel;
//! a worker thread does the slow device writes.

use crate::config::VolumeKeysConfig;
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

/// How Neutrafi gets the volume keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The system handles the keys too, so Neutrafi leaves an output that has
    /// its own volume to it.
    Listen,
    /// The system never sees the keys.
    TakeOver,
}

/// What the system lets Neutrafi do with the keys.
#[derive(Clone, Copy, Debug)]
struct Access {
    listen: bool,
    take_over: bool,
}

impl Access {
    fn now() -> Self {
        let take_over = platform::may_take_over(false);
        Self {
            // Who may take the keys may also hear them.
            listen: take_over || platform::may_listen(false),
            take_over,
        }
    }

    /// The way to run now. Without the permission to take over, listening still
    /// helps the outputs that have no volume of their own.
    fn mode(self, enabled: bool, take_over: bool) -> Option<Mode> {
        if !enabled {
            None
        } else if take_over && self.take_over {
            Some(Mode::TakeOver)
        } else {
            self.listen.then_some(Mode::Listen)
        }
    }
}

/// Gates the tap callback; the tap itself may outlive a toggle by a moment.
static ENABLED: AtomicBool = AtomicBool::new(false);
/// The setting. Always on where the keys can only be taken over.
static TAKE_OVER: AtomicBool = AtomicBool::new(false);
/// The running hook only listens.
static LISTENING: AtomicBool = AtomicBool::new(false);
static KEYS: Mutex<Keys> = Mutex::new(Keys {
    held: None,
    held_since: None,
    last_action: None,
});
static ACTIONS: OnceLock<Sender<Action>> = OnceLock::new();
/// The running hook thread, if any, and its way.
static HOOK: Mutex<Option<(Mode, std::thread::JoinHandle<()>)>> = Mutex::new(None);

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
    swallow && !LISTENING.load(Ordering::Relaxed)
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
/// Taking over needs the last three: the system call is the same; the name and
/// the way to allow it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    /// "Input Monitoring", with a switch for each app. Enough to listen.
    InputMonitoring,
    /// "Accessibility", with a switch for each app.
    Accessibility,
    /// "Device Control and Data Access" (27.0 to 27.2), with the same switch.
    DeviceControl,
    /// "System & App Protection Override" (27.3), with a list and no switch.
    Override,
}

impl Permission {
    fn on(macos: Option<&str>, take_over: bool) -> Self {
        if !take_over {
            return Self::InputMonitoring;
        }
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
    /// Neutrafi takes the keys from macOS instead of listening to them.
    pub(crate) take_over: bool,
    /// macOS granted `permission`; always true on Windows; false on Linux.
    pub(crate) trusted: bool,
    pub(crate) permission: Permission,
    /// The tap or hook is installed and receiving keys.
    pub(crate) active: bool,
    pub(crate) platform: &'static str,
}

/// Whether a status change needs the tray and windows updated.
fn status_changed(previous: &MediaKeysStatus, next: &MediaKeysStatus) -> bool {
    previous.enabled != next.enabled
        || previous.take_over != next.take_over
        || previous.trusted != next.trusted
        || previous.active != next.active
}

fn emit_status(app: &AppHandle, status: MediaKeysStatus) {
    let _ = app.emit(MEDIA_KEYS_EVENT, status);
}

fn status() -> MediaKeysStatus {
    let take_over = TAKE_OVER.load(Ordering::Relaxed);
    let access = Access::now();
    MediaKeysStatus {
        enabled: ENABLED.load(Ordering::Relaxed),
        take_over,
        trusted: if take_over {
            access.take_over
        } else {
            access.listen
        },
        permission: Permission::on(crate::host_commands::macos_version(), take_over),
        active: hook_running() && platform::active(),
        platform: platform::NAME,
    }
}

fn hook_running() -> bool {
    HOOK.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .is_some_and(|(_, handle)| !handle.is_finished())
}

/// Install or remove the hook to match the setting and the permission.
fn refresh() {
    let mut hook = HOOK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let want = Access::now().mode(
        ENABLED.load(Ordering::Relaxed),
        TAKE_OVER.load(Ordering::Relaxed),
    );
    let running = hook
        .as_ref()
        .filter(|(_, handle)| !handle.is_finished())
        .map(|(mode, _)| *mode);
    if want == running {
        return;
    }
    if let Some((_, old)) = hook.take() {
        platform::stop();
        let _ = old.join();
        *KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Keys::default();
    }
    if let Some(mode) = want {
        LISTENING.store(mode == Mode::Listen, Ordering::Relaxed);
        *hook = platform::start(mode).map(|handle| (mode, handle));
    }
}

fn use_settings(settings: &VolumeKeysConfig) {
    ENABLED.store(settings.enabled, Ordering::Relaxed);
    TAKE_OVER.store(
        settings.take_over || !cfg!(target_os = "macos"),
        Ordering::Relaxed,
    );
    refresh();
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
                // The system changes this output itself.
                if LISTENING.load(Ordering::Relaxed)
                    && volume_control::output_has_its_own(&handle, action == Action::ToggleMute)
                {
                    continue;
                }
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
    // Never ask here: the windows explain first, then call `media_keys_request_trust`.
    use_settings(&crate::config::manager(app.handle()).config().volume_keys);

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
pub(crate) fn apply_config(app: &AppHandle, settings: &VolumeKeysConfig) {
    if !platform::SUPPORTED {
        return;
    }
    use_settings(settings);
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

/// macOS tells a running app only at its next start that it may listen now. So a
/// second press on Allow can come after the user switched Neutrafi on, and it
/// must not remove that entry.
static ASKED_TO_LISTEN: AtomicBool = AtomicBool::new(false);

/// Every "Allow" button for the volume keys. The window has explained the
/// permission and its steps before it calls this.
#[tauri::command]
pub async fn media_keys_request_trust(app: AppHandle) -> Result<MediaKeysStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let identifier = &app.config().identifier;
        let open = |pane: &str| crate::host_commands::host_open_system_settings(pane.to_string());
        if TAKE_OVER.load(Ordering::Relaxed) {
            ask_for_trust(
                platform::may_take_over,
                || platform::clear("Accessibility", identifier),
                || open("accessibility"),
            )?;
        } else {
            ask_for_trust(
                platform::may_listen,
                || {
                    if !ASKED_TO_LISTEN.swap(true, Ordering::Relaxed) {
                        platform::clear("ListenEvent", identifier);
                    }
                },
                || open("inputMonitoring"),
            )?;
        }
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
    save(app, move |settings| settings.enabled = enabled).await
}

/// macOS: take the keys from the system, or only listen to them.
#[tauri::command]
pub async fn media_keys_set_take_over(
    app: AppHandle,
    take_over: bool,
) -> Result<MediaKeysStatus, CommandError> {
    save(app, move |settings| settings.take_over = take_over).await
}

async fn save(
    app: AppHandle,
    change: impl FnOnce(&mut VolumeKeysConfig) + Send + 'static,
) -> Result<MediaKeysStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut settings = crate::config::manager(&app).config().volume_keys;
        change(&mut settings);
        // Saving applies the section, which tells every window.
        crate::config::save_section(&app, "volume_keys", &settings)?;
        Ok(status())
    })
    .await
    .map_err(|error| CommandError::internal(format!("volume key worker failed: {error}")))?
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    pub const NAME: &str = "linux";
    pub const SUPPORTED: bool = false;

    pub fn may_listen(_prompt: bool) -> bool {
        false
    }

    pub fn may_take_over(_prompt: bool) -> bool {
        false
    }

    pub fn clear(_service: &str, _identifier: &str) {}

    pub fn active() -> bool {
        false
    }

    pub fn start(_mode: super::Mode) -> Option<std::thread::JoinHandle<()>> {
        None
    }

    pub fn stop() {}
}

#[cfg(test)]
mod tests;
