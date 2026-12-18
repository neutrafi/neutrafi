//! System-wide shortcuts from the `[shortcuts]` table. macOS, Windows and
//! Linux on X11 use `global-hotkey`; Linux on Wayland uses the XDG
//! GlobalShortcuts portal.

use crate::cli::parse_action_command;
use crate::config::ShortcutsConfig;
use crate::control_actions::{execute_action, Action};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::ThreadId;
use tauri::{App, AppHandle, Emitter, Manager, State, Window, WindowEvent};

pub const SHORTCUTS_EVENT: &str = "shortcuts://changed";
const PAUSE_SECONDS: u64 = 30;
#[cfg(target_os = "linux")]
const NO_PORTAL: &str = "Your desktop has no system-wide shortcuts for apps. Bind `neutrafi <command>` in its keyboard settings instead.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    HotKeys,
    #[cfg(target_os = "linux")]
    Portal,
    Unsupported,
}

#[derive(Clone, Debug)]
struct Desired {
    command: String,
    action: Option<Action>,
}

#[derive(Clone, Debug, Default)]
struct RowStatus {
    trigger: Option<String>,
    error: Option<String>,
}

#[derive(Default)]
struct Inner {
    desired: BTreeMap<String, Desired>,
    status: BTreeMap<String, RowStatus>,
    registered: BTreeMap<String, Action>,
    event_keys: BTreeMap<u32, String>,
    paused: bool,
    pause_epoch: u64,
    supported: bool,
    reason: Option<String>,
    #[cfg(target_os = "linux")]
    portal: Option<futures_channel::mpsc::UnboundedSender<BTreeMap<String, Desired>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutEntry {
    keys: String,
    command: String,
    trigger: String,
    error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutsState {
    supported: bool,
    reason: Option<String>,
    shortcuts: Vec<ShortcutEntry>,
}

impl Inner {
    fn snapshot(&self) -> ShortcutsState {
        let shortcuts = self
            .desired
            .iter()
            .map(|(keys, desired)| {
                let status = self.status.get(keys);
                ShortcutEntry {
                    keys: keys.clone(),
                    command: desired.command.clone(),
                    trigger: status
                        .and_then(|status| status.trigger.clone())
                        .unwrap_or_else(|| keys.clone()),
                    error: status.and_then(|status| status.error.clone()),
                }
            })
            .collect();
        ShortcutsState {
            supported: self.supported,
            reason: self.reason.clone(),
            shortcuts,
        }
    }
}

struct HotKeyManager {
    manager: GlobalHotKeyManager,
    main_thread: ThreadId,
}

// SAFETY: the compiler cannot prove `GlobalHotKeyManager` is Send and Sync on
// every platform, so this impl asserts it. The assumption holds because every
// access to `manager` goes through `manager_call`, which runs the closure on
// `main_thread`, the thread that created the manager. `Arc<HotKeyManager>` may
// be dropped on any thread. On the Linux X11 backend `Drop` only sends a
// message to the manager's own thread, so that is sound here. This comment does
// not cover macOS, where `Drop` calls OS hotkey APIs: that path would need the
// main thread too.
unsafe impl Send for HotKeyManager {}
// SAFETY: `Sync` lets `&HotKeyManager` cross threads, but no `&GlobalHotKeyManager`
// is ever shared: `manager_call` takes it only on `main_thread`. The same
// `Drop` caveat as the `Send` impl above applies.
unsafe impl Sync for HotKeyManager {}

#[derive(Clone)]
pub struct ShortcutRuntime {
    inner: Arc<Mutex<Inner>>,
    backend: Backend,
    manager: Option<Arc<HotKeyManager>>,
}

impl ShortcutRuntime {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn state(&self) -> ShortcutsState {
        self.lock().snapshot()
    }

    fn emit(&self, app: &AppHandle) {
        let _ = app.emit(SHORTCUTS_EVENT, self.state());
    }

    fn set_paused(&self, paused: bool) {
        let epoch = {
            let mut inner = self.lock();
            inner.paused = paused;
            inner.pause_epoch = inner.pause_epoch.wrapping_add(1);
            inner.pause_epoch
        };
        if !paused {
            return;
        }
        let runtime = self.clone();
        std::thread::Builder::new()
            .name("neutrafi-shortcut-pause".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(PAUSE_SECONDS));
                let mut inner = runtime.lock();
                if inner.pause_epoch == epoch {
                    inner.paused = false;
                }
            })
            .ok();
    }

    fn paused(&self) -> bool {
        self.lock().paused
    }

    fn action_for(&self, key: &str) -> Option<Action> {
        self.lock()
            .desired
            .get(key)
            .and_then(|desired| desired.action.clone())
    }

    fn action_for_event(&self, id: u32) -> Option<(String, Action)> {
        let inner = self.lock();
        let key = inner.event_keys.get(&id)?.clone();
        let action = inner.desired.get(&key)?.action.clone()?;
        Some((key, action))
    }

    fn set_row_error(&self, app: &AppHandle, key: &str, error: Option<String>) {
        let changed = {
            let mut inner = self.lock();
            let Some(status) = inner.status.get_mut(key) else {
                return;
            };
            if status.error == error {
                false
            } else {
                status.error = error;
                true
            }
        };
        if changed {
            self.emit(app);
        }
    }

    #[cfg(target_os = "linux")]
    fn set_row_trigger(&self, app: &AppHandle, key: &str, trigger: Option<String>) {
        let changed = {
            let mut inner = self.lock();
            let Some(status) = inner.status.get_mut(key) else {
                return;
            };
            if trigger.is_none() || status.trigger == trigger {
                false
            } else {
                status.trigger = trigger;
                true
            }
        };
        if changed {
            self.emit(app);
        }
    }

    /// Show the key the desktop gave a shortcut, or how to give it one.
    #[cfg(target_os = "linux")]
    fn set_row_binding(&self, app: &AppHandle, key: &str, trigger: Option<String>) {
        let trigger = trigger.filter(|text| !text.trim().is_empty());
        let error = match &trigger {
            Some(_) => None,
            None => self.lock().desired.get(key).map(|desired| {
                format!(
                    "Your desktop gave this shortcut no key. Set one in its keyboard settings, or bind `neutrafi {}` there.",
                    desired.command
                )
            }),
        };
        self.set_row_error(app, key, error);
        self.set_row_trigger(app, key, trigger);
    }

    #[cfg(target_os = "linux")]
    fn portal_key_for_id(&self, id: &str) -> Option<String> {
        self.lock()
            .desired
            .keys()
            .find(|key| shortcut_id(key) == id)
            .cloned()
    }

    fn mark_unsupported(&self, app: &AppHandle, reason: &str) {
        let changed = {
            let mut inner = self.lock();
            let changed = inner.supported || inner.reason.as_deref() != Some(reason);
            inner.supported = false;
            inner.reason = Some(reason.to_string());
            changed
        };
        if changed {
            self.emit(app);
        }
    }

    fn apply_config(&self, app: &AppHandle, config: &ShortcutsConfig) {
        let desired = desired_from_config(config);
        match self.backend {
            Backend::HotKeys => self.apply_hotkeys(app, desired),
            #[cfg(target_os = "linux")]
            Backend::Portal => self.apply_portal(app, desired),
            Backend::Unsupported => {
                let mut inner = self.lock();
                inner.desired = desired;
                sync_statuses(&mut inner);
                drop(inner);
                self.emit(app);
            }
        }
    }

    fn apply_hotkeys(&self, app: &AppHandle, desired: BTreeMap<String, Desired>) {
        let Some(manager) = self.manager.clone() else {
            self.mark_unsupported(
                app,
                "System-wide shortcuts are unavailable on this computer.",
            );
            return;
        };
        let diff = {
            let mut inner = self.lock();
            let diff = hotkey_diff(&inner.registered, &desired);
            inner.desired = desired.clone();
            sync_statuses(&mut inner);
            for key in &diff.remove {
                if let Ok(combo) = parse_key(key) {
                    inner.event_keys.remove(&combo.to_hotkey().id());
                }
                inner.registered.remove(key);
                inner.status.remove(key);
            }
            diff
        };

        for key in &diff.remove {
            let _ = unregister_hotkey(app, &manager, key);
        }
        for key in &diff.add {
            let Some(shortcut) = desired.get(key) else {
                continue;
            };
            let Some(action) = shortcut.action.clone() else {
                continue;
            };
            match registered_hotkey(key) {
                Ok(hotkey) => match register_hotkey(app, &manager, hotkey) {
                    Ok(id) => {
                        let mut inner = self.lock();
                        inner.registered.insert(key.clone(), action);
                        inner.event_keys.insert(id, key.clone());
                        inner.status.insert(
                            key.clone(),
                            RowStatus {
                                trigger: Some(key.clone()),
                                error: None,
                            },
                        );
                    }
                    Err(error) => {
                        self.set_row_error(app, key, Some(error));
                    }
                },
                Err(error) => self.set_row_error(app, key, Some(error)),
            }
        }
        self.emit(app);
    }

    #[cfg(target_os = "linux")]
    fn apply_portal(&self, app: &AppHandle, desired: BTreeMap<String, Desired>) {
        let sender = self.lock().portal.clone();
        {
            let mut inner = self.lock();
            inner.desired = desired.clone();
            sync_statuses(&mut inner);
        }
        match sender {
            Some(sender) => {
                if let Err(error) = sender.unbounded_send(desired) {
                    self.mark_unsupported(app, NO_PORTAL);
                    tracing::warn!("shortcut portal worker stopped: {error}");
                }
            }
            None => self.mark_unsupported(app, NO_PORTAL),
        }
        self.emit(app);
    }

    #[cfg(target_os = "linux")]
    fn start_portal(&self, app: AppHandle) {
        let (sender, receiver) = futures_channel::mpsc::unbounded();
        self.lock().portal = Some(sender);
        let runtime = self.clone();
        tauri::async_runtime::spawn(portal::run(app, runtime, receiver));
    }

    #[cfg(target_os = "linux")]
    fn portal_activated(&self, app: &AppHandle, id: &str) {
        let Some(key) = self.portal_key_for_id(id) else {
            return;
        };
        let Some(action) = self.action_for(&key) else {
            return;
        };
        dispatch(app, &key, action);
    }
}

fn desired_from_config(config: &ShortcutsConfig) -> BTreeMap<String, Desired> {
    config
        .0
        .iter()
        .map(|(key, command)| {
            let action = parse_action_command(command)
                .ok()
                .and_then(|action| action.validate().ok().map(|()| action));
            (
                key.clone(),
                Desired {
                    command: command.clone(),
                    action,
                },
            )
        })
        .collect()
}

fn sync_statuses(inner: &mut Inner) {
    inner
        .status
        .retain(|key, _| inner.desired.contains_key(key));
    for key in inner.desired.keys() {
        let status = inner.status.entry(key.clone()).or_default();
        if status.trigger.is_none() {
            status.trigger = Some(key.clone());
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct HotKeyDiff {
    add: Vec<String>,
    remove: Vec<String>,
}

fn hotkey_diff(
    registered: &BTreeMap<String, Action>,
    desired: &BTreeMap<String, Desired>,
) -> HotKeyDiff {
    let mut diff = HotKeyDiff::default();
    for (key, action) in registered {
        if desired.get(key).and_then(|desired| desired.action.as_ref()) != Some(action) {
            diff.remove.push(key.clone());
        }
    }
    for (key, desired) in desired {
        let Some(action) = desired.action.as_ref() else {
            continue;
        };
        if registered.get(key) != Some(action) {
            diff.add.push(key.clone());
        }
    }
    diff
}

fn friendly_register_error(error: &global_hotkey::Error) -> String {
    let text = error.to_string();
    if text.to_ascii_lowercase().contains("already registered") {
        "Another app already uses this combination.".to_string()
    } else {
        text
    }
}

fn register_hotkey(
    app: &AppHandle,
    manager: &Arc<HotKeyManager>,
    hotkey: HotKey,
) -> Result<u32, String> {
    manager_call(app, manager, move |manager| {
        manager
            .register(hotkey)
            .map(|()| hotkey.id())
            .map_err(|error| friendly_register_error(&error))
    })?
}

fn unregister_hotkey(
    app: &AppHandle,
    manager: &Arc<HotKeyManager>,
    key: &str,
) -> Result<(), String> {
    let hotkey = registered_hotkey(key)?;
    manager_call(app, manager, move |manager| {
        manager
            .unregister(hotkey)
            .map_err(|error| error.to_string())
    })?
}

fn manager_call<T: Send + 'static>(
    app: &AppHandle,
    manager: &Arc<HotKeyManager>,
    task: impl FnOnce(&GlobalHotKeyManager) -> T + Send + 'static,
) -> Result<T, String> {
    if std::thread::current().id() == manager.main_thread {
        return Ok(task(&manager.manager));
    }
    let (sender, receiver) = mpsc::channel();
    let manager = Arc::clone(manager);
    app.run_on_main_thread(move || {
        let _ = sender.send(task(&manager.manager));
    })
    .map_err(|error| error.to_string())?;
    receiver.recv().map_err(|error| error.to_string())
}

fn dispatch(app: &AppHandle, key: &str, action: Action) {
    let Some(runtime) = runtime(app) else {
        return;
    };
    if runtime.paused() || runtime.action_for(key).as_ref() != Some(&action) {
        return;
    }
    let app = app.clone();
    let key = key.to_string();
    let runtime = runtime.clone();
    std::thread::Builder::new()
        .name("neutrafi-shortcut".into())
        .spawn(move || {
            let result = tauri::async_runtime::block_on(execute_action(&app, action));
            match result {
                Ok(_) => runtime.set_row_error(&app, &key, None),
                Err(error) => {
                    tracing::warn!("shortcut `{}` failed: {}", key, error.message);
                    runtime.set_row_error(&app, &key, Some(error.message));
                }
            }
        })
        .ok();
}

fn on_hotkey_event(app: &AppHandle, event: GlobalHotKeyEvent) {
    if event.state() != HotKeyState::Pressed {
        return;
    }
    let Some(runtime) = runtime(app) else {
        return;
    };
    let Some((key, action)) = runtime.action_for_event(event.id()) else {
        return;
    };
    dispatch(app, &key, action);
}

fn runtime(app: &AppHandle) -> Option<ShortcutRuntime> {
    app.try_state::<ShortcutRuntime>()
        .map(|state| state.inner().clone())
}

fn detect_backend() -> Backend {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty()) {
        return Backend::Portal;
    }
    Backend::HotKeys
}

pub fn install(app: &App) {
    let (backend, manager, reason) = match detect_backend() {
        #[cfg(target_os = "linux")]
        Backend::Portal => (Backend::Portal, None, None),
        Backend::HotKeys => match GlobalHotKeyManager::new() {
            Ok(manager) => (
                Backend::HotKeys,
                Some(Arc::new(HotKeyManager {
                    manager,
                    main_thread: std::thread::current().id(),
                })),
                None,
            ),
            Err(error) => (
                Backend::Unsupported,
                None,
                Some(format!("System-wide shortcuts are unavailable: {error}")),
            ),
        },
        Backend::Unsupported => (
            Backend::Unsupported,
            None,
            Some("System-wide shortcuts are unavailable on this computer.".to_string()),
        ),
    };
    let runtime = ShortcutRuntime {
        inner: Arc::new(Mutex::new(Inner {
            supported: backend != Backend::Unsupported,
            reason,
            ..Inner::default()
        })),
        backend,
        manager,
    };
    if runtime.manager.is_some() {
        let handle = app.handle().clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event| on_hotkey_event(&handle, event)));
    }
    #[cfg(target_os = "linux")]
    if runtime.backend == Backend::Portal {
        runtime.start_portal(app.handle().clone());
    }
    app.manage(runtime.clone());
    let config = crate::config::manager(app.handle()).config();
    runtime.apply_config(app.handle(), &config.shortcuts);
}

pub fn apply_config(app: &AppHandle, config: &ShortcutsConfig) {
    if let Some(runtime) = runtime(app) {
        runtime.apply_config(app, config);
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    if matches!(
        event,
        WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
    ) {
        if let Some(runtime) = runtime(window.app_handle()) {
            runtime.set_paused(false);
        }
    }
}

#[tauri::command]
pub fn shortcuts_state(state: State<'_, ShortcutRuntime>) -> ShortcutsState {
    state.inner().state()
}

#[tauri::command]
pub fn shortcuts_pause(app: AppHandle, paused: bool) {
    if let Some(runtime) = runtime(&app) {
        runtime.set_paused(paused);
    }
}

/// The grammar of a shortcut key combination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyCombo {
    ctrl: bool,
    alt: bool,
    shift: bool,
    super_key: bool,
    key: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Letter(char),
    Digit(char),
    Function(u8),
    Up,
    Down,
    Left,
    Right,
    Space,
    Tab,
    Enter,
    Escape,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    Backquote,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    IntlBackslash,
}

impl Key {
    fn label(self) -> String {
        match self {
            Self::Letter(key) => key.to_ascii_uppercase().to_string(),
            Self::Digit(key) => key.to_string(),
            Self::Function(number) => format!("F{number}"),
            Self::Up => "Up".to_string(),
            Self::Down => "Down".to_string(),
            Self::Left => "Left".to_string(),
            Self::Right => "Right".to_string(),
            Self::Space => "Space".to_string(),
            Self::Tab => "Tab".to_string(),
            Self::Enter => "Enter".to_string(),
            Self::Escape => "Escape".to_string(),
            Self::Home => "Home".to_string(),
            Self::End => "End".to_string(),
            Self::PageUp => "PageUp".to_string(),
            Self::PageDown => "PageDown".to_string(),
            Self::Insert => "Insert".to_string(),
            Self::Delete => "Delete".to_string(),
            Self::Backquote => "Backquote".to_string(),
            Self::Minus => "Minus".to_string(),
            Self::Equal => "Equal".to_string(),
            Self::BracketLeft => "BracketLeft".to_string(),
            Self::BracketRight => "BracketRight".to_string(),
            Self::Backslash => "Backslash".to_string(),
            Self::Semicolon => "Semicolon".to_string(),
            Self::Quote => "Quote".to_string(),
            Self::Comma => "Comma".to_string(),
            Self::Period => "Period".to_string(),
            Self::Slash => "Slash".to_string(),
            Self::IntlBackslash => "IntlBackslash".to_string(),
        }
    }

    fn code(self) -> Code {
        match self {
            Self::Letter(key) => match key.to_ascii_uppercase() {
                'A' => Code::KeyA,
                'B' => Code::KeyB,
                'C' => Code::KeyC,
                'D' => Code::KeyD,
                'E' => Code::KeyE,
                'F' => Code::KeyF,
                'G' => Code::KeyG,
                'H' => Code::KeyH,
                'I' => Code::KeyI,
                'J' => Code::KeyJ,
                'K' => Code::KeyK,
                'L' => Code::KeyL,
                'M' => Code::KeyM,
                'N' => Code::KeyN,
                'O' => Code::KeyO,
                'P' => Code::KeyP,
                'Q' => Code::KeyQ,
                'R' => Code::KeyR,
                'S' => Code::KeyS,
                'T' => Code::KeyT,
                'U' => Code::KeyU,
                'V' => Code::KeyV,
                'W' => Code::KeyW,
                'X' => Code::KeyX,
                'Y' => Code::KeyY,
                'Z' => Code::KeyZ,
                _ => Code::KeyA,
            },
            Self::Digit(key) => match key {
                '0' => Code::Digit0,
                '1' => Code::Digit1,
                '2' => Code::Digit2,
                '3' => Code::Digit3,
                '4' => Code::Digit4,
                '5' => Code::Digit5,
                '6' => Code::Digit6,
                '7' => Code::Digit7,
                '8' => Code::Digit8,
                _ => Code::Digit9,
            },
            Self::Function(number) => match number {
                1 => Code::F1,
                2 => Code::F2,
                3 => Code::F3,
                4 => Code::F4,
                5 => Code::F5,
                6 => Code::F6,
                7 => Code::F7,
                8 => Code::F8,
                9 => Code::F9,
                10 => Code::F10,
                11 => Code::F11,
                12 => Code::F12,
                13 => Code::F13,
                14 => Code::F14,
                15 => Code::F15,
                16 => Code::F16,
                17 => Code::F17,
                18 => Code::F18,
                19 => Code::F19,
                20 => Code::F20,
                21 => Code::F21,
                22 => Code::F22,
                23 => Code::F23,
                _ => Code::F24,
            },
            Self::Up => Code::ArrowUp,
            Self::Down => Code::ArrowDown,
            Self::Left => Code::ArrowLeft,
            Self::Right => Code::ArrowRight,
            Self::Space => Code::Space,
            Self::Tab => Code::Tab,
            Self::Enter => Code::Enter,
            Self::Escape => Code::Escape,
            Self::Home => Code::Home,
            Self::End => Code::End,
            Self::PageUp => Code::PageUp,
            Self::PageDown => Code::PageDown,
            Self::Insert => Code::Insert,
            Self::Delete => Code::Delete,
            Self::Backquote => Code::Backquote,
            Self::Minus => Code::Minus,
            Self::Equal => Code::Equal,
            Self::BracketLeft => Code::BracketLeft,
            Self::BracketRight => Code::BracketRight,
            Self::Backslash => Code::Backslash,
            Self::Semicolon => Code::Semicolon,
            Self::Quote => Code::Quote,
            Self::Comma => Code::Comma,
            Self::Period => Code::Period,
            Self::Slash => Code::Slash,
            Self::IntlBackslash => Code::IntlBackslash,
        }
    }

    #[cfg(target_os = "linux")]
    fn portal_keysym(self) -> String {
        match self {
            Self::Letter(key) => key.to_ascii_lowercase().to_string(),
            Self::Digit(key) => key.to_string(),
            Self::Function(number) => format!("F{number}"),
            Self::Up => "Up".to_string(),
            Self::Down => "Down".to_string(),
            Self::Left => "Left".to_string(),
            Self::Right => "Right".to_string(),
            Self::Space => "space".to_string(),
            Self::Tab => "Tab".to_string(),
            Self::Enter => "Return".to_string(),
            Self::Escape => "Escape".to_string(),
            Self::Home => "Home".to_string(),
            Self::End => "End".to_string(),
            Self::PageUp => "Prior".to_string(),
            Self::PageDown => "Next".to_string(),
            Self::Insert => "Insert".to_string(),
            Self::Delete => "Delete".to_string(),
            Self::Backquote => "grave".to_string(),
            Self::Minus => "minus".to_string(),
            Self::Equal => "equal".to_string(),
            Self::BracketLeft => "bracketleft".to_string(),
            Self::BracketRight => "bracketright".to_string(),
            Self::Backslash => "backslash".to_string(),
            Self::Semicolon => "semicolon".to_string(),
            Self::Quote => "apostrophe".to_string(),
            Self::Comma => "comma".to_string(),
            Self::Period => "period".to_string(),
            Self::Slash => "slash".to_string(),
            Self::IntlBackslash => "backslash".to_string(),
        }
    }
}

impl KeyCombo {
    pub fn canonical(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        if self.super_key {
            parts.push("Super".to_string());
        }
        parts.push(self.key.label());
        parts.join("+")
    }

    fn to_hotkey(self) -> HotKey {
        let mut modifiers = Modifiers::empty();
        if self.ctrl {
            modifiers |= Modifiers::CONTROL;
        }
        if self.alt {
            modifiers |= Modifiers::ALT;
        }
        if self.shift {
            modifiers |= Modifiers::SHIFT;
        }
        if self.super_key {
            modifiers |= Modifiers::META;
        }
        let modifiers = (!modifiers.is_empty()).then_some(modifiers);
        HotKey::new(modifiers, self.key.code())
    }

    #[cfg(target_os = "linux")]
    fn portal_trigger(self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("CTRL".to_string());
        }
        if self.alt {
            parts.push("ALT".to_string());
        }
        if self.shift {
            parts.push("SHIFT".to_string());
        }
        if self.super_key {
            parts.push("LOGO".to_string());
        }
        parts.push(self.key.portal_keysym());
        parts.join("+")
    }
}

fn registered_hotkey(key: &str) -> Result<HotKey, String> {
    Ok(parse_key(key)?.to_hotkey())
}

pub fn parse_key(input: &str) -> Result<KeyCombo, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("a shortcut needs keys".to_string());
    }
    let tokens: Vec<&str> = input.split('+').map(str::trim).collect();
    if tokens.iter().any(|token| token.is_empty()) {
        return Err(format!("`{input}` is not a key combination"));
    }
    let (key_token, modifiers) = tokens
        .split_last()
        .ok_or_else(|| "a shortcut needs keys".to_string())?;
    let key = parse_key_name(key_token)?;
    let mut combo = KeyCombo {
        ctrl: false,
        alt: false,
        shift: false,
        super_key: false,
        key,
    };
    for token in modifiers {
        let bit = match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => &mut combo.ctrl,
            "alt" | "option" => &mut combo.alt,
            "shift" => &mut combo.shift,
            "super" | "cmd" | "command" | "win" | "meta" => &mut combo.super_key,
            _ => return Err(format!("`{token}` is not a modifier")),
        };
        if *bit {
            return Err(format!("`{token}` repeats a modifier"));
        }
        *bit = true;
    }
    // Shift alone would take capital letters away from every other app.
    let modified = combo.ctrl || combo.alt || combo.super_key;
    let function = match key {
        Key::Function(number) => combo.shift || number >= 13,
        _ => false,
    };
    if !modified && !function {
        return Err("a shortcut needs Ctrl, Alt or Super".to_string());
    }
    Ok(combo)
}

fn parse_key_name(input: &str) -> Result<Key, String> {
    if input.chars().count() == 1 {
        let character = input.chars().next().unwrap_or_default();
        if character.is_ascii_alphabetic() {
            return Ok(Key::Letter(character));
        }
        if character.is_ascii_digit() {
            return Ok(Key::Digit(character));
        }
    }
    let lower = input.to_ascii_lowercase();
    if let Some(number) = lower
        .strip_prefix('f')
        .filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
    {
        let number: u8 = number
            .parse()
            .map_err(|_| format!("`{input}` is not a key"))?;
        if (1..=24).contains(&number) {
            return Ok(Key::Function(number));
        }
    }
    let key = match lower.as_str() {
        "up" | "arrowup" => Key::Up,
        "down" | "arrowdown" => Key::Down,
        "left" | "arrowleft" => Key::Left,
        "right" | "arrowright" => Key::Right,
        "space" | "spacebar" => Key::Space,
        "tab" => Key::Tab,
        "enter" | "return" => Key::Enter,
        "escape" | "esc" => Key::Escape,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "page_up" | "prior" => Key::PageUp,
        "pagedown" | "page_down" | "next" => Key::PageDown,
        "insert" | "ins" => Key::Insert,
        "delete" | "del" => Key::Delete,
        "backquote" | "grave" | "`" => Key::Backquote,
        "minus" | "-" => Key::Minus,
        "equal" | "=" => Key::Equal,
        "bracketleft" | "[" => Key::BracketLeft,
        "bracketright" | "]" => Key::BracketRight,
        "backslash" | "\\" => Key::Backslash,
        "semicolon" | ";" => Key::Semicolon,
        "quote" | "apostrophe" | "'" => Key::Quote,
        "comma" | "," => Key::Comma,
        "period" | "." => Key::Period,
        "slash" | "/" => Key::Slash,
        "intlbackslash" => Key::IntlBackslash,
        _ => return Err(format!("`{input}` is not a key")),
    };
    Ok(key)
}

/// Validate one `[shortcuts]` entry and return its canonical keys and action.
pub(crate) fn validate_entry(key: &str, command: &str) -> Result<(String, Action), String> {
    let combo = parse_key(key)?;
    let action = parse_action_command(command)?;
    action.validate()?;
    Ok((combo.canonical(), action))
}

#[cfg(target_os = "linux")]
fn shortcut_id(key: &str) -> String {
    let mut id = String::from("nf-");
    for character in key.chars() {
        if character.is_ascii_alphanumeric() {
            id.push(character.to_ascii_lowercase());
        } else if !id.ends_with('-') {
            id.push('-');
        }
    }
    id.trim_end_matches('-').to_string()
}

#[cfg(target_os = "linux")]
mod portal {
    use super::{
        parse_key, shortcut_id, AppHandle, BTreeMap, Desired, Manager, ShortcutRuntime, NO_PORTAL,
    };
    use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
    use ashpd::desktop::{CreateSessionOptions, Session};
    use futures_util::StreamExt;

    pub(super) async fn run(
        app: AppHandle,
        runtime: ShortcutRuntime,
        mut receiver: futures_channel::mpsc::UnboundedReceiver<BTreeMap<String, Desired>>,
    ) {
        let portal = match GlobalShortcuts::new().await {
            Ok(portal) => portal,
            Err(error) => {
                tracing::warn!("global shortcuts portal unavailable: {error}");
                runtime.mark_unsupported(&app, NO_PORTAL);
                return;
            }
        };
        spawn_listeners(app.clone(), runtime.clone());
        let mut session: Option<Session<GlobalShortcuts>> = None;
        let mut bound: BTreeMap<String, String> = BTreeMap::new();
        let mut registered = false;

        while let Some(desired) = receiver.next().await {
            let wanted: BTreeMap<String, String> = desired
                .into_iter()
                .map(|(key, shortcut)| (key, shortcut.command))
                .collect();
            if wanted == bound {
                continue;
            }
            // The portal binds once per session, so a change needs a new one.
            if let Some(old) = session.take() {
                if let Err(error) = old.close().await {
                    tracing::warn!("could not close the shortcuts portal session: {error}");
                }
            }
            bound = wanted;
            if bound.is_empty() {
                continue;
            }
            if !registered {
                registered = true;
                if let Err(error) = register(&app).await {
                    tracing::warn!("shortcuts portal app registration failed: {error}");
                }
            }
            let current = match portal.create_session(CreateSessionOptions::default()).await {
                Ok(current) => session.insert(current),
                Err(error) => {
                    tracing::warn!("could not create a shortcuts portal session: {error}");
                    runtime.mark_unsupported(&app, NO_PORTAL);
                    return;
                }
            };
            match bind(&portal, current, &bound).await {
                Ok(mut reported) => {
                    for key in bound.keys() {
                        runtime.set_row_binding(&app, key, reported.remove(key));
                    }
                }
                Err(error) => {
                    for key in bound.keys() {
                        runtime.set_row_error(&app, key, Some(error.clone()));
                    }
                }
            }
        }
    }

    /// Tell the portal which app this is. It only knows ids that have a desktop
    /// file, and a build without a package has none: add a hidden one then.
    async fn register(app: &AppHandle) -> Result<(), String> {
        let id: ashpd::AppID = app
            .config()
            .identifier
            .parse()
            .map_err(|error| format!("{error}"))?;
        let Err(mut error) = ashpd::register_host_app(id.clone()).await else {
            return Ok(());
        };
        write_desktop_file(app).map_err(|error| error.to_string())?;
        // The portal notices the new file a moment later.
        for _ in 0..10 {
            let _ = tauri::async_runtime::spawn_blocking(|| {
                std::thread::sleep(std::time::Duration::from_millis(200));
            })
            .await;
            match ashpd::register_host_app(id.clone()).await {
                Ok(()) => return Ok(()),
                Err(next) => error = next,
            }
        }
        Err(error.to_string())
    }

    fn write_desktop_file(app: &AppHandle) -> std::io::Result<()> {
        let folder = app
            .path()
            .data_dir()
            .map_err(std::io::Error::other)?
            .join("applications");
        let program = std::env::var_os("APPIMAGE")
            .map(Into::into)
            .map_or_else(std::env::current_exe, Ok)?;
        std::fs::create_dir_all(&folder)?;
        std::fs::write(
            folder.join(format!("{}.desktop", app.config().identifier)),
            desktop_file(&program.to_string_lossy()),
        )
    }

    pub(super) fn desktop_file(program: &str) -> String {
        let mut exec = String::new();
        for character in program.chars() {
            match character {
                '"' | '`' | '$' | '\\' => exec.extend(['\\', '\\', character]),
                '%' => exec.push_str("%%"),
                _ => exec.push(character),
            }
        }
        format!(
            "[Desktop Entry]\nType=Application\nName=Neutrafi\nExec=\"{exec}\"\nNoDisplay=true\n"
        )
    }

    /// Bind every shortcut and return the trigger text the desktop gave each key.
    async fn bind(
        portal: &GlobalShortcuts,
        session: &Session<GlobalShortcuts>,
        items: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut ids = BTreeMap::new();
        let mut shortcuts = Vec::new();
        for (key, command) in items {
            let id = shortcut_id(key);
            ids.insert(id.clone(), key.clone());
            let trigger = parse_key(key)
                .map(|combo| combo.portal_trigger())
                .unwrap_or_default();
            shortcuts.push(
                NewShortcut::new(id, format!("Neutrafi: {command}"))
                    .preferred_trigger(Some(trigger.as_str())),
            );
        }
        let request = portal
            .bind_shortcuts(session, &shortcuts, None, BindShortcutsOptions::default())
            .await
            .map_err(|error| error.to_string())?;
        let response = request.response().map_err(|error| error.to_string())?;
        Ok(response
            .shortcuts()
            .iter()
            .filter_map(|shortcut| {
                let key = ids.get(shortcut.id())?.clone();
                Some((key, shortcut.trigger_description().to_string()))
            })
            .collect())
    }

    fn spawn_listeners(app: AppHandle, runtime: ShortcutRuntime) {
        let activated_app = app.clone();
        let activated_runtime = runtime.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(portal) = GlobalShortcuts::new().await else {
                return;
            };
            let Ok(mut stream) = portal.receive_activated().await else {
                return;
            };
            while let Some(event) = stream.next().await {
                activated_runtime.portal_activated(&activated_app, event.shortcut_id());
            }
        });
        tauri::async_runtime::spawn(async move {
            let Ok(portal) = GlobalShortcuts::new().await else {
                return;
            };
            let Ok(mut stream) = portal.receive_shortcuts_changed().await else {
                return;
            };
            while let Some(event) = stream.next().await {
                for shortcut in event.shortcuts() {
                    if let Some(key) = runtime.portal_key_for_id(shortcut.id()) {
                        let trigger = shortcut.trigger_description().to_string();
                        runtime.set_row_binding(&app, &key, Some(trigger));
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_normalise_and_accept_aliases() {
        assert_eq!(parse_key("ctrl+alt+o").unwrap().canonical(), "Ctrl+Alt+O");
        assert_eq!(
            parse_key("Control+Option+Cmd+P").unwrap().canonical(),
            "Ctrl+Alt+Super+P"
        );
        assert_eq!(
            parse_key("meta+shift+page_up").unwrap().canonical(),
            "Shift+Super+PageUp"
        );
        assert_eq!(parse_key("F13").unwrap().canonical(), "F13");
        assert_eq!(parse_key("ctrl+F24").unwrap().canonical(), "Ctrl+F24");
        assert_eq!(parse_key("shift+f5").unwrap().canonical(), "Shift+F5");
        assert_eq!(
            parse_key("Ctrl+Alt+-").unwrap().canonical(),
            "Ctrl+Alt+Minus"
        );
        assert_eq!(
            parse_key("Ctrl+Alt+Minus").unwrap().canonical(),
            "Ctrl+Alt+Minus"
        );
        assert_eq!(parse_key("Ctrl+Alt+A").unwrap().canonical(), "Ctrl+Alt+A");
        assert_eq!(parse_key("Ctrl+Alt+0").unwrap().canonical(), "Ctrl+Alt+0");
    }

    #[test]
    fn keys_need_a_modifier_and_a_known_name() {
        for text in [
            "A",
            "Shift+A",
            "Shift+Home",
            "F1",
            "Ctrl",
            "Ctrl+Alt",
            "Ctrl+Alt+Hyper",
            "Ctrl+Alt+ctrl+O",
            "Ctrl++O",
            "",
        ] {
            assert!(parse_key(text).is_err(), "{text}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_file_quotes_the_program() {
        let text = portal::desktop_file("/opt/My $App/100%/neutrafi");
        assert!(
            text.contains("\nExec=\"/opt/My \\\\$App/100%%/neutrafi\"\n"),
            "{text}"
        );
        assert!(text.contains("\nNoDisplay=true\n"), "{text}");
    }

    #[test]
    fn hotkey_diff_registers_only_what_changed() {
        let desired = |action| Desired {
            command: "output next".to_string(),
            action: Some(action),
        };
        let mut registered = BTreeMap::new();
        registered.insert("Ctrl+Alt+O".to_string(), Action::OutputNext);
        registered.insert("Ctrl+Alt+V".to_string(), Action::VolumeUp { step: None });
        let mut wanted = BTreeMap::new();
        wanted.insert("Ctrl+Alt+O".to_string(), desired(Action::OutputNext));
        wanted.insert(
            "Ctrl+Alt+V".to_string(),
            desired(Action::VolumeDown { step: None }),
        );
        wanted.insert("Ctrl+Alt+M".to_string(), desired(Action::MuteToggle));
        let diff = hotkey_diff(&registered, &wanted);
        assert_eq!(diff.remove, vec!["Ctrl+Alt+V"]);
        assert_eq!(diff.add, vec!["Ctrl+Alt+M", "Ctrl+Alt+V"]);
        assert!(!diff.add.contains(&"Ctrl+Alt+O".to_string()));
    }
}
