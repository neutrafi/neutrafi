//! System tray: macOS menu bar, Windows notification area, Linux AppIndicator.
//!
//! - macOS: left click toggles the Home popover, right click shows the menu.
//! - Windows: left click toggles the flyout, double click opens the main
//!   window, right click shows the menu.
//! - Linux: AppIndicator delivers no click events, only menu activations, so
//!   every click shows the native menu and no popover exists (interface spec §0.4).
//!
//! The menu is rebuilt from a [`model::TrayState`] snapshot whenever
//! correction, profile, output, processing or the device list changes. Menu
//! actions call the same functions as the matching UI commands, so every
//! window sees the same events (`correction://changed`, `profile://changed`,
//! `audio://changed`, `device://changed`).

mod geometry;
mod icon;
mod model;

use crate::correction_commands::{emit_correction, CorrectionSnapshot};
use crate::profile_store::ProfileStore;
use crate::{device_commands, AppState};
use geometry::{popover_origin, PxRect};
use model::{menu_entries, parse_action, Action, Choice, Entry, Mute, TrayState};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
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

struct Tray {
    icon: TrayIcon<Wry>,
    /// Last applied snapshot; the native menu is only rebuilt on change.
    last: Mutex<Option<TrayState>>,
    /// Newest refresh request. Older in-flight refreshes drop their result.
    generation: AtomicU64,
    popover_hidden_at: Mutex<Option<Instant>>,
    /// Colour app icon (Windows/Linux base image).
    app_icon: Option<Image<'static>>,
}

#[derive(Clone, Serialize)]
struct Navigate {
    tab: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    section: Option<String>,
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
    if let Some(image) = tray_image(app_icon.as_ref(), false) {
        builder = builder.icon(image);
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true);
    }
    let icon = builder.build(app)?;
    app.manage(Tray {
        icon,
        last: Mutex::new(None),
        generation: AtomicU64::new(0),
        popover_hidden_at: Mutex::new(None),
        app_icon,
    });

    if cfg!(any(target_os = "macos", target_os = "windows")) {
        if let Err(error) = create_popover(handle) {
            eprintln!("Neutrafi tray popover is unavailable: {error}");
        }
    }

    // Device add/remove/default/mute changes rebuild the Output submenu.
    if let Err(error) = device_commands::devices_watch_start(handle.clone()) {
        eprintln!(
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
            eprintln!("Neutrafi tray refresh failed: {error}");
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
        processing_supported: cfg!(target_os = "macos"),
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

    {
        let app_state = app.state::<AppState>();
        if let Ok(control) = app_state.correction.lock() {
            let snapshot = control.snapshot();
            state.correction_enabled = snapshot.settings.enabled;
            state.bypassed = snapshot.bypassed;
        }
        state.processing = crate::live_tap_running(&app_state);
    }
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
    let mut last = tray.last.lock().unwrap_or_else(|p| p.into_inner());
    if last.as_ref() == Some(&state) {
        return Ok(());
    }
    let badge_changed = last.as_ref().map(TrayState::needs_badge) != Some(state.needs_badge());
    let menu = build_menu(app, &menu_entries(&state))?;
    tray.icon.set_menu(Some(menu))?;
    tray.icon.set_tooltip(Some(state.tooltip()))?;
    if badge_changed {
        if let Some(image) = tray_image(tray.app_icon.as_ref(), state.needs_badge()) {
            tray.icon.set_icon(Some(image))?;
            #[cfg(target_os = "macos")]
            tray.icon.set_icon_as_template(true)?;
        }
    }
    *last = Some(state);
    Ok(())
}

/// macOS: a template waveform. Elsewhere: the colour app icon. Either with
/// the attention dot when `badge` is set.
fn tray_image(app_icon: Option<&Image<'static>>, badge: bool) -> Option<Image<'static>> {
    if cfg!(target_os = "macos") {
        let size = icon::TEMPLATE_SIZE;
        let mut rgba = icon::template_rgba(size);
        if badge {
            icon::add_badge(&mut rgba, size, size, true);
        }
        return Some(Image::new_owned(rgba, size, size));
    }
    let base = app_icon?;
    let (width, height) = (base.width(), base.height());
    let mut rgba = base.rgba().to_vec();
    if badge {
        icon::add_badge(&mut rgba, width, height, false);
    }
    Some(Image::new_owned(rgba, width, height))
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
        Action::Open => open_main(app, None, None),
        Action::Settings => open_main(app, Some("settings"), None),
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
                if let Err(message) = apply_profile(&app, id).await {
                    report(&app, "Couldn't switch profile.", &message);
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
    }
    refresh(app);
}

/// Show and focus the main window, optionally on a tab (SET-01, GLB-02).
pub fn open_main(app: &AppHandle, tab: Option<&str>, section: Option<&str>) {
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
    let result = match state.correction.lock() {
        Ok(mut control) => {
            let enabled = !control.is_enabled();
            control
                .set_enabled(enabled)
                .map(|snapshot| (enabled, snapshot))
        }
        Err(_) => return,
    };
    match result {
        Ok((enabled, snapshot)) => {
            emit_correction(app, &snapshot);
            if enabled && cfg!(target_os = "macos") && !crate::live_tap_running(&state) {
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
        let Err(message) = result else {
            return;
        };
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
                    open_main(&handle, Some("settings"), Some("permissions"));
                }
            });
    });
}

/// HOM-01: activate the profile and load it into the Correction stage through
/// `correction_apply_profile`, so the same `correction://changed` event fires.
pub async fn apply_profile(app: &AppHandle, id: String) -> Result<(), String> {
    let store = app.state::<ProfileStore>().inner().clone();
    let activate_id = id.clone();
    tauri::async_runtime::spawn_blocking(move || store.activate(&activate_id))
        .await
        .map_err(|error| format!("profile worker failed: {error}"))?
        .map_err(|error| error.to_string())?;
    crate::correction_commands::correction_apply_profile(id, app.state(), app.state(), app.clone())
        .await?;
    let _ = app.emit(PROFILE_EVENT, ());
    refresh(app);
    Ok(())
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
fn request_quit(app: &AppHandle) {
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
        } => open_main(app, None, None),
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
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => open_main(app, None, None),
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
pub fn tray_open_main(app: AppHandle, tab: Option<String>, section: Option<String>) {
    open_main(&app, tab.as_deref(), section.as_deref());
}

#[tauri::command]
pub async fn tray_apply_profile(app: AppHandle, id: String) -> Result<(), String> {
    apply_profile(&app, id).await
}
