use super::{
    export, parse, response_frequencies, AppHandle, AppState, CommandError, CorrectionControl,
    Emitter, EqEngine, GlobalEq, Manager, ParametricBand, ResponsePoint, UiState,
    GRAPHIC_BAND_COUNT, RESPONSE_POINTS, SAMPLE_RATE,
};
use crate::correction_commands::{OutputSound, CORRECTION_EVENT};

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
    output: String,
    OutputSound {
        eq: settings,
        eq_entry: entry_id,
        ..
    }: OutputSound,
    suggested_preamp_db: f32,
) -> Result<UiState, CommandError> {
    let engine = engine(&settings)?;
    let frequencies = response_frequencies(20.0, 20_000.0, RESPONSE_POINTS);
    let side = |channel| -> Vec<ResponsePoint> {
        frequencies
            .iter()
            .map(|hz| ResponsePoint {
                hz: *hz,
                db: engine.channel_response_db(channel, *hz),
            })
            .collect()
    };
    let response = side(0);
    let response_right = Some(side(1)).filter(|right| *right != response);
    Ok(UiState {
        output,
        stage_count: engine.stage_count(),
        band_count: settings.parametric.bands.len(),
        graphic_band_count: GRAPHIC_BAND_COUNT,
        suggested_preamp_db,
        sample_rate: SAMPLE_RATE,
        settings,
        entry_id,
        response,
        response_right,
    })
}

/// The EQ of `output`, or of the one that plays with `None`.
fn eq_of(app: &AppHandle, output: Option<String>) -> Result<GlobalEq, CommandError> {
    let state = app.state::<AppState>();
    let control = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
    let output = output.unwrap_or_else(|| control.output().unwrap_or_default().to_string());
    Ok(control.sound_of(&output).eq)
}

/// The EQ page of `control` for `output`, or for the one that plays.
fn state_of(control: &CorrectionControl, output: Option<String>) -> Result<UiState, CommandError> {
    let output = output.unwrap_or_else(|| control.output().unwrap_or_default().to_string());
    let sound = control.sound_of(&output);
    let suggested_preamp_db = control.suggested_preamp_db(&output);
    ui_state(output, sound, suggested_preamp_db)
}

fn validate(eq: &GlobalEq) -> Result<(), CommandError> {
    eq.validate()
        .map_err(|error| CommandError::new("eq.invalid", error.to_string()))
}

/// Change the EQ of `output`, or of the one that plays with `None`, where it
/// lives, and tell every view. The headroom follows the EQ, so views of it
/// learn about the change through the correction event.
fn change_eq(
    app: &AppHandle,
    output: Option<String>,
    change: impl FnOnce(&mut CorrectionControl, &str),
) -> Result<UiState, CommandError> {
    let state = app.state::<AppState>();
    let (ui_state, snapshot) = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        let output = output.unwrap_or_else(|| control.output().unwrap_or_default().to_string());
        change(&mut control, &output);
        (state_of(&control, Some(output))?, control.snapshot())
    };
    let _ = app.emit(CORRECTION_EVENT, &snapshot);
    Ok(ui_state)
}

#[tauri::command]
pub(crate) fn get_state(output: Option<String>, app: AppHandle) -> Result<UiState, CommandError> {
    let state = app.state::<AppState>();
    let control = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
    state_of(&control, output)
}

#[tauri::command]
pub(crate) fn set_settings(
    settings: GlobalEq,
    output: Option<String>,
    app: AppHandle,
) -> Result<UiState, CommandError> {
    validate(&settings)?;
    change_eq(&app, output, |control, output| {
        control.set_eq_of(output, settings);
    })
}

/// Load a library entry (or, with no entry, a new EQ) in place of the EQ.
#[tauri::command]
pub(super) fn eq_load(
    settings: GlobalEq,
    entry_id: Option<String>,
    output: Option<String>,
    app: AppHandle,
) -> Result<UiState, CommandError> {
    validate(&settings)?;
    change_eq(&app, output, |control, output| {
        control.set_eq_of(output, settings);
        control.set_eq_entry_of(output, entry_id);
    })
}

/// Record which library entry the EQ belongs to, after it was saved to one or
/// its entry was deleted. The sound does not change.
#[tauri::command]
pub(super) fn eq_set_entry(
    entry_id: Option<String>,
    output: Option<String>,
    app: AppHandle,
) -> Result<UiState, CommandError> {
    change_eq(&app, output, |control, output| {
        control.set_eq_entry_of(output, entry_id);
    })
}

/// Play another EQ for the editor's A/B, or the user's again with `None`. It
/// is heard on the output that plays. Nothing is changed or saved.
#[tauri::command]
pub(super) fn eq_audition(settings: Option<GlobalEq>, app: AppHandle) -> Result<(), CommandError> {
    if let Some(settings) = &settings {
        validate(settings)?;
    }
    change_eq(&app, None, |control, _| control.set_audition(settings)).map(|_| ())
}

#[tauri::command]
pub(super) fn apply_apo(
    text: String,
    output: Option<String>,
    app: AppHandle,
) -> Result<UiState, CommandError> {
    let parsed =
        parse(&text).map_err(|error| CommandError::new("eq.import.invalid", error.to_string()))?;
    set_settings(parsed, output, app)
}

#[tauri::command]
pub(super) fn export_apo(output: Option<String>, app: AppHandle) -> Result<String, CommandError> {
    Ok(export(&eq_of(&app, output)?))
}

#[tauri::command]
pub(super) fn reset(output: Option<String>, app: AppHandle) -> Result<UiState, CommandError> {
    set_settings(GlobalEq::default(), output, app)
}

#[tauri::command]
pub(super) fn preview_response(
    frequencies: Vec<f32>,
    app: AppHandle,
) -> Result<Vec<f32>, CommandError> {
    let engine = engine(&eq_of(&app, None)?)?;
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
