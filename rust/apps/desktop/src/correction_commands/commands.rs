use super::{
    emit_correction, AppHandle, AppState, CommandError, CorrectionSettings, CorrectionSnapshot,
    Manager, Profile, ProfileStore, State,
};

#[tauri::command]
pub fn get_correction(state: State<'_, AppState>) -> Result<CorrectionSnapshot, CommandError> {
    let control = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
    Ok(control.snapshot())
}

/// The main switch. It rules the correction, the target and the EQ on every
/// profile, and only the user changes it.
#[tauri::command]
pub fn correction_set_enabled(
    enabled: bool,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    set_correction_enabled(&app, enabled).map_err(CommandError::internal)
}

/// Play the unsaved design of the Listen step in place of the active
/// profile's correction, or go back to the profile with `None`.
#[tauri::command]
pub fn correction_set_preview(
    settings: Option<CorrectionSettings>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control
            .set_preview(settings)
            .map_err(|message| CommandError::new("correction.invalid", message))?
    };
    emit_correction(&app, &snapshot);
    Ok(snapshot)
}

/// Hold or release the bypass. With `keep_eq` the EQ stays, for the Compare
/// controls that judge the correction alone.
#[tauri::command]
pub fn correction_set_bypass(
    bypassed: bool,
    keep_eq: Option<bool>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        if keep_eq.unwrap_or(false) {
            control.set_compare(bypassed)
        } else {
            control.set_bypass(bypassed)
        }
    };
    emit_correction(&app, &snapshot);
    Ok(snapshot)
}

/// Set the loudness offset that level-matches the two Compare branches while
/// the Listen step is open, or clear it with `None`, and republish the stage.
#[tauri::command]
pub fn correction_set_compare_offset(
    offset_db: Option<f32>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control
            .set_compare_offset(offset_db)
            .map_err(|message| CommandError::new("correction.compare_offset", message))?
    };
    emit_correction(&app, &snapshot);
    Ok(snapshot)
}

/// Gain in dB to add to the uncorrected "before" response so it plays as loud
/// as the corrected "after" one, from their pink-noise loudness.
#[tauri::command]
pub fn correction_compare_offset_db(
    frequencies_hz: Vec<f64>,
    before_db: Vec<f64>,
    after_db: Vec<f64>,
) -> Result<f64, CommandError> {
    if frequencies_hz.len() != before_db.len() || frequencies_hz.len() != after_db.len() {
        return Err(CommandError::new(
            "correction.compare_offset",
            "frequency and response lengths differ",
        ));
    }
    nf_room::loudness_offset_db(&frequencies_hz, &before_db, &after_db)
        .map_err(|error| CommandError::new("correction.compare_offset", error.to_string()))
}

/// Apply a Profile document to the live Correction stage and notify listeners.
pub fn apply_profile_document(
    app: &AppHandle,
    profile: &Profile,
) -> Result<CorrectionSnapshot, CommandError> {
    let state = app.state::<AppState>();
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control
            .apply_profile(profile)
            .map_err(|message| CommandError::new("correction.invalid", message))?
    };
    emit_correction(app, &snapshot);
    Ok(snapshot)
}

/// Turn the Correction stage on or off and notify listeners, the same state
/// change as the tray's Correction item and the plugin IPC disable action.
pub fn set_correction_enabled(
    app: &AppHandle,
    enabled: bool,
) -> Result<CorrectionSnapshot, String> {
    let state = app.state::<AppState>();
    let snapshot = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| "correction state lock poisoned".to_string())?;
        control.set_enabled(enabled)?
    };
    emit_correction(app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn correction_apply_profile(
    id: String,
    store: State<'_, ProfileStore>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    let store = store.inner().clone();
    let profile = tauri::async_runtime::spawn_blocking(move || store.get(&id))
        .await
        .map_err(|error| CommandError::internal(format!("profile worker failed: {error}")))?
        .map_err(CommandError::from)?;
    apply_profile_document(&app, &profile)
}
