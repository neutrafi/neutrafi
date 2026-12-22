//! Saved room profile versions for "Keep previous filter" after a refine.
//!
//! A refine saves over the same profile id. Before it writes, the replaced
//! document and its room files are copied into a sibling slot. Restoring a
//! version checks its document, the room reference and the room profile hash
//! before it writes anything, then keeps the other version in its slot so the
//! choice can be changed either way and survives a restart.

#[allow(clippy::wildcard_imports)]
use super::*;

fn copy_dir_all(source: &Path, destination: &Path) -> Result<(), RoomCommandError> {
    fs::create_dir_all(destination).map_err(|error| io_error("create profile backup", error))?;
    for entry in fs::read_dir(source).map_err(|error| io_error("read profile backup", error))? {
        let entry = entry.map_err(|error| io_error("read profile backup", error))?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(|error| io_error("read profile backup", error))?;
        if kind.is_dir() {
            copy_dir_all(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(&from, &to).map_err(|error| io_error("copy profile backup", error))?;
        }
    }
    Ok(())
}

fn slot_dir(app_data: &Path, profile_id: &str, version: &str) -> PathBuf {
    app_data
        .join("room")
        .join(format!("{profile_id}.{version}"))
}

/// Held while a live room folder is moved, so a reader never sees it halfway.
static ROOM_FOLDERS: Mutex<()> = Mutex::new(());

fn lock_room_folders() -> MutexGuard<'static, ()> {
    // The lock guards files, not memory, and every user re-checks them.
    ROOM_FOLDERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Undo a restore that a crash stopped between its two renames or before its
/// document was saved: the folder the document names is still in `<id>.old`.
fn recover_room_dir(app_data: &Path, room: &ProfileRoomRef) -> Result<(), RoomCommandError> {
    let profile_path = app_data.join(&room.path);
    let Some((live, name)) = profile_path
        .parent()
        .and_then(|dir| dir.file_name().map(|name| (dir, name)))
    else {
        return Ok(());
    };
    let old = live.with_file_name(format!("{}.old", name.to_string_lossy()));
    let named_by_document = |dir: &Path| {
        fs::read(dir.join("profile.json")).is_ok_and(|bytes| sha256_hex(&bytes) == room.sha256)
    };
    if !old.is_dir() || (live.exists() && (named_by_document(live) || !named_by_document(&old))) {
        return Ok(());
    }
    if live.exists() {
        // Only a copy: the version it came from is still in its own slot.
        fs::remove_dir_all(live)
            .map_err(|error| io_error("clear interrupted room restore", error))?;
    }
    fs::rename(&old, live).map_err(|error| io_error("recover room profile", error))
}

/// [`recover_room_dir`] for a caller that only reads the room folder.
pub(super) fn recover_interrupted_restore(
    app_data: &Path,
    room: &ProfileRoomRef,
) -> Result<(), RoomCommandError> {
    let _guard = lock_room_folders();
    recover_room_dir(app_data, room)
}

fn write_slot(
    app_data: &Path,
    profile_id: &str,
    version: &str,
    profile: &Profile,
) -> Result<(), RoomCommandError> {
    if let Correction::Room(room) = &profile.correction {
        recover_room_dir(app_data, room)?;
    }
    let dir = slot_dir(app_data, profile_id, version);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|error| io_error("replace profile backup", error))?;
    }
    fs::create_dir_all(&dir).map_err(|error| io_error("create profile backup", error))?;
    let document = profile
        .to_json_pretty()
        .map_err(|error| RoomCommandError::new("room.restore.invalid", error.to_string()))?;
    fs::write(dir.join("document.json"), format!("{document}\n"))
        .map_err(|error| io_error("write profile backup", error))?;
    let room_dir = app_data.join("room").join(profile_id);
    if room_dir.exists() {
        copy_dir_all(&room_dir, &dir.join("room"))?;
    }
    Ok(())
}

/// Keep the room profile a refine is about to replace and drop any older
/// refined slot: the new save becomes the current refined version.
pub(super) fn backup_previous_profile(
    app_data: &Path,
    profile_id: &str,
    previous: &Profile,
) -> Result<(), RoomCommandError> {
    let _guard = lock_room_folders();
    write_slot(app_data, profile_id, "previous", previous)?;
    let stale = slot_dir(app_data, profile_id, "refined");
    if stale.exists() {
        fs::remove_dir_all(&stale).map_err(|error| io_error("clear profile backup", error))?;
    }
    Ok(())
}

fn validate_slot(
    app_data: &Path,
    profile_id: &str,
    version: &str,
) -> Result<(Profile, PathBuf), RoomCommandError> {
    if version != "previous" && version != "refined" {
        return Err(RoomCommandError::new(
            "room.restore.version",
            format!("unknown saved profile version `{version}`"),
        ));
    }
    let dir = slot_dir(app_data, profile_id, version);
    let document_path = dir.join("document.json");
    let text = fs::read_to_string(&document_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            RoomCommandError::new(
                "room.restore.missing",
                format!("there is no saved earlier filter for profile `{profile_id}`"),
            )
        } else {
            io_error("read profile backup", error)
        }
    })?;
    let profile = Profile::from_json(&text)
        .map_err(|error| RoomCommandError::new("room.restore.invalid", error.to_string()))?;
    if profile.id != profile_id {
        return Err(RoomCommandError::new(
            "room.restore.invalid",
            format!(
                "the saved filter belongs to profile `{}`, not `{profile_id}`",
                profile.id
            ),
        ));
    }
    profile
        .validate()
        .map_err(|error| RoomCommandError::new("room.restore.invalid", error.to_string()))?;
    let Correction::Room(room_ref) = &profile.correction else {
        return Err(RoomCommandError::new(
            "room.restore.invalid",
            "the saved filter is not a room profile",
        ));
    };
    let expected_path = format!("room/{profile_id}/profile.json");
    if room_ref.profile_id != profile_id || room_ref.path != expected_path {
        return Err(RoomCommandError::new(
            "room.restore.invalid",
            "the saved filter points at another room profile",
        ));
    }
    let room_dir = dir.join("room");
    let room_profile_path = room_dir.join("profile.json");
    let bytes = fs::read(&room_profile_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            RoomCommandError::new(
                "room.restore.missing",
                "the saved room profile file is missing",
            )
        } else {
            io_error("read profile backup", error)
        }
    })?;
    let sha256 = sha256_hex(&bytes);
    if sha256 != room_ref.sha256 {
        return Err(RoomCommandError::new(
            "room.restore.mismatch",
            "the saved room profile does not match the saved filter document",
        ));
    }
    let room_profile = RoomProfile::load(&room_profile_path)
        .map_err(|error| RoomCommandError::new("room.restore.invalid", error.to_string()))?;
    if room_profile.id != profile_id {
        return Err(RoomCommandError::new(
            "room.restore.invalid",
            "the saved room profile belongs to another profile",
        ));
    }
    Ok((profile, room_dir))
}

/// Restore `version` as the current room profile document and room files.
/// Returns the saved document; the caller activates and applies it.
pub(super) fn restore_profile_blocking(
    app_data: &Path,
    store: &ProfileStore,
    profile_id: &str,
    version: &str,
) -> Result<Profile, RoomCommandError> {
    let _guard = lock_room_folders();
    let current = store.get(profile_id).map_err(|error| match error {
        crate::profile_store::StoreError::NotFound(_)
        | crate::profile_store::StoreError::InvalidId(_) => RoomCommandError::new(
            "room.restore.profile",
            format!("profile `{profile_id}` was not found"),
        ),
        other => RoomCommandError::new("room.restore.profile", other.to_string()),
    })?;
    let (restored, backup_room) = validate_slot(app_data, profile_id, version)?;
    let Correction::Room(room_ref) = &restored.correction else {
        return Err(RoomCommandError::new(
            "room.restore.invalid",
            "the saved filter is not a room profile",
        ));
    };
    let room_root = app_data.join("room");
    let staging = room_root.join(format!("{profile_id}.staging"));
    let old = room_root.join(format!("{profile_id}.old"));
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|error| io_error("clear staging room profile", error))?;
    }
    if let Err(error) = copy_dir_all(&backup_room, &staging) {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let staged = match fs::read(staging.join("profile.json")) {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(io_error("read staged room profile", error));
        }
    };
    if sha256_hex(&staged) != room_ref.sha256 {
        let _ = fs::remove_dir_all(&staging);
        return Err(RoomCommandError::new(
            "room.restore.mismatch",
            "the staged room profile did not match the saved filter document",
        ));
    }
    let other = if version == "previous" {
        "refined"
    } else {
        "previous"
    };
    // Keep the version being replaced so the choice can be changed and survives a restart.
    if let Err(error) = write_slot(app_data, profile_id, other, &current) {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let live_room = room_root.join(profile_id);
    let had_live = live_room.exists();
    if old.exists() {
        if let Err(error) = fs::remove_dir_all(&old) {
            let _ = fs::remove_dir_all(&staging);
            return Err(io_error("clear previous room profile", error));
        }
    }
    if had_live {
        if let Err(error) = fs::rename(&live_room, &old) {
            let _ = fs::remove_dir_all(&staging);
            return Err(io_error("move room profile aside", error));
        }
    }
    if let Err(error) = fs::rename(&staging, &live_room) {
        if had_live {
            let _ = fs::rename(&old, &live_room);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(io_error("install restored room profile", error));
    }
    let saved = match store.save(&restored) {
        Ok(saved) => saved,
        Err(error) => {
            let _ = fs::remove_dir_all(&live_room);
            if had_live {
                let _ = fs::rename(&old, &live_room);
            }
            return Err(match error {
                crate::profile_store::StoreError::InvalidId(_) => {
                    RoomCommandError::new("room.restore.invalid", "generated profile id is invalid")
                }
                other => RoomCommandError::new("room.restore.profile", other.to_string()),
            });
        }
    };
    if had_live {
        if let Err(error) = fs::remove_dir_all(&old) {
            tracing::warn!(
                "could not remove the old room profile backup {}: {error}",
                old.display()
            );
        }
    }
    Ok(saved)
}

/// Restore the saved previous or refined filter of a room profile. The outputs
/// that use the profile play it. Used when a refine checks worse and the person
/// keeps the old filter.
#[tauri::command]
pub async fn room_restore_profile(
    profile_id: String,
    version: String,
    app: AppHandle,
    store: State<'_, ProfileStore>,
) -> Result<Profile, RoomCommandError> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| RoomCommandError::new("io", format!("app data directory: {error}")))?;
    let store = store.inner().clone();
    let restored = tauri::async_runtime::spawn_blocking(move || {
        restore_profile_blocking(&app_data, &store, &profile_id, &version)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))??;
    crate::correction_commands::profile_changed(&app, &restored)
        .map_err(|error| RoomCommandError::new(error.code, error.message))?;
    crate::profile_commands::notify_profile_activated(&app);
    Ok(restored)
}
