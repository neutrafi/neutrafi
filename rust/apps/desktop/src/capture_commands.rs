use super::{capture_store, AppState, CommandError, State};

#[tauri::command]
pub(super) fn capture_restore_survey(
    state: State<'_, AppState>,
    survey_id: String,
) -> Result<capture_store::RestoreResult, CommandError> {
    // A draft with a saved phone link also gets the phone's recordings.
    state
        .captures
        .restore_draft(&survey_id)
        .map_err(|e| CommandError::new(e.code(), e.to_string()))
}

/// Free the recordings of spots a refine discarded; the rest stay for the record.
#[tauri::command]
pub(super) fn capture_release_handles(
    state: State<'_, AppState>,
    survey_id: String,
    handles: Vec<String>,
) -> Result<usize, CommandError> {
    state
        .captures
        .release_handles(&survey_id, &handles)
        .map_err(|e| CommandError::new("io", e.to_string()))
}

/// Bytes the saved recordings use: those of one survey, or all of them.
#[tauri::command]
pub(super) fn capture_storage_usage(
    state: State<'_, AppState>,
    survey_id: Option<String>,
) -> Result<u64, CommandError> {
    match survey_id {
        Some(id) => state.captures.survey_usage(&id),
        None => state.captures.storage_usage(),
    }
    .map_err(|e| CommandError::new("io", e.to_string()))
}

#[tauri::command]
pub(super) fn capture_storage_clear(state: State<'_, AppState>) -> Result<(), CommandError> {
    state
        .captures
        .clear_all()
        .map_err(|e| CommandError::new("io", e.to_string()))
}
