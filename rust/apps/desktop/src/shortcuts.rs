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

mod hotkeys;
pub(crate) use hotkeys::*;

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

    #[cfg(target_os = "linux")]
    fn mark_supported(&self, app: &AppHandle) {
        let changed = {
            let mut inner = self.lock();
            inner.reason = None;
            !std::mem::replace(&mut inner.supported, true)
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
        tauri::async_runtime::spawn(portal::run(portal::Desktop { app, runtime }, receiver));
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

mod keys;
pub use keys::*;

#[cfg(target_os = "linux")]
mod portal;

#[cfg(test)]
mod tests;
