use super::{
    apply_profile, close_to_tray, device_commands, geometry, open_main, popover_origin, AppHandle,
    CommandError, Emitter, Instant, Manager, MouseButton, MouseButtonState, PhysicalPosition,
    PxRect, RunEvent, Tray, TrayIconEvent, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent,
    MAIN_WINDOW, POPOVER_SHOWN_EVENT, POPOVER_SIZE, POPOVER_WINDOW, REOPEN_GUARD,
};
#[cfg(target_os = "macos")]
use super::{nf_panel_convert, nf_panel_show_key, nf_tray_accept_press};
#[cfg(target_os = "macos")]
use tauri::tray::TrayIcon;
#[cfg(target_os = "macos")]
use tauri::Wry;

/// The app, for the status item's AppKit callbacks. Set by `watch_appearance`.
#[cfg(target_os = "macos")]
pub(super) static CALLBACK_APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// Make the status button answer VoiceOver, Voice Control and Switch Control
/// presses by opening the popover, as a left click does. Mouse clicks never
/// reach this action; see `nf_tray_accept_press`.
#[cfg(target_os = "macos")]
pub(super) fn accept_press(icon: &TrayIcon<Wry>) {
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

pub(super) fn create_popover(app: &AppHandle) -> tauri::Result<()> {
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

pub(super) fn on_tray_event(app: &AppHandle, event: TrayIconEvent) {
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

pub(super) fn toggle_popover(app: &AppHandle, icon_rect: tauri::Rect) {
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

pub(super) fn popover_position(
    app: &AppHandle,
    icon_rect: tauri::Rect,
) -> Option<PhysicalPosition<i32>> {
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

pub(super) fn hide_popover(app: &AppHandle) {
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
                close_to_tray(app, window);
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
