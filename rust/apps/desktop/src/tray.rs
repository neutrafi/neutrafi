//! System tray icon: macOS menu bar, Windows notification area, Linux
//! AppIndicator. Every platform shows the same native menu on click, because
//! Linux AppIndicator delivers no click events, only menu activations.

use crate::correction_commands::{emit_correction, CorrectionSnapshot};
use crate::AppState;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, AppHandle, Manager, Wry};

/// The tray's bypass check item, kept so correction changes from any source
/// (UI, phone, plugin) can update its tick.
pub struct TrayBypass(CheckMenuItem<Wry>);

pub fn install(app: &App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Neutrafi", true, None::<&str>)?;
    let bypass = CheckMenuItem::with_id(
        app,
        "bypass",
        "Bypass correction",
        true,
        false,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit Neutrafi", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &bypass, &separator, &quit])?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Neutrafi")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "bypass" => toggle_bypass(app),
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(TrayBypass(bypass));
    Ok(())
}

/// Mirror the current bypass state into the tray tick.
pub fn sync(app: &AppHandle, snapshot: &CorrectionSnapshot) {
    if let Some(item) = app.try_state::<TrayBypass>() {
        let _ = item.0.set_checked(snapshot.bypassed);
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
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
