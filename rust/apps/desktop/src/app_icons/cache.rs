use super::{Path, MAX_ICON_BYTES};

/// File name inside `app-icons/`; a hash keeps the identifier out of paths.
#[cfg(any(target_os = "windows", test))]
pub(super) fn cache_file_name(identifier: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(identifier.as_bytes());
    format!(
        "{}.png",
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

// ---------------------------------------------------------------------------
// Linux: XDG desktop entry and icon theme lookup
// ---------------------------------------------------------------------------

#[cfg(any(windows, test))]
pub(super) const ICON_CACHE_MAX_AGE: std::time::Duration =
    std::time::Duration::from_secs(30 * 24 * 3600);

#[cfg(any(windows, test))]
pub(super) fn read_cache(path: &Path) -> Option<Vec<u8>> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    if let Ok(modified) = metadata.modified() {
        if modified.elapsed().is_ok_and(|age| age > ICON_CACHE_MAX_AGE) {
            let _ = std::fs::remove_file(path);
            return None;
        }
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_ICON_BYTES {
        return None;
    }
    Some(bytes)
}

#[cfg(any(windows, test))]
pub(super) fn write_cache(path: &Path, bytes: &[u8]) -> Option<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    std::fs::write(path, bytes).ok()
}
