use super::{bundle_id_candidates, nf_app_icon_free, nf_app_icon_png, png_data_url, AppHandle};

#[cfg(target_os = "macos")]
pub(super) fn mac_icon_png(identifier: &str) -> Option<Vec<u8>> {
    for candidate in bundle_id_candidates(identifier) {
        let Ok(candidate) = std::ffi::CString::new(candidate) else {
            continue;
        };
        let mut len = 0_usize;
        // SAFETY: `candidate` is a NUL-terminated CString that lives past the call. `len` is a
        // local that the shim sets only when it returns a buffer. A non-null pointer is a malloc'd
        // buffer that must go back through nf_app_icon_free.
        let pointer = unsafe { nf_app_icon_png(candidate.as_ptr(), &mut len) };
        if pointer.is_null() {
            continue;
        }
        // SAFETY: `pointer` is non-null here, and `len` is the length the shim reported for it.
        let bytes = if len > 0 {
            // SAFETY: `pointer` is non-null and `len` is the length the shim reported for it.
            unsafe { std::slice::from_raw_parts(pointer, len).to_vec() }
        } else {
            Vec::new()
        };
        // SAFETY: `pointer` is the non-null buffer returned above, freed exactly once here after
        // its bytes were copied out.
        unsafe { nf_app_icon_free(pointer.cast()) };
        if !bytes.is_empty() {
            return Some(bytes);
        }
    }
    None
}

#[cfg(target_os = "macos")]
pub(super) async fn mac_lookup(app: &AppHandle, identifier: String) -> Option<String> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    if app
        .run_on_main_thread(move || {
            let _ = sender.send(mac_icon_png(&identifier));
        })
        .is_err()
    {
        return None;
    }
    let bytes = tauri::async_runtime::spawn_blocking(move || receiver.recv().ok().flatten())
        .await
        .ok()
        .flatten()?;
    Some(png_data_url(&bytes))
}

// ---------------------------------------------------------------------------
// Windows: running process path, program icon, and an on-disk cache
// ---------------------------------------------------------------------------
