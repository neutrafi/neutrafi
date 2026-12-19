use super::{
    export, parse, response_frequencies, AppState, CommandError, EqEngine, GlobalEq,
    ParametricBand, ResponsePoint, State, UiState, GRAPHIC_BAND_COUNT, RESPONSE_POINTS,
    SAMPLE_RATE,
};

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

pub(super) fn ui_state(settings: GlobalEq) -> Result<UiState, CommandError> {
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
        response,
    })
}

pub(crate) fn current_settings(state: &State<'_, AppState>) -> Result<GlobalEq, CommandError> {
    state
        .settings
        .lock()
        .map_err(|_| CommandError::internal("EQ state lock poisoned"))
        .map(|settings| settings.clone())
}

pub(super) fn replace_settings(
    state: &State<'_, AppState>,
    settings: GlobalEq,
) -> Result<UiState, CommandError> {
    settings
        .validate()
        .map_err(|error| CommandError::new("eq.invalid", error.to_string()))?;
    let mut guard = state
        .settings
        .lock()
        .map_err(|_| CommandError::internal("EQ state lock poisoned"))?;
    *guard = settings.clone();
    drop(guard);
    if let Ok(mut control) = state.correction.lock() {
        control.set_eq(settings.clone());
    }
    ui_state(settings)
}

#[tauri::command]
pub(crate) fn get_state(state: State<'_, AppState>) -> Result<UiState, CommandError> {
    ui_state(current_settings(&state)?)
}

#[tauri::command]
pub(crate) fn set_settings(
    settings: GlobalEq,
    state: State<'_, AppState>,
) -> Result<UiState, CommandError> {
    replace_settings(&state, settings)
}

#[tauri::command]
pub(super) fn apply_apo(text: String, state: State<'_, AppState>) -> Result<UiState, CommandError> {
    let parsed =
        parse(&text).map_err(|error| CommandError::new("eq.import.invalid", error.to_string()))?;
    replace_settings(&state, parsed)
}

#[tauri::command]
pub(super) fn export_apo(state: State<'_, AppState>) -> Result<String, CommandError> {
    Ok(export(&current_settings(&state)?))
}

#[tauri::command]
pub(super) fn reset(state: State<'_, AppState>) -> Result<UiState, CommandError> {
    replace_settings(&state, GlobalEq::default())
}

#[tauri::command]
pub(super) fn preview_response(
    frequencies: Vec<f32>,
    state: State<'_, AppState>,
) -> Result<Vec<f32>, CommandError> {
    let settings = current_settings(&state)?;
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
