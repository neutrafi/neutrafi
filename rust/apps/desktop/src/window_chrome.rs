//! The main window's title bar preferences: one place that turns the
//! `[window]` config into window decorations and the button layout the UI
//! draws. On macOS the window owns the real traffic lights; the other systems
//! draw the buttons in the page.

use crate::config::{TitleBarMode, WindowButtons, WindowConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

/// The main window has its own button layout that the UI reads and listens to.
pub const WINDOW_CHROME_EVENT: &str = "window://chrome";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowButton {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowChromeState {
    pub title_bar: TitleBarMode,
    pub policy: WindowButtons,
    pub left: Vec<WindowButton>,
    pub right: Vec<WindowButton>,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOs {
    Windows,
    Linux,
    Macos,
}

const DEFAULT_RIGHT: [WindowButton; 3] = [
    WindowButton::Minimize,
    WindowButton::Maximize,
    WindowButton::Close,
];
const LEFT_ALL: [WindowButton; 3] = [
    WindowButton::Close,
    WindowButton::Minimize,
    WindowButton::Maximize,
];

fn parse_side(side: &str) -> Vec<WindowButton> {
    let mut buttons = Vec::new();
    for name in side.split(',') {
        let button = match name.trim() {
            "minimize" => WindowButton::Minimize,
            "maximize" => WindowButton::Maximize,
            "close" => WindowButton::Close,
            // icon, menu, appmenu, spacer and anything unknown are ignored.
            _ => continue,
        };
        if !buttons.contains(&button) {
            buttons.push(button);
        }
    }
    buttons
}

/// GTK's own value when the desktop sets none.
const GTK_BUILT_IN_LAYOUT: &str = "menu:close";

/// Parse GTK's `gtk-decoration-layout` value. No setting at all, which GTK
/// reports as its built-in value, means minimise, maximise and close on the
/// right.
pub fn parse_gtk_layout(layout: Option<&str>) -> (Vec<WindowButton>, Vec<WindowButton>) {
    let sides = layout
        .filter(|layout| *layout != GTK_BUILT_IN_LAYOUT)
        .and_then(|layout| layout.split_once(':'));
    let Some((left, right)) = sides else {
        return (Vec::new(), DEFAULT_RIGHT.to_vec());
    };
    (parse_side(left), parse_side(right))
}

/// Resolve the configured button policy for one OS. `left` and `right` put
/// all three buttons on that side; auto follows each platform's convention.
pub fn layout_for(
    os: FrameOs,
    policy: WindowButtons,
    gtk_layout: Option<&str>,
) -> (Vec<WindowButton>, Vec<WindowButton>) {
    match policy {
        WindowButtons::Left => (LEFT_ALL.to_vec(), Vec::new()),
        WindowButtons::Right => (Vec::new(), DEFAULT_RIGHT.to_vec()),
        WindowButtons::Auto => match os {
            FrameOs::Windows => (Vec::new(), DEFAULT_RIGHT.to_vec()),
            FrameOs::Macos => (LEFT_ALL.to_vec(), Vec::new()),
            FrameOs::Linux => parse_gtk_layout(gtk_layout),
        },
    }
}

fn frame_os() -> FrameOs {
    #[cfg(target_os = "windows")]
    {
        FrameOs::Windows
    }
    #[cfg(target_os = "linux")]
    {
        FrameOs::Linux
    }
    #[cfg(target_os = "macos")]
    {
        FrameOs::Macos
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        FrameOs::Linux
    }
}

#[cfg(target_os = "linux")]
static GTK_DECORATION_LAYOUT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg(target_os = "linux")]
fn current_gtk_layout() -> Option<String> {
    GTK_DECORATION_LAYOUT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

#[cfg(not(target_os = "linux"))]
fn current_gtk_layout() -> Option<String> {
    None
}

fn state_for(config: &WindowConfig, gtk_layout: Option<&str>) -> WindowChromeState {
    let (left, right) = if config.title_bar == TitleBarMode::System {
        // With the native title bar our buttons are gone and `buttons` has no effect.
        (Vec::new(), Vec::new())
    } else {
        layout_for(frame_os(), config.buttons, gtk_layout)
    };
    WindowChromeState {
        title_bar: config.title_bar,
        policy: config.buttons,
        left,
        right,
    }
}

fn emit_state(app: &AppHandle) {
    let config = crate::config::manager(app).config().window;
    let state = state_for(&config, current_gtk_layout().as_deref());
    let _ = app.emit(WINDOW_CHROME_EVENT, &state);
}

#[cfg(target_os = "linux")]
extern "C" {
    fn gdk_wayland_window_announce_csd(window: *mut std::ffi::c_void);
    fn gdk_wayland_window_announce_ssd(window: *mut std::ffi::c_void);
}

#[cfg(target_os = "linux")]
fn update_wayland_decorations(gtk_window: &gtk::ApplicationWindow, decorated: bool) {
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::*;

    gtk_window.set_decorated(decorated);
    if let Some(gdk_window) = gtk_window.window() {
        let raw_pointer: *mut gtk::gdk::ffi::GdkWindow = gdk_window.to_glib_none().0;
        let raw = raw_pointer.cast::<std::ffi::c_void>();
        // SAFETY: callers reach this only on the Wayland backend (see
        // `apply_linux_chrome`) and on the GTK main thread, which GTK requires.
        // `gdk_window` is a counted reference that stays alive for this block,
        // so `raw` is a valid `GdkWindow*`. The GDK announce functions take a
        // `GdkWindow*` and are defined only for Wayland windows.
        unsafe {
            if decorated {
                gdk_wayland_window_announce_ssd(raw);
            } else {
                gdk_wayland_window_announce_csd(raw);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn apply_linux_chrome(app: &AppHandle, window: &tauri::WebviewWindow, decorated: bool) {
    let window = window.clone();
    let handle = app.clone();
    let _ = handle.run_on_main_thread(move || {
        use gtk::prelude::*;

        let Ok(gtk_window) = window.gtk_window() else {
            return;
        };
        let is_wayland = gtk::gdk::Display::default()
            .map(|display| display.backend().is_wayland())
            .unwrap_or(false);
        if is_wayland {
            // Keep one client-side titlebar widget for the window's whole life.
            // GTK recreates the Wayland surface if the titlebar changes after
            // realise, which leaves WebKit blank; announcing CSD/SSD switches
            // decorations without touching the surface.
            if gtk_window.titlebar().is_none() {
                let titlebar = gtk::EventBox::new();
                gtk_window.set_titlebar(Some(&titlebar));
                titlebar.show();
            }
            if gtk_window.window().is_none() {
                gtk_window.set_decorated(false);
                gtk_window.connect_realize(move |window| {
                    update_wayland_decorations(window, decorated);
                });
            } else {
                update_wayland_decorations(&gtk_window, decorated);
            }
        } else {
            gtk_window.set_decorated(decorated);
        }
    });
}

/// Apply `[window]` to the main window. Called at startup before the window is
/// first shown, and again for every live config reload or Settings save.
pub fn apply(app: &AppHandle, config: &WindowConfig) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let decorated = config.title_bar == TitleBarMode::System;
        #[cfg(target_os = "windows")]
        {
            if let Err(error) = window.set_decorations(decorated) {
                tracing::warn!("Could not update the main window title bar: {error}");
            }
            // The system title bar keeps Windows' own frame and tao's
            // undecorated shadow. Our own title bar turns that shadow off:
            // tao only reserves the invisible resize ring while it is on,
            // and nothing paints the ring, so the desktop shows through an
            // 11 px gap around the page. The DWM frame in window_edge then
            // draws the shadow back outside the window.
            if let Err(error) = window.set_shadow(decorated) {
                tracing::warn!("Could not update the main window shadow: {error}");
            }
            crate::window_edge::apply(&window, decorated);
        }
        #[cfg(target_os = "linux")]
        apply_linux_chrome(app, &window, decorated);
        emit_state(app);
    }
    #[cfg(target_os = "macos")]
    {
        let system = config.title_bar == TitleBarMode::System;
        let right = !system && config.buttons == WindowButtons::Right;
        let apply = move |window: tauri::WebviewWindow, system: bool, right: bool| {
            extern "C" {
                fn nf_window_chrome_apply(
                    window: *mut std::ffi::c_void,
                    system_title_bar: bool,
                    buttons_right: bool,
                );
            }
            match window.ns_window() {
                // SAFETY: `pointer` is the NSWindow that tauri returned for `window` just now, and
                // the shim uses it only on this thread. `apply` runs on the main thread: either the
                // caller checked nf_window_chrome_is_main, or the closure went through
                // run_on_main_thread.
                Ok(pointer) => unsafe { nf_window_chrome_apply(pointer, system, right) },
                Err(error) => tracing::warn!("Could not update the main window title bar: {error}"),
            }
        };
        extern "C" {
            fn nf_window_chrome_is_main() -> bool;
        }
        // SAFETY: the shim takes no pointers and returns whether the current thread is the main
        // thread.
        if unsafe { nf_window_chrome_is_main() } {
            apply(window.clone(), system, right);
        } else {
            let _ = app.run_on_main_thread(move || apply(window.clone(), system, right));
        }
        emit_state(app);
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = (window, config);
    }
}

#[cfg(target_os = "linux")]
fn install_gtk_watch(app: &AppHandle) {
    use gtk::prelude::*;

    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    let layout = settings
        .gtk_decoration_layout()
        .map(|value| value.to_string());
    *GTK_DECORATION_LAYOUT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = layout;
    let handle = app.clone();
    settings.connect_gtk_decoration_layout_notify(move |settings| {
        let layout = settings
            .gtk_decoration_layout()
            .map(|value| value.to_string());
        *GTK_DECORATION_LAYOUT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = layout;
        emit_state(&handle);
    });
}

/// Install the Linux settings watcher and apply the preferences once at startup.
pub fn install(app: &AppHandle) {
    #[cfg(target_os = "linux")]
    install_gtk_watch(app);
    let config = crate::config::manager(app).config().window;
    apply(app, &config);
}

#[tauri::command]
pub fn window_chrome_state(app: AppHandle) -> WindowChromeState {
    let config = crate::config::manager(&app).config().window;
    state_for(&config, current_gtk_layout().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gtk_decoration_layout_examples() {
        use WindowButton::{Close, Maximize, Minimize};
        assert_eq!(
            parse_gtk_layout(Some("appmenu:close")),
            (vec![], vec![Close])
        );
        assert_eq!(
            parse_gtk_layout(Some("close,minimize,maximize:")),
            (vec![Close, Minimize, Maximize], vec![])
        );
        assert_eq!(
            parse_gtk_layout(Some("close:minimize,maximize")),
            (vec![Close], vec![Minimize, Maximize])
        );
        assert_eq!(parse_gtk_layout(Some(":")), (vec![], vec![]));
        assert_eq!(
            parse_gtk_layout(Some("menu:icon,spacer,minimize,close")),
            (vec![], vec![Minimize, Close])
        );
        for unset in [None, Some("menu:close")] {
            assert_eq!(
                parse_gtk_layout(unset),
                (vec![], vec![Minimize, Maximize, Close])
            );
        }
    }

    #[test]
    fn policy_positions_all_three_buttons_on_fixed_sides() {
        use WindowButton::{Close, Maximize, Minimize};
        for os in [FrameOs::Windows, FrameOs::Linux, FrameOs::Macos] {
            assert_eq!(
                layout_for(os, WindowButtons::Left, Some("minimize,maximize,close:")),
                (vec![Close, Minimize, Maximize], vec![])
            );
            assert_eq!(
                layout_for(os, WindowButtons::Right, Some(":")),
                (vec![], vec![Minimize, Maximize, Close])
            );
        }
    }

    #[test]
    fn auto_follows_each_platform_and_system_hides_our_buttons() {
        use WindowButton::{Close, Maximize, Minimize};
        assert_eq!(
            layout_for(FrameOs::Windows, WindowButtons::Auto, None),
            (vec![], vec![Minimize, Maximize, Close])
        );
        assert_eq!(
            layout_for(FrameOs::Macos, WindowButtons::Auto, None),
            (vec![Close, Minimize, Maximize], vec![])
        );
        assert_eq!(
            layout_for(FrameOs::Linux, WindowButtons::Auto, Some("close:")),
            (vec![Close], vec![])
        );
        assert_eq!(
            layout_for(FrameOs::Linux, WindowButtons::Auto, None),
            (vec![], vec![Minimize, Maximize, Close])
        );

        let config = WindowConfig {
            title_bar: TitleBarMode::System,
            buttons: WindowButtons::Left,
        };
        let state = state_for(&config, Some("close:"));
        assert!(state.left.is_empty());
        assert!(state.right.is_empty());
        assert_eq!(state.title_bar, TitleBarMode::System);
        assert_eq!(state.policy, WindowButtons::Left);
    }
}
