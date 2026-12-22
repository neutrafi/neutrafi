//! Saved room profile versions for "Keep previous filter" after a refine.
//!
//! A refine saves over the same profile id. Before it writes, the replaced
//! document and its room files are copied into a sibling slot. Restoring a
//! version checks its document, the room reference and the room profile hash
//! before it writes anything, then keeps the other version in its slot so the
//! choice can be changed either way and survives a restart.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::config::rename_replace;

pub(super) fn copy_dir_all(source: &Path, destination: &Path) -> Result<(), RoomCommandError> {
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

/// Undo an [`StagedRoom::install`] that a crash stopped between its two renames
/// or before its document was saved: the folder the document names is still in
/// `<id>.old`.
fn recover_room_dir(app_data: &Path, profile: &Profile) -> Result<(), RoomCommandError> {
    let Correction::Room(room) = &profile.correction else {
        return Ok(());
    };
    // A duplicated profile reads the folder of the profile it was copied from.
    // That folder follows the document of its owner.
    let owner = room.profile_id == profile.id;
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
    if !old.is_dir()
        || (live.exists() && (!owner || named_by_document(live) || !named_by_document(&old)))
    {
        return Ok(());
    }
    if live.exists() {
        // Its document was never saved, so no profile uses this version.
        fs::remove_dir_all(live)
            .map_err(|error| io_error("clear interrupted room version", error))?;
    }
    rename_replace(&old, live).map_err(|error| io_error("recover room profile", error))
}

/// [`recover_room_dir`] for a caller that only reads the room folder.
pub(super) fn recover_interrupted_restore(
    app_data: &Path,
    profile: &Profile,
) -> Result<(), RoomCommandError> {
    let _guard = lock_room_folders();
    recover_room_dir(app_data, profile)
}

/// Write every file of a folder to the disk, so a power cut after the rename
/// does not leave empty files behind.
fn sync_dir_all(dir: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            sync_dir_all(&entry.path())?;
        } else {
            // Windows only flushes a file that is open for writing.
            fs::OpenOptions::new()
                .write(true)
                .open(entry.path())?
                .sync_all()?;
        }
    }
    Ok(())
}

/// A new version of a room folder, built beside the live one. The live folder
/// stays as it is until [`StagedRoom::install`], and an error or a crash on the
/// way leaves the folder and its document of before.
pub(super) struct StagedRoom {
    pub(super) dir: PathBuf,
    live: PathBuf,
    _guard: MutexGuard<'static, ()>,
}

impl StagedRoom {
    /// An empty folder for the next version of the room `id`.
    pub(super) fn new(app_data: &Path, id: &str) -> Result<Self, RoomCommandError> {
        Self::locked(app_data, id, lock_room_folders())
    }

    fn locked(
        app_data: &Path,
        id: &str,
        guard: MutexGuard<'static, ()>,
    ) -> Result<Self, RoomCommandError> {
        let staged = Self {
            dir: slot_dir(app_data, id, "staging"),
            live: app_data.join("room").join(id),
            _guard: guard,
        };
        if staged.dir.exists() {
            fs::remove_dir_all(&staged.dir)
                .map_err(|error| io_error("clear staging room profile", error))?;
        }
        fs::create_dir_all(&staged.dir)
            .map_err(|error| io_error("create staging room profile", error))?;
        Ok(staged)
    }

    /// Put the folder in place and save the document that names it. When the
    /// document cannot be saved, the folder of before comes back.
    pub(super) fn install(
        self,
        store: &ProfileStore,
        profile: &Profile,
        save_error: impl FnOnce(crate::profile_store::StoreError) -> RoomCommandError,
    ) -> Result<Profile, RoomCommandError> {
        sync_dir_all(&self.dir).map_err(|error| io_error("write room profile", error))?;
        let old = self.live.with_file_name(format!(
            "{}.old",
            self.live.file_name().unwrap_or_default().to_string_lossy()
        ));
        if old.exists() {
            fs::remove_dir_all(&old)
                .map_err(|error| io_error("clear previous room profile", error))?;
        }
        let had_live = self.live.exists();
        if had_live {
            rename_replace(&self.live, &old)
                .map_err(|error| io_error("move room profile aside", error))?;
        }
        let saved = rename_replace(&self.dir, &self.live)
            .map_err(|error| io_error("install room profile", error))
            .and_then(|()| store.save(profile).map_err(save_error));
        if saved.is_err() {
            let _ = fs::remove_dir_all(&self.live);
            if had_live {
                let _ = rename_replace(&old, &self.live);
            }
        } else if had_live {
            if let Err(error) = fs::remove_dir_all(&old) {
                tracing::warn!(
                    "could not remove the old room profile backup {}: {error}",
                    old.display()
                );
            }
        }
        saved
    }
}

impl Drop for StagedRoom {
    fn drop(&mut self) {
        // Already gone after an install.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Let the document of a room profile name the file in its own room folder.
pub(super) fn name_room_file(profile: &mut Profile, sha256: &str) {
    let Correction::Room(room) = &mut profile.correction else {
        return;
    };
    let path = format!("room/{}/profile.json", profile.id);
    for entry in &mut profile.provenance {
        if entry.source == room.path {
            entry.source = path.clone();
            entry.sha256 = sha256.to_string();
        }
    }
    room.profile_id = profile.id.clone();
    room.path = path;
    room.sha256 = sha256.to_string();
}

/// The other profile whose room folder `profile` reads. A duplicated profile
/// starts that way.
fn borrowed_folder(profile: &Profile) -> Option<&str> {
    let Correction::Room(room) = &profile.correction else {
        return None;
    };
    let other = room.profile_id.as_str();
    // An imported document can name any path; only a room folder is copied.
    (other != profile.id
        && crate::profile_store::validate_id(other).is_ok()
        && room.path == format!("room/{other}/profile.json"))
    .then_some(other)
}

/// Copy the room folder a duplicated profile reads into one of its own, so a
/// change to one of the two never reaches the other.
pub(crate) fn own_room_folder(
    app_data: &Path,
    store: &ProfileStore,
    mut profile: Profile,
) -> Result<Profile, RoomCommandError> {
    let Some(other) = borrowed_folder(&profile).map(str::to_string) else {
        return Ok(profile);
    };
    let guard = lock_room_folders();
    if let Ok(original) = store.get(&other) {
        recover_room_dir(app_data, &original)?;
    }
    recover_room_dir(app_data, &profile)?;
    let shared = app_data.join("room").join(&other);
    if !shared.join("profile.json").is_file() {
        return Ok(profile);
    }
    let staged = StagedRoom::locked(app_data, &profile.id, guard)?;
    copy_dir_all(&shared, &staged.dir)?;
    let file = staged.dir.join("profile.json");
    let mut room_profile = RoomProfile::load(&file)
        .map_err(|error| RoomCommandError::new("room.copy.invalid", error.to_string()))?;
    room_profile.id.clone_from(&profile.id);
    let json = room_profile
        .to_json_pretty()
        .map_err(|error| RoomCommandError::new("room.copy.invalid", error.to_string()))?;
    fs::write(&file, &json).map_err(|error| io_error("write room profile", error))?;
    name_room_file(&mut profile, &sha256_hex(json.as_bytes()));
    staged.install(store, &profile, |error| {
        RoomCommandError::new("room.copy.profile", error.to_string())
    })
}

/// Delete a profile and its room files: the live folder, the versions kept for
/// "Keep previous filter" and what a crash left behind. Another profile, such
/// as an imported one, can name the live folder too; then that folder stays.
pub(crate) fn delete_with_room_files(
    app_data: &Path,
    store: &ProfileStore,
    id: &str,
) -> Result<(), crate::profile_store::StoreError> {
    // Held from before the delete: a save of this room that still runs would
    // bring the document back, and the folder must not go without it.
    let _guard = lock_room_folders();
    // Refuses an id that is not a plain name, so nothing outside `room` is met.
    store.delete(id)?;
    let room = app_data.join("room");
    let live = Path::new("room").join(id);
    // The folder stays when the list or a document on it cannot be read.
    let shared = store.list().map_or(true, |list| {
        list.profiles.iter().any(|row| {
            store.get(&row.id).map_or(true, |profile| {
                matches!(&profile.correction, Correction::Room(room)
                    if Path::new(&room.path).starts_with(&live))
            })
        })
    });
    let mut folders = vec![
        format!("{id}.previous"),
        format!("{id}.refined"),
        format!("{id}.staging"),
    ];
    if !shared {
        folders.extend([id.to_string(), format!("{id}.old")]);
    }
    for folder in folders {
        let folder = room.join(folder);
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => tracing::warn!(
                "could not remove the room files {}: {error}",
                folder.display()
            ),
            _ => {}
        }
    }
    Ok(())
}

fn write_slot(
    app_data: &Path,
    profile_id: &str,
    version: &str,
    profile: &Profile,
) -> Result<(), RoomCommandError> {
    recover_room_dir(app_data, profile)?;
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
    let guard = lock_room_folders();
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
    let staged = StagedRoom::locked(app_data, profile_id, guard)?;
    copy_dir_all(&backup_room, &staged.dir)?;
    let copied = fs::read(staged.dir.join("profile.json"))
        .map_err(|error| io_error("read staged room profile", error))?;
    if sha256_hex(&copied) != room_ref.sha256 {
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
    write_slot(app_data, profile_id, other, &current)?;
    staged.install(store, &restored, |error| match error {
        crate::profile_store::StoreError::InvalidId(_) => {
            RoomCommandError::new("room.restore.invalid", "generated profile id is invalid")
        }
        other => RoomCommandError::new("room.restore.profile", other.to_string()),
    })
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
