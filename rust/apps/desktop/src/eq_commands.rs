use super::{
    export, parse, response_frequencies, AppHandle, AppState, CommandError, CorrectionControl,
    Emitter, EqEngine, GlobalEq, Manager, ParametricBand, ResponsePoint, State, UiState,
    GRAPHIC_BAND_COUNT, RESPONSE_POINTS, SAMPLE_RATE,
};
use crate::correction_commands::CORRECTION_EVENT;

/// Run blocking filesystem/parsing work off the async runtime.
pub(crate) async fn offload<T, E, F>(task: F) -> Result<T, CommandError>
where
    T: Send + 'static,
    E: Send + 'static + Into<CommandError>,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| CommandError::internal(format!("worker failed: {error}")))?
        .map_err(Into::into)
}

pub(crate) fn engine(settings: &GlobalEq) -> Result<EqEngine, CommandError> {
    EqEngine::new(SAMPLE_RATE, 2, settings.clone())
        .map_err(|error| CommandError::new("eq.invalid", error.to_string()))
}

pub(super) fn ui_state(
    settings: GlobalEq,
    entry_id: Option<String>,
) -> Result<UiState, CommandError> {
    let suggested_preamp_db = settings.suggested_preamp_db();
    let engine = engine(&settings)?;
    let frequencies = response_frequencies(20.0, 20_000.0, RESPONSE_POINTS);
    let response = frequencies
        .iter()
        .map(|hz| ResponsePoint {
            hz: *hz,
            db: engine.response_db(*hz),
        })
        .collect();
    Ok(UiState {
        stage_count: engine.stage_count(),
        band_count: settings.parametric.bands.len(),
        graphic_band_count: GRAPHIC_BAND_COUNT,
        suggested_preamp_db,
        sample_rate: SAMPLE_RATE,
        settings,
        entry_id,
        response,
    })
}

fn current_eq(state: &State<'_, AppState>) -> Result<GlobalEq, CommandError> {
    state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))
        .map(|control| control.eq().clone())
}

fn validate(eq: &GlobalEq) -> Result<(), CommandError> {
    eq.validate()
        .map_err(|error| CommandError::new("eq.invalid", error.to_string()))
}

/// Change the EQ where it lives and tell every view. The headroom follows the
/// EQ, so views of it learn about the change through the correction event.
fn change_eq(
    app: &AppHandle,
    change: impl FnOnce(&mut CorrectionControl),
) -> Result<UiState, CommandError> {
    let state = app.state::<AppState>();
    let (eq, entry_id, snapshot) = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        change(&mut control);
        (
            control.eq().clone(),
            control.eq_entry().map(str::to_string),
            control.snapshot(),
        )
    };
    let _ = app.emit(CORRECTION_EVENT, &snapshot);
    ui_state(eq, entry_id)
}

#[tauri::command]
pub(crate) fn get_state(state: State<'_, AppState>) -> Result<UiState, CommandError> {
    let (eq, entry_id) = {
        let control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        (control.eq().clone(), control.eq_entry().map(str::to_string))
    };
    ui_state(eq, entry_id)
}

#[tauri::command]
pub(crate) fn set_settings(settings: GlobalEq, app: AppHandle) -> Result<UiState, CommandError> {
    validate(&settings)?;
    change_eq(&app, |control| control.set_eq(settings))
}

/// Load a library entry (or, with no entry, a new EQ) in place of the EQ.
#[tauri::command]
pub(super) fn eq_load(
    settings: GlobalEq,
    entry_id: Option<String>,
    app: AppHandle,
) -> Result<UiState, CommandError> {
    validate(&settings)?;
    change_eq(&app, |control| {
        control.set_eq(settings);
        control.set_eq_entry(entry_id);
    })
}

/// Record which library entry the EQ belongs to, after it was saved to one or
/// its entry was deleted. The sound does not change.
#[tauri::command]
pub(super) fn eq_set_entry(
    entry_id: Option<String>,
    app: AppHandle,
) -> Result<UiState, CommandError> {
    change_eq(&app, |control| control.set_eq_entry(entry_id))
}

/// Play another EQ for the editor's A/B, or the user's again with `None`.
/// Nothing is changed or saved.
#[tauri::command]
pub(super) fn eq_audition(settings: Option<GlobalEq>, app: AppHandle) -> Result<(), CommandError> {
    if let Some(settings) = &settings {
        validate(settings)?;
    }
    change_eq(&app, |control| control.set_audition(settings)).map(|_| ())
}

#[tauri::command]
pub(super) fn apply_apo(text: String, app: AppHandle) -> Result<UiState, CommandError> {
    let parsed =
        parse(&text).map_err(|error| CommandError::new("eq.import.invalid", error.to_string()))?;
    set_settings(parsed, app)
}

#[tauri::command]
pub(super) fn export_apo(state: State<'_, AppState>) -> Result<String, CommandError> {
    Ok(export(&current_eq(&state)?))
}

#[tauri::command]
pub(super) fn reset(app: AppHandle) -> Result<UiState, CommandError> {
    set_settings(GlobalEq::default(), app)
}

#[tauri::command]
pub(super) fn preview_response(
    frequencies: Vec<f32>,
    state: State<'_, AppState>,
) -> Result<Vec<f32>, CommandError> {
    let settings = current_eq(&state)?;
    let engine = engine(&settings)?;
    Ok(frequencies
        .into_iter()
        .map(|hz| engine.response_db(hz))
        .collect())
}

#[tauri::command]
pub(super) fn make_band(
    type_name: String,
    frequency_hz: Option<f32>,
    gain_db: Option<f32>,
    q: Option<f32>,
) -> Result<ParametricBand, CommandError> {
    let kind = match type_name.to_ascii_lowercase().as_str() {
        "peaking" | "pk" => nf_eq::FilterKind::Peaking,
        "lowshelf" | "ls" => nf_eq::FilterKind::LowShelf,
        "highshelf" | "hs" => nf_eq::FilterKind::HighShelf,
        "lowpass" | "lp" => nf_eq::FilterKind::LowPass,
        "highpass" | "hp" => nf_eq::FilterKind::HighPass,
        "notch" | "no" => nf_eq::FilterKind::Notch,
        "bandpass" | "bp" => nf_eq::FilterKind::BandPass,
        "allpass" | "ap" => nf_eq::FilterKind::AllPass,
        other => {
            return Err(CommandError::new(
                "eq.band.invalid",
                format!("unknown filter type {other}"),
            ))
        }
    };
    let mut band = ParametricBand {
        kind,
        ..ParametricBand::default()
    };
    if let Some(frequency) = frequency_hz {
        band.frequency_hz = frequency;
    }
    if let Some(gain) = gain_db {
        band.gain_db = gain;
    }
    if let Some(q) = q {
        band.q = q;
    }
    Ok(band)
}

#[cfg(test)]
mod tests;
