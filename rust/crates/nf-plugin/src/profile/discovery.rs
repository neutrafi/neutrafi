//! Locating the desktop profiles directory and listing profiles.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Resolve the desktop profile store directory.
///
/// `NEUTRAFI_PROFILE_DIR` wins so tests and development builds can point at a
/// fixture directory. The fallback mirrors Tauri's app-data directory for the
/// identifier in `rust/apps/desktop/tauri.conf.json`.
pub fn desktop_profiles_dir() -> Option<PathBuf> {
    if let Some(override_dir) = std::env::var_os("NEUTRAFI_PROFILE_DIR") {
        return Some(PathBuf::from(override_dir));
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library/Application Support")
                .join(DESKTOP_APP_IDENTIFIER)
                .join("profiles"),
        )
    }

    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join(DESKTOP_APP_IDENTIFIER)
                .join("profiles"),
        )
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = xdg_data_home(|name| std::env::var_os(name))?;
        Some(base.join(DESKTOP_APP_IDENTIFIER).join("profiles"))
    }
}

/// Base data dir on Linux and other Unixes. Relative XDG values are ignored,
/// as the XDG spec and Tauri's path resolver do. Pure over `var` so the rules
/// are tested on every host.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub(super) fn xdg_data_home(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(data) = absolute("XDG_DATA_HOME") {
        return Some(data);
    }
    Some(PathBuf::from(var("HOME")?).join(".local/share"))
}

/// Validate a profile id before it is ever joined onto a path.
///
/// The desktop `ProfileStore` uses the same alphabet, so anything valid there
/// is accepted here; `..`, `/`, `\`, NUL and absolute paths are rejected.
pub fn validate_profile_id(id: &str) -> Result<(), ProfileLoadError> {
    let valid = !id.is_empty()
        && id.len() <= MAX_PROFILE_ID_LEN
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        });
    if valid {
        Ok(())
    } else {
        Err(ProfileLoadError::InvalidProfileId(id.to_string()))
    }
}

/// List the desktop profiles available in a store.
///
/// Files are validated and parsed before they appear in the picker so a
/// corrupt document cannot be selected and then fail silently. This runs on
/// the profile worker or the editor GUI thread, never in `process()`.
pub fn list_profiles(profiles_dir: &Path) -> Vec<ProfileListEntry> {
    let Ok(entries) = std::fs::read_dir(profiles_dir) else {
        return Vec::new();
    };

    let mut profiles = Vec::new();
    for entry in entries.flatten().take(256) {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if id == "active" || validate_profile_id(id).is_err() {
            continue;
        }
        let Ok(text) = read_capped(&path, MAX_PROFILE_JSON_BYTES) else {
            continue;
        };
        let Ok(profile) = Profile::from_json(&text) else {
            continue;
        };
        profiles.push(ProfileListEntry {
            id: profile.id,
            name: profile.name,
        });
    }

    profiles.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    profiles.truncate(128);
    profiles
}

/// Read and validate only the `active.json` pointer.
pub(super) fn read_active_pointer(profiles_dir: &Path) -> Result<ActivePointer, ProfileLoadError> {
    let path = profiles_dir.join(ACTIVE_FILE);
    let text = match read_capped(&path, MAX_ACTIVE_JSON_BYTES) {
        Err(ProfileLoadError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Err(ProfileLoadError::ActiveMissing);
        }
        other => other?,
    };
    let pointer: ActivePointer = serde_json::from_str(&text)?;
    validate_profile_id(&pointer.id)?;
    Ok(pointer)
}
