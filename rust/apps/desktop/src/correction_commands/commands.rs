use super::{
    emit_correction, AppHandle, AppState, BTreeMap, CommandError, CorrectionControl,
    CorrectionSettings, CorrectionSnapshot, Emitter, Manager, OutputSound, Profile, Serialize,
    State,
};
use nf_profile::TargetRef;

/// The Correction stage as it plays now, or as it would play on `output`.
#[tauri::command]
pub fn get_correction(
    output: Option<String>,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    with_control(&app, |control| match output {
        Some(output) => control.snapshot_of(&output),
        None => control.snapshot(),
    })
}

/// The main switch. It rules the correction, the target and the EQ on every
/// profile, and only the user changes it.
#[tauri::command]
pub fn neutrafi_set_enabled(
    enabled: bool,
    app: AppHandle,
) -> Result<CorrectionSnapshot, CommandError> {
    set_neutrafi_enabled(&app, enabled).map_err(CommandError::internal)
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

/// Work with the control. Only a panic while it was held makes this fail.
fn with_control<T>(
    app: &AppHandle,
    work: impl FnOnce(&mut CorrectionControl) -> T,
) -> Result<T, CommandError> {
    app.state::<AppState>()
        .correction
        .lock()
        .map(|mut control| work(&mut control))
        .map_err(|_| CommandError::internal("correction state lock poisoned"))
}

/// Tell every view what plays after another output or another correction was
/// loaded.
fn announce_sound(app: &AppHandle) {
    if let Ok(snapshot) = with_control(app, |control| control.snapshot()) {
        emit_correction(app, &snapshot);
    }
    crate::profile_commands::notify_profile_activated(app);
}

/// The system's default output, which plays unless a group does.
pub(crate) fn default_output() -> Option<String> {
    crate::device_commands::service()
        .backend()
        .default_output_uid()
        .ok()
        .flatten()
}

/// Load the sound of the output in use: a running group, or `output`. A live
/// session does this itself at the moment it moves to an output, so that
/// nothing plays with the wrong sound, and so does a start under way, which
/// changes the list of devices itself. Without one, nothing plays through
/// Neutrafi and any moment is right.
pub(crate) fn load_output_in_use(app: &AppHandle, output: Option<String>) {
    if crate::audio_start::message().is_some() || crate::live_tap_running(&app.state::<AppState>())
    {
        return;
    }
    if let Some(output) = crate::device_commands::running_group_id().or(output) {
        output_starts(app, &output);
    }
}

/// Load the sound of `output`, which starts to play now.
pub(crate) fn output_starts(app: &AppHandle, output: &str) {
    if with_control(app, |control| control.play_on(output)).unwrap_or(false) {
        announce_later(app);
        // Its route may need Neutrafi in the audio path, or no longer need it.
        crate::bit_perfect::sync(app);
    }
}

/// The route the sound has now, or would have if live audio ran. Asks the system
/// for its output, so call it off the main thread.
pub(crate) fn route_in_use(app: &AppHandle) -> nf_live::Route {
    crate::device_commands::running_group_id()
        .or_else(default_output)
        .and_then(|output| with_control(app, |control| control.route_of(&output)).ok())
        .unwrap_or_default()
}

/// Whether a route needs live audio to be heard: the one in use or, on Windows,
/// where every output has a chain of its own, any other. Blocking.
pub(crate) fn route_needs_audio(app: &AppHandle) -> bool {
    if cfg!(target_os = "windows") {
        return with_control(app, |control| control.has_route()).unwrap_or(false);
    }
    !route_in_use(app).is_plain()
}

/// Take over the route in use of every output, see
/// [`CorrectionControl::set_routes`].
pub(crate) fn use_routes(
    app: &AppHandle,
    routes: BTreeMap<String, nf_live::Route>,
    in_use: Option<&str>,
) {
    if with_control(app, |control| control.set_routes(routes, in_use)).unwrap_or(false) {
        crate::bit_perfect::sync(app);
    }
}

/// As [`announce_sound`], on another thread: the engine may be the caller, and
/// a view may ask the engine something.
pub(crate) fn announce_later(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || announce_sound(&app));
}

/// Give an output, or with `None` the one that plays, the correction of a
/// profile. One without a correction, such as Flat, takes it away.
pub(crate) fn set_output_correction(
    app: &AppHandle,
    output: Option<&str>,
    profile: &Profile,
) -> Result<(), CommandError> {
    with_control(app, |control| {
        let output = output.unwrap_or(&control.output).to_string();
        control.set_correction(&output, profile)
    })?
    .map_err(|message| CommandError::new("correction.invalid", message))?;
    announce_sound(app);
    Ok(())
}

/// Play a profile again whose document changed, if it plays now.
pub(crate) fn profile_changed(app: &AppHandle, profile: &Profile) -> Result<(), CommandError> {
    let plays = with_control(app, |control| control.profile_changed(profile))?
        .map_err(|message| CommandError::new("correction.invalid", message))?;
    if plays {
        announce_sound(app);
    }
    Ok(())
}

/// A profile was deleted: take it from the outputs that used it and say so.
pub(crate) fn profile_deleted(app: &AppHandle, id: &str, name: &str) {
    let outputs = with_control(app, |control| control.forget_profile(id)).unwrap_or_default();
    if outputs.is_empty() {
        return;
    }
    announce_sound(app);
    let _ = app.emit(
        crate::output_fallback::OUTPUT_NOTICE_EVENT,
        deleted_notice(name, &outputs),
    );
}

/// "Studio room was deleted. Speakers and Headphones have no correction now."
pub(super) fn deleted_notice(name: &str, outputs: &[String]) -> String {
    let Some((last, others)) = outputs.split_last() else {
        return format!("{name} was deleted.");
    };
    if others.is_empty() {
        format!("{name} was deleted. {last} has no correction now.")
    } else {
        format!(
            "{name} was deleted. {} and {last} have no correction now.",
            others.join(", ")
        )
    }
}

/// The sound of every output that has one, and which output plays.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSounds {
    /// Device uid or group id of the output that plays.
    pub playing: Option<String>,
    pub sounds: BTreeMap<String, OutputSound>,
}

fn output_sounds(app: &AppHandle) -> Result<OutputSounds, CommandError> {
    with_control(app, |control| OutputSounds {
        playing: control.output().map(str::to_string),
        sounds: control.sounds(),
    })
}

#[tauri::command]
pub fn outputs_sounds(app: AppHandle) -> Result<OutputSounds, CommandError> {
    output_sounds(&app)
}

/// Set the preference target of an output.
#[tauri::command]
pub fn outputs_set_target(
    output: String,
    target: TargetRef,
    app: AppHandle,
) -> Result<OutputSounds, CommandError> {
    target
        .validate()
        .map_err(|error| CommandError::new("target.invalid", error.to_string()))?;
    change_sound(&app, |control| control.set_target_of(&output, target))
}

/// Give an output the target and the EQ of another one.
#[tauri::command]
pub fn outputs_copy_sound(
    from: String,
    to: String,
    app: AppHandle,
) -> Result<OutputSounds, CommandError> {
    change_sound(&app, |control| control.copy_sound(&from, &to))
}

/// Forget the correction, the target and the EQ that were set for an output.
#[tauri::command]
pub fn outputs_forget_sound(output: String, app: AppHandle) -> Result<OutputSounds, CommandError> {
    with_control(&app, |control| control.forget_output(&output))?;
    // Its correction went too, so the active profile can be another one.
    announce_sound(&app);
    output_sounds(&app)
}

fn change_sound(
    app: &AppHandle,
    change: impl FnOnce(&mut CorrectionControl),
) -> Result<OutputSounds, CommandError> {
    let snapshot = with_control(app, |control| {
        change(control);
        control.snapshot()
    })?;
    emit_correction(app, &snapshot);
    output_sounds(app)
}

/// Turn the main switch on or off and notify listeners. The windows, the tray
/// item, the command line and the shortcuts all come here.
pub fn set_neutrafi_enabled(app: &AppHandle, enabled: bool) -> Result<CorrectionSnapshot, String> {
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
