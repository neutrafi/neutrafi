//! Windows-only window edge.
//!
//! The borderless main window reserves an invisible resize ring inside its
//! window rectangle (tao insets the client area so DWM has a frame to draw
//! and a place to hit-test resizing). Nothing paints that ring, so on a
//! transparent window the desktop behind shows through it. Dropping the ring
//! lets the page run to the window edge, and extending the DWM frame over the
//! window gives back the drop shadow and the rounded corners, while the
//! client area stays transparent for the Mica backdrop behind the page.

use tauri::WebviewWindow;
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::UI::Controls::MARGINS;

/// The frame reaches across the whole window, so DWM draws the shadow around
/// it. Decorated windows keep their own frame, so their margins go back to
/// zero when the system title bar is on.
const FULL_FRAME: MARGINS = MARGINS {
    cxLeftWidth: -1,
    cxRightWidth: -1,
    cyTopHeight: -1,
    cyBottomHeight: -1,
};

const OWN_FRAME: MARGINS = MARGINS {
    cxLeftWidth: 0,
    cxRightWidth: 0,
    cyTopHeight: 0,
    cyBottomHeight: 0,
};

/// Ask DWM to paint the window edge of `window`: the drop shadow outside it
/// and the rounded corners, over the transparent window body.
pub fn apply(window: &WebviewWindow, decorated: bool) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let margins = if decorated { OWN_FRAME } else { FULL_FRAME };
    // SAFETY: the handle belongs to the live window Tauri gave us, MARGINS is
    // a plain value DWM reads during the call, and nothing else is touched.
    let result = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
    if let Err(error) = result {
        tracing::warn!("Could not extend the window frame: {error}");
    }
}
