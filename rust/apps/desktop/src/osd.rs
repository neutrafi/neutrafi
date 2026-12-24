//! Neutrafi's volume on-screen display: a small transparent window (`osd`)
//! that shows on a volume-key action and hides 1.5 s after the last one. It
//! never takes focus or activates Neutrafi. The React view
//! (`index.html?view=osd`) renders from `volume://changed`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{
    App, AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

pub const LABEL: &str = "osd";
const WIDTH: f64 = 240.0;
const HEIGHT: f64 = 64.0;
/// Gap between the OSD and the bottom of the monitor's work area, logical px.
const BOTTOM_GAP: f64 = 90.0;
const HIDE_AFTER: Duration = Duration::from_millis(1500);
/// The view fades its content over this time before the window hides.
pub const FADE_EVENT: &str = "volume://fade";
const FADE_AFTER: Duration = Duration::from_millis(200);
/// A short error message shown in place of the volume for one display.
pub const NOTICE_EVENT: &str = "volume://notice";

static POKE: OnceLock<Sender<()>> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(true);

#[cfg(target_os = "macos")]
extern "C" {
    fn nf_panel_convert(window: *mut std::ffi::c_void, takes_keys: bool);
    fn nf_osd_configure(window: *mut std::ffi::c_void);
    fn nf_osd_show(window: *mut std::ffi::c_void);
    fn nf_osd_hide(window: *mut std::ffi::c_void);
}

/// Create the hidden OSD window and its show/hide thread. Call from setup
/// (main thread).
pub fn install(app: &App) -> tauri::Result<()> {
    set_enabled(crate::config::manager(app.handle()).config().hud.osd);
    let window =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html?view=osd".into()))
            .title("Neutrafi volume")
            .inner_size(WIDTH, HEIGHT)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            .focused(false)
            .focusable(false)
            .visible(false)
            .build()?;
    // GTK has no window to change until the first show and tao aborts, so Linux
    // sets this in `show`.
    #[cfg(not(target_os = "linux"))]
    window.set_ignore_cursor_events(true)?;
    crate::glass::apply(&window, crate::glass::Glass::Osd);
    // A panel, so it also shows over other apps' full-screen Spaces.
    #[cfg(target_os = "macos")]
    // SAFETY: `window` is the live OSD window built just above, and the shim uses its NSWindow
    // pointer only on this thread. Setup runs on the main thread, where AppKit windows are used.
    unsafe {
        nf_panel_convert(window.ns_window()?, false);
        nf_osd_configure(window.ns_window()?)
    };
    // A hidden OSD must not keep the app alive once the main window is gone.
    if let Some(main) = app.get_webview_window("main") {
        let osd = window.clone();
        main.on_window_event(move |event| {
            if let WindowEvent::Destroyed = event {
                let _ = osd.destroy();
            }
        });
    }

    let (sender, receiver) = mpsc::channel::<()>();
    let _ = POKE.set(sender);
    let handle = app.handle().clone();
    std::thread::Builder::new()
        .name("neutrafi-osd".into())
        .spawn(move || {
            follow_pokes(
                &receiver,
                (HIDE_AFTER, FADE_AFTER),
                || show(&handle),
                || {
                    let _ = handle.emit(FADE_EVENT, ());
                },
                || hide(&handle),
            );
        })?;
    Ok(())
}

/// Show the display at a poke, and fade and hide it once no other poke came for
/// the first of the two times. The fade takes the second one, and a poke during
/// it shows the display again.
fn follow_pokes(
    pokes: &Receiver<()>,
    (hide_after, fade_after): (Duration, Duration),
    show: impl Fn(),
    fade: impl Fn(),
    hide: impl Fn(),
) {
    while pokes.recv().is_ok() {
        loop {
            show();
            while pokes.recv_timeout(hide_after).is_ok() {}
            fade();
            if pokes.recv_timeout(fade_after).is_err() {
                break;
            }
        }
        hide();
    }
}

/// Turn the volume display on or off. A volume change does not show it while off.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// Show `message` in the volume display for a moment: a volume key or a
/// shortcut that failed. Nothing shows while the volume display is off.
pub fn notify_error(app: &AppHandle, message: &str) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let _ = app.emit(NOTICE_EVENT, message);
    poke();
}

/// Show the OSD (or keep it up) after a volume change.
pub fn poke() {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if let Some(sender) = POKE.get() {
        let _ = sender.send(());
    }
}

/// Top-left corner, physical px: bottom-centre of `work`, `gap` above its bottom.
fn origin(work: (i32, i32, u32, u32), size: (u32, u32), gap: u32) -> (i32, i32) {
    let (x, y, width, height) = work;
    let left = x + (width as i32 - size.0 as i32) / 2;
    let top = y + height as i32 - size.1 as i32 - gap as i32;
    (left, top.max(y))
}

fn place(app: &AppHandle, window: &WebviewWindow) {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let scale = monitor.scale_factor();
    let _ = window.set_size(LogicalSize::new(WIDTH, HEIGHT));
    let area = monitor.work_area();
    let size = (
        (WIDTH * scale).round() as u32,
        (HEIGHT * scale).round() as u32,
    );
    let (left, top) = origin(
        (
            area.position.x,
            area.position.y,
            area.size.width,
            area.size.height,
        ),
        size,
        (BOTTOM_GAP * scale).round() as u32,
    );
    let _ = window.set_position(PhysicalPosition::new(left, top));
}

fn show(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    place(app, &window);
    #[cfg(target_os = "macos")]
    {
        let target = window.clone();
        let _ = app.run_on_main_thread(move || {
            if let Ok(ns_window) = target.ns_window() {
                // SAFETY: `ns_window` comes from `target`, a clone moved into this closure, so the
                // NSWindow lives for the call. run_on_main_thread runs the closure on the main
                // thread.
                unsafe { nf_osd_show(ns_window) };
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window.show();
    #[cfg(target_os = "linux")]
    let _ = window.set_ignore_cursor_events(true);
}

fn hide(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        let target = window.clone();
        let _ = app.run_on_main_thread(move || {
            if let Ok(ns_window) = target.ns_window() {
                // SAFETY: `ns_window` comes from `target`, a clone moved into this closure, so the
                // NSWindow lives for the call. run_on_main_thread runs the closure on the main
                // thread.
                unsafe { nf_osd_hide(ns_window) };
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window.hide();
}

#[cfg(test)]
mod tests {
    use super::{follow_pokes, mpsc, origin, Duration};

    #[test]
    fn a_change_during_the_fade_shows_the_display_and_hides_it_again() {
        let (poke, pokes) = mpsc::channel();
        let (seen, steps) = mpsc::channel();
        poke.send(()).unwrap();
        std::thread::spawn(move || {
            let step = |name| seen.send(name).unwrap();
            let second = std::cell::Cell::new(Some(()));
            follow_pokes(
                &pokes,
                (Duration::ZERO, Duration::ZERO),
                || step("show"),
                || {
                    step("fade");
                    if second.take().is_some() {
                        poke.send(()).unwrap();
                    }
                },
                || step("hide"),
            );
        });
        for expected in ["show", "fade", "show", "fade", "hide"] {
            let step = steps.recv_timeout(Duration::from_secs(5));
            assert_eq!(step, Ok(expected));
        }
    }

    #[test]
    fn sits_bottom_centre_above_the_gap() {
        // 1440x875 work area at 2x, OSD 480x128, gap 180.
        assert_eq!(origin((0, 50, 2880, 1750), (480, 128), 180), (1200, 1492));
        // A secondary monitor to the left keeps its own origin.
        assert_eq!(origin((-1920, 0, 1920, 1080), (240, 64), 90), (-1080, 926));
        // Never above the work area on a tiny screen.
        assert_eq!(origin((0, 0, 200, 100), (240, 64), 90), (-20, 0));
    }
}
