use super::{
    export, parse, response_frequencies, AppHandle, AppState, CommandError, CorrectionControl,
    Emitter, EqEngine, GlobalEq, Manager, ResponsePoint, UiState, GRAPHIC_BAND_COUNT,
    RESPONSE_POINTS, SAMPLE_RATE,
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
    let (ui_state, snapshot, renamed) = {
        let mut control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        let output = output.unwrap_or_else(|| control.output().unwrap_or_default().to_string());
        let renamed = names_another_sound(&mut control, |control| change(control, &output));
        (
            state_of(&control, Some(output))?,
            control.snapshot(),
            renamed,
        )
    };
    let _ = app.emit(CORRECTION_EVENT, &snapshot);
    if renamed {
        crate::tray::sync(app, &snapshot);
    }
    Ok(ui_state)
}

/// Make `change`. Returns whether the status names another sound after it. Only
/// then does the tray read everything again, not at each step of a drag.
fn names_another_sound(
    control: &mut CorrectionControl,
    change: impl FnOnce(&mut CorrectionControl),
) -> bool {
    let before = control.snapshot().plays;
    change(control);
    control.snapshot().plays != before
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

#[cfg(test)]
mod tests;
