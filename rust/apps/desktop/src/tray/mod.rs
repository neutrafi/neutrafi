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

    if let Ok(control) = handle.state::<AppState>().correction.lock() {
        clip::watch(handle.clone(), control.clip_counter());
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
    // Only the mute item shows volume state; a drag sends 30 levels a second.
    let volume_listener = handle.clone();
    let shown_mute = Mutex::new(None);
    handle.listen_any(crate::volume_control::VOLUME_EVENT, move |event| {
        let muted = serde_json::from_str::<serde_json::Value>(event.payload())
            .ok()
            .and_then(|change| change["muted"].as_bool());
        let mut shown = shown_mute
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *shown != muted {
            *shown = muted;
            refresh(&volume_listener);
        }
    });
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
    // On macOS app levels work only while audio runs.
    device_commands::emit_apps_changed(app);
    refresh(app);
    // Software volume reaches the output only while audio runs. On a worker:
    // callers may hold the live lock.
    let volume_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::volume_control::emit_current_from_watcher(&volume_app);
    });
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
        let main_app = app.clone();
        // One piece of work on the main thread, so no other rebuild and no menu
        // click comes between the check, the new menu and the kept state.
        let posted = app.run_on_main_thread(move || {
            let tray = main_app.state::<Tray>();
            if tray.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            if let Err(error) = apply(&main_app, &tray, state) {
                tracing::warn!("Neutrafi tray refresh failed: {error}");
            }
        });
        if let Err(error) = posted {
            tracing::warn!("Neutrafi tray refresh failed: {error}");
        }
    });
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

mod outputs;
use outputs::{apply, gather};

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

mod close_notice;
pub use close_notice::*;
mod popover;
pub use popover::*;

#[cfg(target_os = "macos")]
extern "C" {
    fn nf_tray_watch_appearance(
        status_item: *mut std::ffi::c_void,
        callback: extern "C" fn(bool),
    ) -> bool;
    fn nf_tray_accept_press(status_item: *mut std::ffi::c_void, callback: extern "C" fn());
}

mod menu;
pub use menu::*;

#[cfg(target_os = "macos")]
extern "C" {
    fn nf_panel_convert(window: *mut std::ffi::c_void, takes_keys: bool);
    fn nf_panel_show_key(window: *mut std::ffi::c_void);
}
