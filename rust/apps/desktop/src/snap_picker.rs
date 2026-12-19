//! Windows 11 snap layout picker over our own maximize button.
//!
//! Windows shows the snap layouts flyout when the window under the pointer
//! answers `HTMAXBUTTON` to `WM_NCHITTEST`. The WebView draws our maximize
//! button, so an almost transparent layered child window sits exactly over it,
//! answers `HTMAXBUTTON`, forwards hover and pressed state to the UI and
//! toggles maximize on release. Windows 10 and other platforms keep the plain
//! button.

use crate::CommandError;
use std::sync::{Mutex, MutexGuard, OnceLock};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, HBRUSH, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TRACKMOUSEEVENT_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowRect, RegisterClassExW,
    SetLayeredWindowAttributes, SetWindowPos, HCURSOR, HICON, HTMAXBUTTON, HWND_TOP, LWA_ALPHA,
    MA_NOACTIVATE, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_SHOWWINDOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
    WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCPAINT, WM_PAINT, WNDCLASSEXW, WNDCLASS_STYLES, WS_CHILD,
    WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE,
};

pub const SNAP_STATE_EVENT: &str = "window://snap-state";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum SnapState {
    Idle,
    Hover,
    Pressed,
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct SnapRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

struct Picker {
    app: AppHandle,
    parent: isize,
    child: isize,
    hovered: bool,
    pressed: bool,
    tracking: bool,
}

static PICKER: Mutex<Option<Picker>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Picker>> {
    PICKER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn raw_hwnd(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

fn state_of(picker: &Picker) -> SnapState {
    if picker.pressed {
        SnapState::Pressed
    } else if picker.hovered {
        SnapState::Hover
    } else {
        SnapState::Idle
    }
}

fn announce(app: &AppHandle, state: SnapState) {
    let _ = app.emit(SNAP_STATE_EVENT, state);
}

fn destroy_child(picker: Picker) {
    if picker.hovered || picker.pressed {
        announce(&picker.app, SnapState::Idle);
    }
    let child = raw_hwnd(picker.child);
    // SAFETY: the child window was created by this module and is owned by the
    // state we just took out, so nothing else destroys it concurrently.
    let _ = unsafe { DestroyWindow(child) };
}

fn clear() {
    let old = lock().take();
    if let Some(picker) = old {
        destroy_child(picker);
    }
}

fn ensure_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: GetModuleHandleW(None) returns this process's module handle
        // and the class description is fully initialized before registration.
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else {
                return;
            };
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: WNDCLASS_STYLES(0),
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: HINSTANCE(module.0),
                hIcon: HICON(std::ptr::null_mut()),
                hCursor: HCURSOR(std::ptr::null_mut()),
                hbrBackground: HBRUSH(std::ptr::null_mut()),
                lpszMenuName: PCWSTR::null(),
                lpszClassName: w!("NeutrafiSnapPicker"),
                hIconSm: HICON(std::ptr::null_mut()),
            };
            let _ = RegisterClassExW(&class);
        }
    });
}

/// True on Windows 11 (build 22000 and later), where snap layouts exist.
fn windows_11() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        // SAFETY: ntdll is always loaded, RtlGetVersion has the documented
        // NTSTATUS RtlGetVersion(PRTL_OSVERSIONINFOW) signature and the
        // returned pointer is only called with a valid OSVERSIONINFOW.
        unsafe {
            let Ok(module) = GetModuleHandleW(w!("ntdll.dll")) else {
                return false;
            };
            let Some(proc) = GetProcAddress(module, windows::core::s!("RtlGetVersion")) else {
                return false;
            };
            let rtl_get_version: unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32 =
                std::mem::transmute(proc);
            let mut info = OSVERSIONINFOW {
                dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
                ..Default::default()
            };
            if rtl_get_version(&mut info) != 0 {
                return false;
            }
            info.dwMajorVersion >= 10 && info.dwBuildNumber >= 22000
        }
    })
}

fn cursor_inside(hwnd: HWND) -> bool {
    let mut point = POINT::default();
    let mut rect = RECT::default();
    // SAFETY: both output pointers are valid for the duration of the calls
    // and hwnd is our live child window.
    unsafe {
        if GetCursorPos(&mut point).is_err() || GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
    }
    point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
}

fn update_state(raw: isize, update: impl FnOnce(&mut Picker)) {
    let mut changed = None;
    {
        let mut guard = lock();
        if let Some(picker) = guard.as_mut().filter(|picker| picker.child == raw) {
            let before = state_of(picker);
            update(picker);
            let after = state_of(picker);
            if before != after {
                changed = Some((picker.app.clone(), after));
            }
        }
    }
    if let Some((app, state)) = changed {
        announce(&app, state);
    }
}

fn toggle_maximize(raw: isize) {
    let app = {
        let guard = lock();
        guard
            .as_ref()
            .filter(|picker| picker.child == raw)
            .map(|picker| picker.app.clone())
    };
    let Some(app) = app else {
        return;
    };
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let maximized = window.is_maximized().unwrap_or(false);
    let _ = if maximized {
        window.unmaximize()
    } else {
        window.maximize()
    };
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let raw = hwnd.0 as isize;
    match msg {
        // Windows shows the snap layouts flyout when the window under the
        // pointer reports the maximize caption button.
        WM_NCHITTEST => LRESULT(HTMAXBUTTON as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // The WebView paints the button; this window must never draw.
        WM_ERASEBKGND => LRESULT(1),
        WM_NCPAINT => LRESULT(0),
        WM_PAINT => {
            // SAFETY: hwnd is our window; BeginPaint initializes the paint
            // structure and EndPaint validates the update region.
            unsafe {
                let mut paint = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
            }
            LRESULT(0)
        }
        WM_NCMOUSEMOVE => {
            let mut track = false;
            {
                let mut guard = lock();
                if let Some(picker) = guard.as_mut().filter(|picker| picker.child == raw) {
                    if !picker.tracking {
                        picker.tracking = true;
                        track = true;
                    }
                }
            }
            if track {
                let mut event = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TRACKMOUSEEVENT_FLAGS(TME_LEAVE.0 | TME_NONCLIENT.0),
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: hwnd is our live child window and event is a valid
                // TRACKMOUSEEVENT structure for the call.
                let _ = unsafe { TrackMouseEvent(&mut event) };
            }
            update_state(raw, |picker| picker.hovered = true);
            LRESULT(0)
        }
        WM_NCMOUSELEAVE => {
            update_state(raw, |picker| {
                picker.tracking = false;
                picker.hovered = false;
                picker.pressed = false;
            });
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN if wparam.0 as u32 == HTMAXBUTTON => {
            update_state(raw, |picker| {
                picker.hovered = true;
                picker.pressed = true;
            });
            LRESULT(0)
        }
        WM_NCLBUTTONUP if wparam.0 as u32 == HTMAXBUTTON => {
            let inside = cursor_inside(hwnd);
            update_state(raw, |picker| {
                picker.pressed = false;
                picker.hovered = inside;
            });
            if inside {
                toggle_maximize(raw);
            }
            LRESULT(0)
        }
        _ => {
            // SAFETY: default handling for every message this window does not
            // customize.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

fn apply_rect(app: &AppHandle, rect: Option<SnapRect>) -> Result<(), String> {
    if !windows_11() {
        clear();
        return Ok(());
    }
    let Some(window) = app.get_webview_window("main") else {
        clear();
        return Ok(());
    };
    let Some(rect) = rect.filter(|rect| {
        rect.x.is_finite()
            && rect.y.is_finite()
            && rect.width.is_finite()
            && rect.height.is_finite()
            && rect.width > 0.0
            && rect.height > 0.0
    }) else {
        clear();
        return Ok(());
    };
    let parent = window.hwnd().map_err(|error| error.to_string())?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let x = (rect.x * scale).round() as i32;
    let y = (rect.y * scale).round() as i32;
    let width = ((rect.width * scale).round() as i32).max(1);
    let height = ((rect.height * scale).round() as i32).max(1);
    let flags = SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_SHOWWINDOW.0);

    let existing = lock()
        .as_ref()
        .filter(|picker| picker.parent == parent.0 as isize)
        .map(|picker| picker.child);
    if let Some(raw) = existing {
        let child = raw_hwnd(raw);
        // SAFETY: child is our live picker window; moving a child window in
        // its parent's client coordinates does not transfer ownership.
        let moved = unsafe { SetWindowPos(child, Some(HWND_TOP), x, y, width, height, flags) };
        if moved.is_ok() {
            return Ok(());
        }
        clear();
    }

    ensure_class();
    // SAFETY: GetModuleHandleW(None) only returns this process's module handle.
    let module = unsafe { GetModuleHandleW(None) }.map_err(|error| error.to_string())?;
    // SAFETY: the class is registered with the same module instance, parent is
    // the live main window handle and the style pair is valid for a layered
    // child window.
    let child = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_NOACTIVATE.0),
            w!("NeutrafiSnapPicker"),
            w!(""),
            WINDOW_STYLE(WS_CHILD.0 | WS_CLIPSIBLINGS.0),
            0,
            0,
            1,
            1,
            Some(parent),
            None,
            Some(HINSTANCE(module.0)),
            None,
        )
    }
    .map_err(|error| error.to_string())?;
    // SAFETY: child is the window just created above and stays valid until
    // the matching DestroyWindow in destroy_child or this failure path.
    if let Err(error) = unsafe { SetLayeredWindowAttributes(child, COLORREF(0), 1, LWA_ALPHA) } {
        // SAFETY: the window was created above and has not been destroyed yet.
        let _ = unsafe { DestroyWindow(child) };
        return Err(error.to_string());
    }
    *lock() = Some(Picker {
        app: app.clone(),
        parent: parent.0 as isize,
        child: child.0 as isize,
        hovered: false,
        pressed: false,
        tracking: false,
    });
    // SAFETY: child is stored in the picker state and shown inside the parent
    // client area; the current call keeps ownership until stored above.
    let shown = unsafe { SetWindowPos(child, Some(HWND_TOP), x, y, width, height, flags) };
    if let Err(error) = shown {
        clear();
        return Err(error.to_string());
    }
    Ok(())
}

/// Not async: Tauri runs sync commands on the main thread in the order the UI
/// sent them, so a removal and the next rectangle can never swap places.
#[tauri::command]
pub fn snap_picker_set_rect(app: AppHandle, rect: Option<SnapRect>) -> Result<(), CommandError> {
    apply_rect(&app, rect)
        .inspect_err(|error| tracing::warn!("Snap picker: {error}"))
        .map_err(|message| CommandError::new("snap_picker.failed", message))
}
