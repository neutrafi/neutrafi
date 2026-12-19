//! Application icons for the per-app rows.
//!
//! `app_icon(identifier)` returns a PNG or SVG data URL for the app's real
//! icon, or `None`. The identifier is what `AudioProcess::bundle_id` holds:
//! a bundle id on macOS, an executable name on Windows, and a desktop-entry
//! file name, program name or application name on Linux. `name` is the row's
//! name, a second chance on Linux, where Chrome's stream only says `chrome`.
//! Lookup runs off the window thread; macOS calls AppKit on the main thread, as
//! AppKit requires.

use base64::Engine;
#[cfg(any(target_os = "windows", test))]
use std::path::Path;
use tauri::AppHandle;
#[cfg(target_os = "windows")]
use tauri::Manager;

/// Longest identifier accepted from the UI.
const MAX_IDENTIFIER: usize = 256;
/// Largest icon file read, in bytes.
#[cfg(any(target_os = "linux", target_os = "windows", test))]
const MAX_ICON_BYTES: u64 = 1024 * 1024;

#[tauri::command]
pub async fn app_icon(identifier: String, name: String, app: AppHandle) -> Option<String> {
    if identifier.is_empty() || identifier.len() > MAX_IDENTIFIER || identifier.contains('\0') {
        return None;
    }
    let _ = (&app, &name);

    #[cfg(target_os = "macos")]
    {
        return mac_lookup(&app, identifier).await;
    }

    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            let paths = linux::LinuxPaths::from_env();
            linux::linux_lookup(&identifier, &paths).or_else(|| linux::linux_lookup(&name, &paths))
        })
        .await
        .ok()
        .flatten()
    }

    #[cfg(target_os = "windows")]
    {
        let data_dir = app.path().app_data_dir().ok();
        tauri::async_runtime::spawn_blocking(move || {
            windows_lookup(&identifier, data_dir.as_deref())
        })
        .await
        .ok()
        .flatten()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

#[cfg(any(target_os = "macos", test))]
/// Bundle ids to try, longest first, stopping at two parts. Audio for
/// `com.google.Chrome.helper` can belong to Chrome itself.
fn bundle_id_candidates(identifier: &str) -> Vec<String> {
    let parts: Vec<&str> = identifier.split('.').collect();
    if parts.len() < 2 {
        return vec![identifier.to_string()];
    }
    (2..=parts.len())
        .rev()
        .map(|end| parts[..end].join("."))
        .collect()
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
mod png;
#[cfg(any(windows, test))]
use png::encode_png_rgba;
#[cfg(any(target_os = "macos", windows, test))]
use png::png_data_url;

#[cfg(any(windows, test))]
mod cache;
#[cfg(test)]
use cache::ICON_CACHE_MAX_AGE;
#[cfg(any(windows, test))]
use cache::{cache_file_name, read_cache, write_cache};

#[cfg(any(target_os = "linux", test))]
mod linux;

// ---------------------------------------------------------------------------
// macOS: AppKit shim
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
extern "C" {
    fn nf_app_icon_png(bundle_id: *const std::ffi::c_char, out_len: *mut usize) -> *mut u8;
    fn nf_app_icon_free(pointer: *mut std::ffi::c_void);
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::mac_lookup;

#[cfg(windows)]
mod windows_lookup;

#[cfg(windows)]
fn windows_lookup(identifier: &str, data_dir: Option<&Path>) -> Option<String> {
    let cache_path = data_dir.map(|dir| dir.join("app-icons").join(cache_file_name(identifier)));
    if let Some(bytes) = windows_lookup::live_icon(identifier) {
        if let Some(path) = &cache_path {
            let _ = write_cache(path, &bytes);
        }
        return Some(png_data_url(&bytes));
    }
    let bytes = read_cache(cache_path.as_deref()?)?;
    Some(png_data_url(&bytes))
}

#[cfg(test)]
mod tests;
