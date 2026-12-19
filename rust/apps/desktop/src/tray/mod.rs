//! System tray: macOS menu bar, Windows notification area, Linux AppIndicator.
//!
//! - macOS: left click toggles the Home popover, right click shows the menu.
//! - Windows: left click toggles the flyout, double click opens the main
//!   window, right click shows the menu.
//! - Linux: AppIndicator delivers no click events, only menu activations, so
//!   every click shows the native menu and no popover exists (interface spec §0.4).
//!
//! The menu is rebuilt from a [`model::TrayState`] snapshot whenever
//! correction, profile, output, processing, clipping or the device list
//! changes. The icon shows the snapshot's [`model::Glyph`] (Live, Bypass, Off,
//! Clip) and, on macOS, follows the menu bar's light or dark appearance. Menu
//! actions call the same functions as the matching UI commands, so every
//! window sees the same events (`correction://changed`, `profile://changed`,
//! `audio://changed`, `device://changed`).

mod clip;
mod geometry;
mod icon;
mod model;

use crate::correction_commands::{emit_correction, CorrectionSnapshot};
use crate::profile_store::ProfileStore;
use crate::{device_commands, AppState, CommandError};
use geometry::{popover_origin, PxRect};
use model::{menu_entries, parse_action, Action, Choice, Entry, Glyph, Mute, TrayState};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{
    App, AppHandle, Emitter, Listener, Manager, PhysicalPosition, RunEvent, WebviewUrl,
    WebviewWindowBuilder, Window, WindowEvent, Wry,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

const TRAY_ID: &str = "main";
const MAIN_WINDOW: &str = "main";
const POPOVER_WINDOW: &str = "popover";

/// The active profile changed outside the main window (tray, popover). The
/// main window re-reads its profile state on this event.
pub const PROFILE_EVENT: &str = "profile://changed";
/// The live system-audio tap started or stopped.
#[cfg(target_os = "macos")]
pub const AUDIO_EVENT: &str = "audio://changed";
/// Ask the main window to switch tab: `{ tab, section? }`.
pub const NAVIGATE_EVENT: &str = "app://navigate";
/// The popover was just shown; it reloads its data.
pub const POPOVER_SHOWN_EVENT: &str = "tray://popover-shown";
const DEVICE_EVENT: &str = "device://changed";

/// Popover size in logical pixels (interface spec: 360 × 520 macOS, 360 × 560
/// Windows).
#[cfg(target_os = "windows")]
const POPOVER_SIZE: (f64, f64) = (360.0, 560.0);
#[cfg(not(target_os = "windows"))]
const POPOVER_SIZE: (f64, f64) = (360.0, 520.0);

/// A popover hidden by focus loss this recently was hidden by the click on
/// the tray icon itself; that click must not reopen it (HOM-18 second click).
const REOPEN_GUARD: Duration = Duration::from_millis(350);

/// The menu bar behind the tray icon is dark (macOS; always false elsewhere).
static MENU_BAR_DARK: AtomicBool = AtomicBool::new(false);

struct Tray {
    icon: TrayIcon<Wry>,
    /// Last applied snapshot; the native menu is only rebuilt on change.
    last: Mutex<Option<TrayState>>,
    /// Newest refresh request. Older in-flight refreshes drop their result.
    generation: AtomicU64,
    popover_hidden_at: Mutex<Option<Instant>>,
    /// Colour app icon (Windows/Linux base image).
    app_icon: Option<Image<'static>>,
    /// Glyph and menu-bar darkness of the icon on screen.
    shown: Mutex<Option<(Glyph, bool)>>,
}

#[derive(Clone, Serialize)]
struct Navigate {
    tab: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    section: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

pub fn install(app: &App) -> tauri::Result<()> {
    let handle = app.handle();
    let initial = TrayState::default();
    let menu = build_menu(handle, &menu_entries(&initial))?;
    let app_icon = app
        .default_window_icon()
        .map(|icon| icon.clone().to_owned());
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Neutrafi")
        .menu(&menu)
        // Linux ignores this: AppIndicator always opens the menu.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| on_tray_event(tray.app_handle(), event));
    let glyph = initial.status().glyph();
    if let Some(image) = tray_image(app_icon.as_ref(), glyph, false) {
        builder = builder.icon(image);
    }
    let icon = builder.build(app)?;
    #[cfg(target_os = "macos")]
    {
        watch_appearance(handle, &icon);
        accept_press(&icon);
    }
    app.manage(Tray {
        icon,
        last: Mutex::new(None),
        generation: AtomicU64::new(0),
        popover_hidden_at: Mutex::new(None),
        app_icon,
        shown: Mutex::new(Some((glyph, false))),
    });

    // Only the macOS live chain meters clipping.
    if cfg!(target_os = "macos") {
        if let Ok(control) = handle.state::<AppState>().correction.lock() {
            clip::watch(handle.clone(), control.clip_counter());
        }
    }

    if cfg!(any(target_os = "macos", target_os = "windows")) {
        if let Err(error) = create_popover(handle) {
            tracing::warn!("Neutrafi tray popover is unavailable: {error}");
        }
    }

    // Device add/remove/default/mute changes rebuild the Output submenu.
    if let Err(error) = device_commands::devices_watch_start(handle.clone()) {
        tracing::warn!(
            "Neutrafi tray device watch is unavailable: {}",
            error.message
        );
    }
    let listener = handle.clone();
    handle.listen_any(DEVICE_EVENT, move |_| refresh(&listener));
    refresh(handle);
    Ok(())
}

/// Called from every `correction://changed` emit site.
pub fn sync(app: &AppHandle, _snapshot: &CorrectionSnapshot) {
    refresh(app);
}

/// Called by `start_audio`/`stop_audio` after the live tap changed.
#[cfg(target_os = "macos")]
pub fn audio_changed(app: &AppHandle) {
    let _ = app.emit(AUDIO_EVENT, ());
    refresh(app);
}

/// Re-read state and update the menu, tooltip and badge.
pub fn refresh(app: &AppHandle) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    let generation = tray.generation.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = gather(&app).await;
        let tray = app.state::<Tray>();
        if tray.generation.load(Ordering::SeqCst) != generation {
            return;
        }
        if let Err(error) = apply(&app, &tray, state) {
            tracing::warn!("Neutrafi tray refresh failed: {error}");
        }
    });
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// The parts of `outputs_state` the tray reads. Deserialized from the same
/// JSON the Outputs page receives, so the tray needs no second device model.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputsView {
    devices: Vec<DeviceView>,
    routes: Vec<RouteView>,
    active_output_id: Option<String>,
    active_route_id: Option<String>,
    ab_pair: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceView {
    id: String,
    name: String,
    kind: String,
    connected: bool,
}

#[derive(Deserialize)]
struct RouteView {
    id: String,
    name: String,
}

async fn gather(app: &AppHandle) -> TrayState {
    let mut state = TrayState {
        processing_supported: crate::host_commands::live_correction_supported(),
        ..TrayState::default()
    };

    let store = app.state::<ProfileStore>().inner().clone();
    if let Ok(Ok(list)) = tauri::async_runtime::spawn_blocking(move || store.list()).await {
        state.profiles = list
            .profiles
            .into_iter()
            .map(|profile| Choice {
                id: profile.id,
                name: profile.name,
            })
            .collect();
        state.active_profile = list.active_id;
    }
    if let Some((targets, active)) = saved_targets(app, state.active_profile.clone()).await {
        state.targets = targets;
        state.active_target = active;
    }

    {
        let app_state = app.state::<AppState>();
        if let Ok(control) = app_state.correction.lock() {
            let snapshot = control.snapshot();
            state.correction_enabled = snapshot.settings.enabled;
            state.bypassed = snapshot.bypassed;
        }
        state.processing = crate::live_tap_running(&app_state);
    }
    state.clipping = clip::clipped();
    {
        let app = app.clone();
        if let Ok(change) = tauri::async_runtime::spawn_blocking(move || {
            let app_state = app.state::<AppState>();
            crate::volume_control::current(
                device_commands::service().backend(),
                &app_state.correction,
            )
        })
        .await
        {
            state.mute = Mute::Available {
                muted: change.muted,
            };
        }
    }
    let keys = crate::media_keys::media_keys_status();
    state.volume_keys = (keys.platform != "linux").then_some(keys.enabled);
    state.volume_keys_blocked = keys.platform == "macos" && keys.enabled && !keys.trusted;

    if let Some(outputs) = read_outputs(app).await {
        apply_outputs(&mut state, outputs);
    }
    state
}

async fn read_outputs(app: &AppHandle) -> Option<OutputsView> {
    let outputs = device_commands::outputs_state(app.clone(), app.state())
        .await
        .ok()?;
    serde_json::to_value(outputs)
        .and_then(serde_json::from_value)
        .ok()
}

fn apply_outputs(state: &mut TrayState, view: OutputsView) {
    state.outputs_known = true;
    state.outputs = view
        .devices
        .iter()
        .filter(|device| device.kind == "output" && device.connected)
        .map(|device| Choice {
            id: device.id.clone(),
            name: device.name.clone(),
        })
        .collect();
    state.active_output = view.active_output_id.clone();
    // Same choice as `outputs_switch_ab`: from the first route go to the
    // second, from anything else go to the first.
    if let [first, second] = view.ab_pair.as_slice() {
        let target = if view.active_route_id.as_ref() == Some(first) {
            second
        } else {
            first
        };
        state.ab_target = view
            .routes
            .iter()
            .find(|route| &route.id == target)
            .map(|route| route.name.clone());
    }
}

fn apply(app: &AppHandle, tray: &Tray, state: TrayState) -> tauri::Result<()> {
    // The icon also changes with the menu bar alone, so it is checked first.
    let key = (
        state.status().glyph(),
        MENU_BAR_DARK.load(Ordering::Relaxed),
    );
    let mut shown = tray.shown.lock().unwrap_or_else(|p| p.into_inner());
    if *shown != Some(key) {
        if let Some(image) = tray_image(tray.app_icon.as_ref(), key.0, key.1) {
            tray.icon.set_icon(Some(image))?;
        }
        *shown = Some(key);
    }
    drop(shown);

    let mut last = tray.last.lock().unwrap_or_else(|p| p.into_inner());
    if last.as_ref() == Some(&state) {
        return Ok(());
    }
    let menu = build_menu(app, &menu_entries(&state))?;
    tray.icon.set_menu(Some(menu))?;
    tray.icon.set_tooltip(Some(state.tooltip()))?;
    *last = Some(state);
    Ok(())
}

/// macOS: the colour waveform glyph for a light or dark menu bar. Elsewhere:
/// the colour app icon. Both carry the state's dot, or dim for Off.
fn tray_image(
    app_icon: Option<&Image<'static>>,
    glyph: Glyph,
    dark_bar: bool,
) -> Option<Image<'static>> {
    if cfg!(target_os = "macos") {
        let (width, height) = icon::MENU_BAR_SIZE;
        let rgba = icon::menu_bar_rgba(glyph, dark_bar);
        return Some(Image::new_owned(rgba, width, height));
    }
    let base = app_icon?;
    let (width, height) = (base.width(), base.height());
    let rgba = icon::app_icon_rgba(base.rgba(), width, height, glyph);
    Some(Image::new_owned(rgba, width, height))
}

/// Track the menu bar's appearance behind the status item and re-render the
/// icon when it flips (light/dark mode, or a wallpaper that darkens the bar).
#[cfg(target_os = "macos")]
fn watch_appearance(app: &AppHandle, icon: &TrayIcon<Wry>) {
    extern "C" fn on_appearance(dark: bool) {
        MENU_BAR_DARK.store(dark, Ordering::Relaxed);
        if let Some(app) = CALLBACK_APP.get() {
            refresh(app);
        }
    }
    let _ = CALLBACK_APP.set(app.clone());
    // Setup runs on the main thread, so this runs inline.
    let dark = icon.with_inner_tray_icon(|inner| {
        inner.ns_status_item().is_some_and(|item| {
            let item: *const _ = &*item;
            // SAFETY: `item` is the NSStatusItem that the tray icon owns, so it lives as long as
            // the icon. `on_appearance` is a plain extern "C" fn, and the shim keeps it for the
            // life of the app. with_inner_tray_icon runs here on the main thread, during setup.
            unsafe { nf_tray_watch_appearance(item.cast_mut().cast(), on_appearance) }
        })
    });
    MENU_BAR_DARK.store(dark.unwrap_or(false), Ordering::Relaxed);
}

/// The app, for the status item's AppKit callbacks. Set by `watch_appearance`.
#[cfg(target_os = "macos")]
static CALLBACK_APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// Make the status button answer VoiceOver, Voice Control and Switch Control
/// presses by opening the popover, as a left click does. Mouse clicks never
/// reach this action; see `nf_tray_accept_press`.
#[cfg(target_os = "macos")]
fn accept_press(icon: &TrayIcon<Wry>) {
    extern "C" fn on_press() {
        let Some(app) = CALLBACK_APP.get() else {
            return;
        };
        let Some(tray) = app.try_state::<Tray>() else {
            return;
        };
        if let Ok(Some(rect)) = tray.icon.rect() {
            toggle_popover(app, rect);
        }
    }
    // Setup runs on the main thread, so this runs inline.
    let _ = icon.with_inner_tray_icon(|inner| {
        if let Some(item) = inner.ns_status_item() {
            let item: *const _ = &*item;
            // SAFETY: the status item lives as long as the tray icon, and the
            // C side reads it only during this call.
            unsafe { nf_tray_accept_press(item.cast_mut().cast(), on_press) }
        }
    });
}

#[cfg(target_os = "macos")]
extern "C" {
    fn nf_tray_watch_appearance(
        status_item: *mut std::ffi::c_void,
        callback: extern "C" fn(bool),
    ) -> bool;
    fn nf_tray_accept_press(status_item: *mut std::ffi::c_void, callback: extern "C" fn());
}

fn build_menu(app: &AppHandle, entries: &[Entry]) -> tauri::Result<Menu<Wry>> {
    let items = build_items(app, entries)?;
    let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(|item| item.as_ref()).collect();
    Menu::with_items(app, &refs)
}

fn build_items(app: &AppHandle, entries: &[Entry]) -> tauri::Result<Vec<Box<dyn IsMenuItem<Wry>>>> {
    let mut items: Vec<Box<dyn IsMenuItem<Wry>>> = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            Entry::Item { id, label, enabled } => {
                items.push(Box::new(MenuItem::with_id(
                    app,
                    id,
                    label,
                    *enabled,
                    None::<&str>,
                )?));
            }
            Entry::Check {
                id,
                label,
                checked,
                enabled,
            } => {
                items.push(Box::new(CheckMenuItem::with_id(
                    app,
                    id,
                    label,
                    *enabled,
                    *checked,
                    None::<&str>,
                )?));
            }
            Entry::Submenu {
                label,
                enabled,
                items: children,
            } => {
                let children = build_items(app, children)?;
                let refs: Vec<&dyn IsMenuItem<Wry>> =
                    children.iter().map(|item| item.as_ref()).collect();
                items.push(Box::new(Submenu::with_items(app, label, *enabled, &refs)?));
            }
            Entry::Separator => items.push(Box::new(PredefinedMenuItem::separator(app)?)),
        }
    }
    Ok(items)
}

// ---------------------------------------------------------------------------
// Menu actions
// ---------------------------------------------------------------------------

fn on_menu(app: &AppHandle, id: &str) {
    let Some(action) = parse_action(id) else {
        return;
    };
    // A native check item flips its own tick on click. Rebuild from the real
    // state so a refused action does not leave a wrong tick behind.
    if let Some(tray) = app.try_state::<Tray>() {
        *tray.last.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
    match action {
        Action::Open => open_main(app, None, None, None),
        Action::Settings => open_main(app, Some("settings"), None, None),
        Action::Quit => request_quit(app),
        Action::Bypass => toggle_bypass(app),
        Action::Correction => toggle_correction(app),
        Action::Processing => {
            let on = !crate::live_tap_running(&app.state::<AppState>());
            spawn_processing(app, on);
        }
        Action::Profile(id) => {
            let (app, id) = (app.clone(), id.to_string());
            tauri::async_runtime::spawn(async move {
                if let Err(error) = apply_profile(&app, id).await {
                    report(&app, "Couldn't switch profile.", &error.message);
                }
            });
        }
        Action::Target(index) => {
            let (app, index) = (app.clone(), index.to_string());
            tauri::async_runtime::spawn(async move {
                if let Err(message) = apply_saved_target(&app, index).await {
                    report(&app, "Couldn't switch target.", &message);
                }
            });
        }
        Action::Output(id) => {
            let (app, id) = (app.clone(), id.to_string());
            output_change(app, "Couldn't switch output.", move |app| async move {
                device_commands::outputs_select_device(app.clone(), app.state(), id)
                    .await
                    .map(|_| ())
                    .map_err(|error| error.message)
            });
        }
        Action::SwitchAb => {
            output_change(app.clone(), "Couldn't switch A/B.", |app| async move {
                device_commands::outputs_switch_ab(app.clone(), app.state())
                    .await
                    .map(|_| ())
                    .map_err(|error| error.message)
            });
        }
        Action::Mute => toggle_mute(app),
        Action::VolumeKeys => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let enabled = !crate::media_keys::media_keys_status().enabled;
                if let Err(error) =
                    crate::media_keys::media_keys_set_enabled(app.clone(), enabled).await
                {
                    report(&app, "Couldn't change volume keys.", &error.message);
                }
                refresh(&app);
            });
        }
        Action::AllowVolumeKeys => {
            if let Err(error) =
                crate::host_commands::host_open_system_settings("accessibility".to_string())
            {
                report(app, "Couldn't open Accessibility settings.", &error.message);
            }
        }
    }
    refresh(app);
}

/// Show and focus the main window, optionally on a tab (SET-01, GLB-02).
pub fn open_main(app: &AppHandle, tab: Option<&str>, section: Option<&str>, path: Option<&str>) {
    hide_popover(app);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    if let Some(tab) = tab {
        let _ = app.emit_to(
            MAIN_WINDOW,
            NAVIGATE_EVENT,
            Navigate {
                tab: tab.to_string(),
                section: section.map(str::to_string),
                path: path.map(str::to_string),
            },
        );
    }
}

fn toggle_bypass(app: &AppHandle) {
    let state = app.state::<AppState>();
    let snapshot = match state.correction.lock() {
        Ok(mut control) => {
            let bypassed = !control.snapshot().bypassed;
            control.set_bypass(bypassed)
        }
        Err(_) => return,
    };
    emit_correction(app, &snapshot);
}

/// Same state change as the Home Correction switch (`set_correction` with
/// `enabled` flipped). Like the switch, turning it on also starts the
/// system-audio path when it is idle.
fn toggle_correction(app: &AppHandle) {
    let state = app.state::<AppState>();
    let enabled = match state.correction.lock() {
        Ok(control) => !control.is_enabled(),
        Err(_) => return,
    };
    match crate::correction_commands::set_correction_enabled(app, enabled) {
        Ok(_) => {
            if enabled
                && crate::host_commands::live_correction_supported()
                && !crate::live_tap_running(&state)
            {
                spawn_processing(app, true);
            }
        }
        Err(message) => report(app, "Couldn't change Correction.", &message),
    }
}

/// GLB-16 through the same `start_audio`/`stop_audio` commands the UI uses.
/// A refused start (for example System Audio Recording denied) stays off and
/// offers the Permissions page.
fn spawn_processing(app: &AppHandle, on: bool) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = if on {
            crate::start_audio(app.clone(), app.state()).await
        } else {
            crate::stop_audio(app.clone(), app.state())
        };
        let Err(error) = result else {
            return;
        };
        let message = error.message;
        if !on {
            report(&app, "Couldn't stop processing.", &message);
            return;
        }
        let handle = app.clone();
        app.dialog()
            .message(format!(
                "{message}\n\nNeutrafi needs System Audio Recording access to process sound."
            ))
            .title("Couldn't start processing")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Open Permissions".to_string(),
                "Close".to_string(),
            ))
            .show(move |open| {
                if open {
                    open_main(&handle, Some("settings"), Some("permissions"), None);
                }
            });
    });
}

/// The active room profile's saved targets as menu choices, and the one its
/// correction is designed toward.
async fn saved_targets(
    app: &AppHandle,
    active: Option<String>,
) -> Option<(Vec<Choice>, Option<String>)> {
    let store = app.state::<ProfileStore>().inner().clone();
    let profile = tauri::async_runtime::spawn_blocking(move || store.get(&active?).ok())
        .await
        .ok()??;
    let nf_profile::Correction::Room(room) = profile.correction else {
        return None;
    };
    let targets = room
        .saved_targets
        .iter()
        .enumerate()
        .map(|(index, saved)| Choice {
            id: index.to_string(),
            name: saved.name.clone(),
        })
        .collect();
    let active = room.target.as_ref().and_then(|target| {
        room.saved_targets
            .iter()
            .position(|saved| &saved.target == target)
            .map(|index| index.to_string())
    });
    Some((targets, active))
}

/// Redesign the active room correction toward a saved target from the same
/// measurement, as the Sound page does, and load it into the Correction stage.
async fn apply_saved_target(app: &AppHandle, index: String) -> Result<(), String> {
    let store = app.state::<ProfileStore>().inner().clone();
    let (profile_id, target) = tauri::async_runtime::spawn_blocking(move || {
        let id = store
            .active_id()
            .map_err(|error| error.to_string())?
            .ok_or("No profile is active.")?;
        let profile = store.get(&id).map_err(|error| error.to_string())?;
        let nf_profile::Correction::Room(room) = profile.correction else {
            return Err("The active profile has no room correction.".to_string());
        };
        let target = index
            .parse::<usize>()
            .ok()
            .and_then(|index| room.saved_targets.get(index))
            .ok_or("That saved target no longer exists.")?
            .target
            .clone();
        Ok::<_, String>((id, target))
    })
    .await
    .map_err(|error| format!("profile worker failed: {error}"))??;
    crate::room_commands::room_apply_target(
        profile_id,
        target,
        app.clone(),
        app.state(),
        app.state(),
    )
    .await
    .map_err(|error| error.message().to_string())?;
    if let Ok(control) = app.state::<AppState>().correction.lock() {
        emit_correction(app, &control.snapshot());
    }
    let _ = app.emit(PROFILE_EVENT, ());
    refresh(app);
    Ok(())
}

/// HOM-01: activate the profile and load it into the Correction stage through
/// the shared profile activation, so the same `correction://changed` event fires.
pub async fn apply_profile(app: &AppHandle, id: String) -> Result<(), CommandError> {
    let store = app.state::<ProfileStore>().inner().clone();
    crate::activate_profile(app, store, id).await.map(|_| ())
}

/// Run an output command. Choosing an output can activate that device's
/// default profile, so tell the main window when the active profile moved.
fn output_change<F, Fut>(app: AppHandle, failure: &'static str, change: F)
where
    F: FnOnce(AppHandle) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), String>> + Send,
{
    tauri::async_runtime::spawn(async move {
        let before = active_profile_id(&app).await;
        if let Err(message) = change(app.clone()).await {
            report(&app, failure, &message);
        }
        if active_profile_id(&app).await != before {
            let _ = app.emit(PROFILE_EVENT, ());
        }
        refresh(&app);
    });
}

async fn active_profile_id(app: &AppHandle) -> Option<String> {
    let store = app.state::<ProfileStore>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list().ok()?.active_id)
        .await
        .ok()
        .flatten()
}

/// HOM-09: the same mute the volume keys toggle (hardware when the output has
/// one, else Neutrafi's software mute).
fn toggle_mute(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let worker = app.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            crate::volume_control::apply_toggle_mute(&worker)
        })
        .await;
        match result {
            Ok(Ok(_)) => crate::osd::poke(),
            Ok(Err(error)) => report(&app, "Couldn't change mute.", &error.message),
            Err(error) => report(&app, "Couldn't change mute.", &error.to_string()),
        }
        refresh(&app);
    });
}

fn report(app: &AppHandle, title: &str, message: &str) {
    app.dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .show(|_| {});
}

/// A phone survey or a room measurement is in progress.
fn survey_running() -> bool {
    crate::remote_commands::survey_active() || crate::measure_commands::measuring()
}

/// GLB-12: confirm only while surveying; live audio stops in
/// [`on_run_event`] before the process ends.
pub(crate) fn request_quit(app: &AppHandle) {
    if !survey_running() {
        app.exit(0);
        return;
    }
    let handle = app.clone();
    app.dialog()
        .message("A survey is running. Quit and lose this draft?")
        .title("Quit Neutrafi")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".to_string(),
            "Cancel".to_string(),
        ))
        .show(move |quit| {
            if quit {
                handle.exit(0);
            }
        });
}

// ---------------------------------------------------------------------------
// Popover
// ---------------------------------------------------------------------------

fn create_popover(app: &AppHandle) -> tauri::Result<()> {
    let (width, height) = POPOVER_SIZE;
    let window = WebviewWindowBuilder::new(
        app,
        POPOVER_WINDOW,
        WebviewUrl::App("index.html?view=popover".into()),
    )
    .title("Neutrafi")
    .inner_size(width, height)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible_on_all_workspaces(true)
    .visible(false)
    .focused(false)
    .transparent(true)
    .build()?;
    crate::glass::apply(&window, crate::glass::Glass::Popover);
    // A non-activating panel, so it also shows over other apps' full-screen Spaces.
    #[cfg(target_os = "macos")]
    // SAFETY: `window` is the live popover window built just above. nf_panel_convert changes its
    // class and style on the main thread, where setup runs, and keeps no pointer.
    unsafe {
        nf_panel_convert(window.ns_window()?, true)
    };
    Ok(())
}

#[cfg(target_os = "macos")]
extern "C" {
    fn nf_panel_convert(window: *mut std::ffi::c_void, takes_keys: bool);
    fn nf_panel_show_key(window: *mut std::ffi::c_void);
}

fn on_tray_event(app: &AppHandle, event: TrayIconEvent) {
    match event {
        TrayIconEvent::Click {
            rect,
            button: MouseButton::Left,
            button_state,
            ..
        } => {
            // macOS menu-bar items act on mouse down, Windows tray icons on up.
            let wanted = if cfg!(target_os = "macos") {
                MouseButtonState::Down
            } else {
                MouseButtonState::Up
            };
            if button_state == wanted {
                toggle_popover(app, rect);
            }
        }
        TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => open_main(app, None, None, None),
        _ => {}
    }
}

fn toggle_popover(app: &AppHandle, icon_rect: tauri::Rect) {
    let Some(window) = app.get_webview_window(POPOVER_WINDOW) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        hide_popover(app);
        return;
    }
    let recently_hidden = app.try_state::<Tray>().is_some_and(|tray| {
        tray.popover_hidden_at
            .lock()
            .ok()
            .and_then(|at| *at)
            .is_some_and(|at| at.elapsed() < REOPEN_GUARD)
    });
    if recently_hidden {
        return;
    }
    if let Some(position) = popover_position(app, icon_rect) {
        let _ = window.set_position(position);
    }
    // set_focus would activate Neutrafi, which leaves a full-screen Space.
    #[cfg(target_os = "macos")]
    if let Ok(ns_window) = window.ns_window() {
        // SAFETY: `ns_window` comes from `window`, which is alive here. Tray click events are
        // delivered on the main thread, where the AppKit calls are made.
        unsafe { nf_panel_show_key(ns_window) };
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit_to(POPOVER_WINDOW, POPOVER_SHOWN_EVENT, ());
}

fn popover_position(app: &AppHandle, icon_rect: tauri::Rect) -> Option<PhysicalPosition<i32>> {
    let monitors = app.available_monitors().ok()?;
    // The icon rect is physical on macOS and Windows; scale 1 is a no-op.
    let position = icon_rect.position.to_physical::<i32>(1.0);
    let size = icon_rect.size.to_physical::<i32>(1.0);
    let icon = PxRect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    let (cx, cy) = (icon.x + icon.width / 2, icon.y + icon.height / 2);
    let monitor = monitors
        .iter()
        .find(|monitor| {
            let (origin, size) = (monitor.position(), monitor.size());
            cx >= origin.x
                && cx < origin.x + size.width as i32
                && cy >= origin.y
                && cy < origin.y + size.height as i32
        })
        .or_else(|| monitors.first())?;
    let area = monitor.work_area();
    let work = PxRect {
        x: area.position.x,
        y: area.position.y,
        width: area.size.width as i32,
        height: area.size.height as i32,
    };
    let scale = monitor.scale_factor();
    let width = (POPOVER_SIZE.0 * scale).round() as i32;
    let height = (POPOVER_SIZE.1 * scale).round() as i32;
    let gap = (geometry::GAP as f64 * scale).round() as i32;
    let margin = (geometry::MARGIN as f64 * scale).round() as i32;
    let (x, y) = popover_origin(icon, work, width, height, gap, margin);
    Some(PhysicalPosition::new(x, y))
}

fn hide_popover(app: &AppHandle) {
    let Some(window) = app.get_webview_window(POPOVER_WINDOW) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        if let Some(tray) = app.try_state::<Tray>() {
            if let Ok(mut at) = tray.popover_hidden_at.lock() {
                *at = Some(Instant::now());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Window and app lifecycle
// ---------------------------------------------------------------------------

/// The main window's close button hides it to the tray (interface spec, Windows
/// and Linux main window); the popover hides when it loses focus (HOM-18).
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    match (window.label(), event) {
        (MAIN_WINDOW, WindowEvent::CloseRequested { api, .. }) => {
            // Without a tray there is no way back to a hidden window, so the
            // close button keeps quitting.
            if app.try_state::<Tray>().is_some() {
                api.prevent_close();
                let _ = window.hide();
            }
        }
        (POPOVER_WINDOW, WindowEvent::Focused(false)) => hide_popover(app),
        _ => {}
    }
}

pub fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        // Hidden windows keep the app alive in the tray; only an explicit
        // Quit (`app.exit`, which carries a code) ends it.
        RunEvent::ExitRequested {
            code: None, api, ..
        } if app.try_state::<Tray>().is_some() => api.prevent_exit(),
        // Quit menu, tray Quit or ⌘Q: stop the live tap so system playback is
        // restored before the process ends (GLB-12 fail-open).
        RunEvent::Exit => {
            let _ = crate::stop_audio(app.clone(), app.state());
            device_commands::stop_group_on_exit(app);
            crate::output_fallback::unmute_on_exit(app);
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => open_main(app, None, None, None),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Commands for the popover window
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn tray_popover_hide(app: AppHandle) {
    hide_popover(&app);
}

#[tauri::command]
pub fn tray_open_main(
    app: AppHandle,
    tab: Option<String>,
    section: Option<String>,
    path: Option<String>,
) {
    open_main(&app, tab.as_deref(), section.as_deref(), path.as_deref());
}

#[tauri::command]
pub async fn tray_apply_profile(app: AppHandle, id: String) -> Result<(), CommandError> {
    apply_profile(&app, id).await
}
