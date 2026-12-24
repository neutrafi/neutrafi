//! One action enum and one query enum for the CLI, the control socket and
//! system-wide shortcuts. Every action calls the shared desktop functions
//! that back the Tauri commands, so UI events, tray refreshes and the volume
//! OSD all follow the same path.

use crate::control_ipc::{ControlError, ControlHandler};
use crate::correction_commands::CorrectionSnapshot;
use crate::device_commands;
use crate::{name_match, volume_control, AppState, CommandError};
use nf_profile::Profile;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// The default `volume up` / `volume down` step in percentage points, matching
/// the 2 % keyboard volume-key step.
pub const DEFAULT_VOLUME_STEP_PERCENT: u8 = 2;
const MAX_NAME_BYTES: usize = 256;

/// Everything the CLI or a shortcut can ask the running app to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "name")]
pub enum Action {
    #[serde(rename = "output.set")]
    OutputSet { target: String },
    #[serde(rename = "output.next")]
    OutputNext,
    #[serde(rename = "output.previous")]
    OutputPrevious,
    #[serde(rename = "output.switch_pair")]
    OutputSwitchPair,
    #[serde(rename = "volume.set")]
    VolumeSet { percent: u8 },
    #[serde(rename = "volume.up")]
    VolumeUp { step: Option<u8> },
    #[serde(rename = "volume.down")]
    VolumeDown { step: Option<u8> },
    #[serde(rename = "mute.on")]
    MuteOn,
    #[serde(rename = "mute.off")]
    MuteOff,
    #[serde(rename = "mute.toggle")]
    MuteToggle,
    #[serde(rename = "neutrafi.on")]
    NeutrafiOn,
    #[serde(rename = "neutrafi.off")]
    NeutrafiOff,
    #[serde(rename = "neutrafi.toggle")]
    NeutrafiToggle,
    #[serde(rename = "profile.use")]
    ProfileUse { target: String },
    #[serde(rename = "app.volume")]
    AppVolume { app: String, percent: u8 },
    #[serde(rename = "app.mute.on")]
    AppMuteOn { app: String },
    #[serde(rename = "app.mute.off")]
    AppMuteOff { app: String },
    #[serde(rename = "app.mute.toggle")]
    AppMuteToggle { app: String },
    #[serde(rename = "window.show")]
    WindowShow,
    #[serde(rename = "app.quit")]
    AppQuit,
}

impl Action {
    /// Stable id stored by shortcuts and spoken by the control protocol.
    #[allow(dead_code)]
    pub fn id(&self) -> &'static str {
        match self {
            Self::OutputSet { .. } => "output.set",
            Self::OutputNext => "output.next",
            Self::OutputPrevious => "output.previous",
            Self::OutputSwitchPair => "output.switch_pair",
            Self::VolumeSet { .. } => "volume.set",
            Self::VolumeUp { .. } => "volume.up",
            Self::VolumeDown { .. } => "volume.down",
            Self::MuteOn => "mute.on",
            Self::MuteOff => "mute.off",
            Self::MuteToggle => "mute.toggle",
            Self::NeutrafiOn => "neutrafi.on",
            Self::NeutrafiOff => "neutrafi.off",
            Self::NeutrafiToggle => "neutrafi.toggle",
            Self::ProfileUse { .. } => "profile.use",
            Self::AppVolume { .. } => "app.volume",
            Self::AppMuteOn { .. } => "app.mute.on",
            Self::AppMuteOff { .. } => "app.mute.off",
            Self::AppMuteToggle { .. } => "app.mute.toggle",
            Self::WindowShow => "window.show",
            Self::AppQuit => "app.quit",
        }
    }

    /// Whether the action reads or changes a device on its way.
    fn needs_devices(&self) -> bool {
        !matches!(self, Self::WindowShow | Self::AppQuit)
    }

    /// Validate parameters at the control-socket boundary.
    pub fn validate(&self) -> Result<(), String> {
        let check_target = |label: &str, value: &str| -> Result<(), String> {
            if value.trim().is_empty() {
                return Err(format!("{label} must not be empty"));
            }
            if value.len() > MAX_NAME_BYTES {
                return Err(format!("{label} is longer than {MAX_NAME_BYTES} bytes"));
            }
            if value.chars().any(char::is_control) {
                return Err(format!("{label} contains a control character"));
            }
            Ok(())
        };
        let check_percent = |value: u8| -> Result<(), String> {
            if value > 100 {
                return Err(format!("volume must be between 0 and 100, got {value}"));
            }
            Ok(())
        };
        let check_app_percent = |value: u8| -> Result<(), String> {
            if value > 200 {
                return Err(format!("app level must be between 0 and 200, got {value}"));
            }
            Ok(())
        };
        let check_step = |value: Option<u8>| -> Result<(), String> {
            if let Some(step) = value {
                if step == 0 || step > 100 {
                    return Err(format!("step must be between 1 and 100, got {step}"));
                }
            }
            Ok(())
        };
        match self {
            Self::OutputSet { target } => check_target("output", target),
            Self::ProfileUse { target } => check_target("profile", target),
            Self::AppVolume { app, percent } => {
                check_target("app", app)?;
                check_app_percent(*percent)
            }
            Self::VolumeSet { percent } => check_percent(*percent),
            Self::VolumeUp { step } | Self::VolumeDown { step } => check_step(*step),
            Self::AppMuteOn { app } | Self::AppMuteOff { app } | Self::AppMuteToggle { app } => {
                check_target("app", app)
            }
            Self::OutputNext
            | Self::OutputPrevious
            | Self::OutputSwitchPair
            | Self::MuteOn
            | Self::MuteOff
            | Self::MuteToggle
            | Self::NeutrafiOn
            | Self::NeutrafiOff
            | Self::NeutrafiToggle
            | Self::WindowShow
            | Self::AppQuit => Ok(()),
        }
    }
}

/// Read-only queries over the control socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Query {
    #[serde(rename = "status")]
    Status,
    #[serde(rename = "output.list")]
    OutputList,
    #[serde(rename = "profile.list")]
    ProfileList,
    #[serde(rename = "app.list")]
    AppList,
}

impl Query {
    #[allow(dead_code)]
    pub fn id(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::OutputList => "output.list",
            Self::ProfileList => "profile.list",
            Self::AppList => "app.list",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct NamedRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeStatus {
    pub level: f32,
    pub percent: u32,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchReport {
    pub enabled: bool,
    pub bypassed: bool,
    /// What the main switch does to the sound now, such as "On · Target only".
    pub status: String,
}

impl SwitchReport {
    fn new(sound: &CorrectionSnapshot, engine: &crate::AudioStatus) -> Self {
        Self {
            enabled: sound.settings.enabled,
            bypassed: sound.bypassed,
            status: sound.status(
                engine.running,
                engine.correction_faulted,
                engine.stepped_aside,
            ),
        }
    }
}

/// The part of the status that comes from the sound system, which can be
/// unable to answer while the rest is known.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputsStatus {
    /// The output that plays: the rest of the report is about it.
    pub output: Option<NamedRef>,
    pub volume: Option<VolumeStatus>,
    pub mute: Option<bool>,
    /// Why the three above are missing, in plain words.
    pub outputs_error: Option<String>,
}

impl OutputsStatus {
    fn new(output: Option<(String, String)>, change: volume_control::VolumeChange) -> Self {
        let level = change.level.clamp(0.0, 1.0);
        Self {
            output: output.map(|(id, name)| NamedRef { id, name }),
            volume: Some(VolumeStatus {
                level,
                percent: (level * 100.0).round() as u32,
                path: change.path,
            }),
            mute: Some(change.muted),
            outputs_error: None,
        }
    }

    fn unknown(reason: impl Into<String>) -> Self {
        Self {
            outputs_error: Some(reason.into()),
            ..Self::default()
        }
    }
}

/// The sound system's own words are for the log. Any other error already says
/// what to do.
fn unreadable(what: &str, error: CommandError) -> CommandError {
    if !matches!(error.code.as_str(), "devices.io" | "devices.core_audio") {
        return error;
    }
    tracing::warn!("Could not read the {what}: {}", error.message);
    CommandError::new(
        "devices.unreadable",
        format!("The {what} cannot be read now. Try again in a moment."),
    )
}

async fn read_outputs(app: &AppHandle) -> Result<device_commands::OutputsState, CommandError> {
    device_commands::outputs_state_for(app.clone())
        .await
        .map_err(|error| unreadable("outputs", error))
}

async fn outputs_status(app: &AppHandle) -> OutputsStatus {
    if let Err(waiting) = crate::audio_start::devices_ready() {
        return OutputsStatus::unknown(waiting.message);
    }
    match read_outputs(app).await {
        Ok(outputs) => OutputsStatus::new(
            outputs.playing_output(),
            volume_control::current_in(&app.state::<AppState>()),
        ),
        Err(error) => OutputsStatus::unknown(error.message),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    pub version: String,
    #[serde(flatten)]
    pub outputs: OutputsStatus,
    pub neutrafi: SwitchReport,
    pub active_profile: Option<NamedRef>,
    pub engine: crate::AudioStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputListItem {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputListReport {
    pub active_id: Option<String>,
    pub outputs: Vec<OutputListItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppListItem {
    pub id: String,
    pub name: String,
    pub level: u32,
    pub muted: bool,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppListReport {
    pub apps: Vec<AppListItem>,
    pub per_app_volume: bool,
    pub per_app_mute: bool,
    pub detail: Option<String>,
}

fn app_store(app: &AppHandle) -> crate::profile_store::ProfileStore {
    app.state::<crate::profile_store::ProfileStore>()
        .inner()
        .clone()
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, CommandError> {
    serde_json::to_value(value)
        .map_err(|error| CommandError::internal(format!("could not serialize result: {error}")))
}

fn output_result(state: &device_commands::OutputsState) -> Value {
    match state.playing_output() {
        Some((id, name)) => json!({"output": {"id": id, "name": name}}),
        None => json!({"output": null}),
    }
}

fn notify_output_changed(app: &AppHandle) {
    let _ = app.emit("device://changed", ());
    crate::tray::refresh(app);
}

fn resolve_target(target: &str, items: &[(String, String)]) -> Result<String, CommandError> {
    name_match::resolve_name(target, items).map_err(name_match::MatchError::into_command_error)
}

fn app_change_result(
    state: &device_commands::AppsState,
    target: &str,
) -> Result<Value, CommandError> {
    let rows = state.saved_apps();
    let items: Vec<(String, String)> = rows
        .iter()
        .map(|(id, name, _, _, _)| (id.clone(), name.clone()))
        .collect();
    let id = match resolve_target(target, &items) {
        Ok(id) => id,
        Err(_) => state
            .hidden_apps()
            .into_iter()
            .find(|(id, _, _, _, _)| id.eq_ignore_ascii_case(target))
            .map(|(id, _, _, _, _)| id)
            .ok_or_else(|| {
                CommandError::new("name.not_found", format!("nothing matches `{target}`"))
            })?,
    };
    let row = rows
        .into_iter()
        .find(|(row_id, _, _, _, _)| row_id == &id)
        .or_else(|| {
            state
                .hidden_apps()
                .into_iter()
                .find(|(row_id, _, _, _, _)| row_id == &id)
        })
        .ok_or_else(|| CommandError::new("apps.not_found", "That app is no longer in the list."))?;
    let (id, name, level, muted, status) = row;
    let note = if status == "excluded" {
        Some("The app is excluded, so Neutrafi does not change its sound.".to_string())
    } else {
        state.levels_wait()
    };
    Ok(json!({
        "app": {"id": id, "name": name, "level": level, "muted": muted},
        "note": note,
    }))
}

async fn status_report(app: &AppHandle) -> Result<StatusReport, CommandError> {
    let state = app.state::<AppState>();
    let store = app_store(app);
    let outputs = outputs_status(app).await;
    let snapshot = {
        let control = state
            .correction
            .lock()
            .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
        control.snapshot()
    };
    let list = store.list().map_err(CommandError::from)?;
    let active_profile = list.active_id.and_then(|id| {
        list.profiles
            .into_iter()
            .find(|profile| profile.id == id)
            .map(|profile| NamedRef {
                id: profile.id,
                name: profile.name,
            })
    });
    let engine = crate::audio_status_for(&state)?;
    Ok(StatusReport {
        version: env!("CARGO_PKG_VERSION").to_string(),
        outputs,
        neutrafi: SwitchReport::new(&snapshot, &engine),
        active_profile,
        engine,
    })
}

/// Run one read-only query against the running desktop.
pub async fn execute_query(app: &AppHandle, query: Query) -> Result<Value, CommandError> {
    if matches!(query, Query::OutputList | Query::AppList) {
        crate::audio_start::devices_ready()?;
    }
    match query {
        Query::Status => to_value(&status_report(app).await?),
        Query::OutputList => {
            let state = read_outputs(app).await?;
            let active_id = state.playing_output().map(|(id, _)| id);
            let outputs = state
                .connected_outputs()
                .into_iter()
                .map(|(id, name)| OutputListItem {
                    active: active_id.as_deref() == Some(id.as_str()),
                    id,
                    name,
                })
                .collect();
            to_value(&OutputListReport { active_id, outputs })
        }
        Query::ProfileList => {
            let store = app_store(app);
            let list = store.list().map_err(CommandError::from)?;
            to_value(&list)
        }
        Query::AppList => {
            let state = device_commands::apps_state_for(app.clone())
                .await
                .map_err(|error| unreadable("apps", error))?;
            let (per_app_volume, per_app_mute, detail) = state.capability_summary();
            let apps = state
                .saved_apps()
                .into_iter()
                .map(|(id, name, level, muted, status)| AppListItem {
                    id,
                    name,
                    level,
                    muted,
                    status,
                })
                .collect();
            to_value(&AppListReport {
                apps,
                per_app_volume,
                per_app_mute,
                detail,
            })
        }
    }
}

async fn output_action(app: &AppHandle, kind: OutputAction) -> Result<Value, CommandError> {
    let outputs = read_outputs(app).await?;
    let state = match kind {
        OutputAction::Set(target) => {
            let id = resolve_target(&target, &outputs.connected_outputs())?;
            device_commands::select_output(app.clone(), id).await?
        }
        OutputAction::Next => device_commands::step_output(app.clone(), true).await?,
        OutputAction::Previous => device_commands::step_output(app.clone(), false).await?,
        OutputAction::SwitchPair => device_commands::outputs_switch_pair(app.clone()).await?,
    };
    notify_output_changed(app);
    Ok(output_result(&state))
}

enum OutputAction {
    Set(String),
    Next,
    Previous,
    SwitchPair,
}

async fn activate_profile_action(app: &AppHandle, target: String) -> Result<Value, CommandError> {
    let store = app_store(app);
    let list = store.list().map_err(CommandError::from)?;
    let items: Vec<(String, String)> = list
        .profiles
        .into_iter()
        .map(|profile| (profile.id, profile.name))
        .collect();
    let id = resolve_target(&target, &items)?;
    let profile: Profile = crate::activate_profile(app, store, id, None).await?;
    Ok(json!({"profile": {"id": profile.id, "name": profile.name}}))
}

/// Execute one action against the running desktop. The single entry shared by
/// the CLI and system-wide shortcuts.
pub async fn execute_action(app: &AppHandle, action: Action) -> Result<Value, CommandError> {
    action
        .validate()
        .map_err(|message| CommandError::new("invalid_params", message))?;
    if action.needs_devices() {
        crate::audio_start::devices_ready()?;
    }
    match action {
        Action::OutputSet { target } => output_action(app, OutputAction::Set(target)).await,
        Action::OutputNext => output_action(app, OutputAction::Next).await,
        Action::OutputPrevious => output_action(app, OutputAction::Previous).await,
        Action::OutputSwitchPair => output_action(app, OutputAction::SwitchPair).await,
        Action::VolumeSet { percent } => {
            let change = volume_control::apply_set_level(app, f32::from(percent) / 100.0, None)?;
            crate::osd::poke();
            to_value(&change)
        }
        Action::VolumeUp { step } => {
            let step = step.unwrap_or(DEFAULT_VOLUME_STEP_PERCENT);
            let change = volume_control::apply_step(app, f32::from(step) / 100.0)?;
            crate::osd::poke();
            to_value(&change)
        }
        Action::VolumeDown { step } => {
            let step = step.unwrap_or(DEFAULT_VOLUME_STEP_PERCENT);
            let change = volume_control::apply_step(app, -f32::from(step) / 100.0)?;
            crate::osd::poke();
            to_value(&change)
        }
        Action::MuteOn => {
            let change = volume_control::apply_set_muted(app, true)?;
            crate::osd::poke();
            to_value(&change)
        }
        Action::MuteOff => {
            let change = volume_control::apply_set_muted(app, false)?;
            crate::osd::poke();
            to_value(&change)
        }
        Action::MuteToggle => {
            let change = volume_control::apply_toggle_mute(app)?;
            crate::osd::poke();
            to_value(&change)
        }
        Action::NeutrafiOn => switch_action(app, Some(true)).await,
        Action::NeutrafiOff => switch_action(app, Some(false)).await,
        Action::NeutrafiToggle => switch_action(app, None).await,
        Action::ProfileUse { target } => activate_profile_action(app, target).await,
        Action::AppVolume {
            app: target,
            percent,
        } => {
            let state = device_commands::set_app_level_target(
                app.clone(),
                target.clone(),
                f32::from(percent),
            )
            .await?;
            app_change_result(&state, &target)
        }
        Action::AppMuteOn { app: target } => {
            let state =
                device_commands::set_app_muted_target(app.clone(), target.clone(), Some(true))
                    .await?;
            app_change_result(&state, &target)
        }
        Action::AppMuteOff { app: target } => {
            let state =
                device_commands::set_app_muted_target(app.clone(), target.clone(), Some(false))
                    .await?;
            app_change_result(&state, &target)
        }
        Action::AppMuteToggle { app: target } => {
            let state =
                device_commands::set_app_muted_target(app.clone(), target.clone(), None).await?;
            app_change_result(&state, &target)
        }
        Action::WindowShow => {
            crate::tray::open_main(app, None, None, None);
            Ok(Value::Null)
        }
        Action::AppQuit => {
            // Reply only after the survey confirmation is answered, so the CLI
            // can report whether the app quit or the person kept it open.
            let (sender, receiver) = std::sync::mpsc::channel();
            let main_app = app.clone();
            app.run_on_main_thread(move || {
                crate::tray::confirm_quit(&main_app, move |quit| {
                    let _ = sender.send(quit);
                });
            })
            .map_err(|error| CommandError::internal(error.to_string()))?;
            let quit = tauri::async_runtime::spawn_blocking(move || receiver.recv())
                .await
                .map_err(|error| CommandError::internal(error.to_string()))?
                // Another request's question is open; the CLI says to answer it.
                .map_err(|_| CommandError::new("timeout", "the quit question is already open"))?;
            if !quit {
                return Err(CommandError::new("cancelled", "cancelled"));
            }
            // Let the control reply reach the CLI before exiting.
            let exit_app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                let _ = exit_app
                    .clone()
                    .run_on_main_thread(move || exit_app.exit(0));
            });
            Ok(json!({"quit": true}))
        }
    }
}

async fn switch_action(app: &AppHandle, requested: Option<bool>) -> Result<Value, CommandError> {
    let enabled = match requested {
        Some(enabled) => enabled,
        None => {
            let state = app.state::<AppState>();
            let control = state
                .correction
                .lock()
                .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
            !control.is_enabled()
        }
    };
    let snapshot = crate::correction_commands::set_neutrafi_enabled(app, enabled)
        .map_err(|message| CommandError::new("correction.invalid", message))?;
    // Neutrafi is only heard while system audio runs: start it, as the tray does.
    if enabled
        && crate::host_commands::live_correction_supported()
        && !crate::live_tap_running(&app.state::<AppState>())
    {
        crate::start_audio(app.clone(), app.state()).await?;
    }
    let engine = crate::audio_status_for(&app.state::<AppState>())?;
    let mut report = to_value(&SwitchReport::new(&snapshot, &engine))?;
    report["running"] = json!(engine.running);
    Ok(report)
}

/// Production handler for the control socket.
pub struct DesktopControl {
    app: AppHandle,
}

impl DesktopControl {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl ControlHandler for DesktopControl {
    fn query(&self, query: Query) -> Result<Value, ControlError> {
        tauri::async_runtime::block_on(execute_query(&self.app, query)).map_err(ControlError::from)
    }

    fn action(&self, action: Action) -> Result<Value, ControlError> {
        tauri::async_runtime::block_on(execute_action(&self.app, action))
            .map_err(ControlError::from)
    }
}

#[cfg(test)]
mod tests;
