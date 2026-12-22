use std::fs;
use std::path::Path;
use tauri::Manager;

use super::{
    offload, profile_store, tray, AppHandle, CommandError, Emitter, HeadphoneCorrection, Profile,
    ProfileList, ProfileStore, State, TargetParams, TargetShape,
};

#[tauri::command]
pub(super) async fn profile_list(
    store: State<'_, ProfileStore>,
) -> Result<ProfileList, CommandError> {
    let store = store.inner().clone();
    offload(move || store.list()).await
}

#[tauri::command]
pub(super) async fn profile_get(
    id: String,
    store: State<'_, ProfileStore>,
) -> Result<Profile, CommandError> {
    let store = store.inner().clone();
    offload(move || store.get(&id)).await
}

/// Run the announcement for a profile list change only when the command
/// succeeded, so a refused save or delete leaves other windows alone.
pub(super) fn announce_list_change<T, E>(
    result: Result<T, E>,
    announce: impl FnOnce(),
) -> Result<T, E> {
    if result.is_ok() {
        announce();
    }
    result
}

#[tauri::command]
pub(super) async fn profile_save(
    app: AppHandle,
    profile: Profile,
    store: State<'_, ProfileStore>,
) -> Result<Profile, CommandError> {
    let store = store.inner().clone();
    let saved = offload(move || store.save(&profile)).await;
    let saved = announce_list_change(saved, || {
        let _ = app.emit(tray::PROFILE_EVENT, ());
    });
    tray::refresh(&app);
    let saved = saved?;
    crate::correction_commands::profile_changed(&app, &saved)?;
    Ok(saved)
}

/// Remove the saved room versions kept for "Keep previous filter". The live
/// room folder stays: a copy that could not get its own can still point at it.
pub(super) fn remove_profile_versions(app_data: &Path, id: &str) {
    let room = app_data.join("room");
    for version in ["previous", "refined"] {
        let folder = room.join(format!("{id}.{version}"));
        match fs::remove_dir_all(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(
                    "could not remove saved room version {}: {error}",
                    folder.display()
                );
            }
        }
    }
}

pub(super) fn delete_profile_blocking(
    store: &ProfileStore,
    app_data: Option<&Path>,
    id: &str,
) -> Result<ProfileList, CommandError> {
    store.delete(id)?;
    if let Some(app_data) = app_data {
        remove_profile_versions(app_data, id);
    }
    Ok(store.list()?)
}

#[tauri::command]
pub(super) async fn profile_delete(
    app: AppHandle,
    id: String,
    store: State<'_, ProfileStore>,
) -> Result<ProfileList, CommandError> {
    let store = store.inner().clone();
    let app_data = app.path().app_data_dir().ok();
    let deleted = id.clone();
    let worker_store = store.clone();
    let list = offload(move || {
        // A damaged profile can be deleted too; it has no name to show.
        let name = worker_store.get(&id).map_or(id.clone(), |found| found.name);
        delete_profile_blocking(&worker_store, app_data.as_deref(), &id).map(|_| name)
    })
    .await;
    let name = announce_list_change(list, || {
        let _ = app.emit(tray::PROFILE_EVENT, ());
    });
    tray::refresh(&app);
    crate::correction_commands::profile_deleted(&app, &deleted, &name?);
    // Read again: without a correction the output that plays uses Flat now.
    offload(move || store.list()).await
}

/// Give an output, or with `None` the one that plays, the correction of a
/// profile.
pub(crate) async fn activate_profile(
    app: &AppHandle,
    store: ProfileStore,
    id: String,
    output: Option<String>,
) -> Result<Profile, CommandError> {
    let profile = offload(move || store.get(&id)).await?;
    crate::correction_commands::set_output_correction(app, output.as_deref(), &profile)?;
    Ok(profile)
}

/// Tell the main window and the tray that the active profile changed.
pub(crate) fn notify_profile_activated(app: &AppHandle) {
    let _ = app.emit(tray::PROFILE_EVENT, ());
    tray::refresh(app);
}

#[tauri::command]
pub(super) async fn profile_activate(
    id: String,
    output: Option<String>,
    store: State<'_, ProfileStore>,
    app: AppHandle,
) -> Result<Profile, CommandError> {
    activate_profile(&app, store.inner().clone(), id, output).await
}

/// Write a stored profile to the file the user chose in the Save panel.
#[tauri::command]
pub(super) async fn profile_export(
    id: String,
    path: String,
    store: State<'_, ProfileStore>,
) -> Result<(), CommandError> {
    let store = store.inner().clone();
    offload(move || store.export(&id, std::path::Path::new(&path))).await
}

/// Read and validate the profile file the user chose. Writes nothing: the UI
/// picks a free id and saves it with `profile_create`.
#[tauri::command]
pub(super) async fn profile_import(path: String) -> Result<Profile, CommandError> {
    offload(move || profile_store::read_import(std::path::Path::new(&path))).await
}

/// Save a new profile. A duplicated room profile gets a room folder of its own.
pub(super) fn create_profile_blocking(
    store: &ProfileStore,
    app_data: Option<&Path>,
    profile: &Profile,
) -> Result<Profile, CommandError> {
    let created = store.create(profile)?;
    let Some(app_data) = app_data else {
        return Ok(created);
    };
    crate::room_commands::own_room_folder(app_data, store, created).map_err(|error| {
        // Without its own files the copy would change together with its original.
        let _ = store.delete(&profile.id);
        CommandError::new(error.code, error.message)
    })
}

/// Save a new profile. Never replaces an existing one.
#[tauri::command]
pub(super) async fn profile_create(
    app: AppHandle,
    profile: Profile,
    store: State<'_, ProfileStore>,
) -> Result<Profile, CommandError> {
    let store = store.inner().clone();
    let app_data = app.path().app_data_dir().ok();
    let created =
        offload(move || create_profile_blocking(&store, app_data.as_deref(), &profile)).await;
    let created = announce_list_change(created, || {
        let _ = app.emit(tray::PROFILE_EVENT, ());
    });
    tray::refresh(&app);
    created
}

/// Sample the authored Preference target through `nf-target`. The UI sends the
/// slider params plus the displayed frequencies; this command owns no target
/// math of its own.
#[tauri::command]
pub(super) fn target_sample(
    params: TargetParams,
    points: Vec<f64>,
    shape: Option<TargetShape>,
) -> Result<Vec<f64>, CommandError> {
    params
        .validate()
        .map_err(|error| CommandError::new("target.invalid", error.to_string()))?;
    let shape = shape.unwrap_or_default();
    shape
        .validate()
        .map_err(|error| CommandError::new("target.invalid", error.to_string()))?;
    Ok(nf_target::sample_with_shape(&params, &shape, &points))
}

/// Import correction text from a browser file picker. The UI falls back to this
/// command because the desktop shell does not bundle the Tauri dialog plugin.
#[tauri::command]
pub(super) fn headphone_import_text(
    text: String,
    name: String,
) -> Result<HeadphoneCorrection, CommandError> {
    let sha256 = nf_headphone::sha256_hex(text.as_bytes());
    nf_headphone::import_text(&text, &name, "imported file", &sha256).map_err(CommandError::from)
}

#[cfg(test)]
mod tests;
