//! One action enum and one query enum for the CLI, the control socket and
//! future global shortcuts. Every action calls the shared desktop functions
//! that back the Tauri commands, so UI events, tray refreshes and the volume
//! OSD all follow the same path.

use crate::control_ipc::{ControlError, ControlHandler};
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
    #[serde(rename = "correction.on")]
    CorrectionOn,
    #[serde(rename = "correction.off")]
    CorrectionOff,
    #[serde(rename = "correction.toggle")]
    CorrectionToggle,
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
            Self::VolumeSet { .. } => "volume.set",
            Self::VolumeUp { .. } => "volume.up",
            Self::VolumeDown { .. } => "volume.down",
            Self::MuteOn => "mute.on",
            Self::MuteOff => "mute.off",
            Self::MuteToggle => "mute.toggle",
            Self::CorrectionOn => "correction.on",
            Self::CorrectionOff => "correction.off",
            Self::CorrectionToggle => "correction.toggle",
            Self::ProfileUse { .. } => "profile.use",
            Self::AppVolume { .. } => "app.volume",
            Self::AppMuteOn { .. } => "app.mute.on",
            Self::AppMuteOff { .. } => "app.mute.off",
            Self::AppMuteToggle { .. } => "app.mute.toggle",
            Self::WindowShow => "window.show",
            Self::AppQuit => "app.quit",
        }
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
            | Self::MuteOn
            | Self::MuteOff
            | Self::MuteToggle
            | Self::CorrectionOn
            | Self::CorrectionOff
            | Self::CorrectionToggle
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
pub struct CorrectionStatus {
    pub enabled: bool,
    pub bypassed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    pub version: String,
    pub output: Option<NamedRef>,
    pub volume: VolumeStatus,
    pub mute: bool,
    pub correction: CorrectionStatus,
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

fn active_profile_id(store: &crate::profile_store::ProfileStore) -> Option<String> {
    store.list().ok().and_then(|list| list.active_id)
}

fn output_result(state: &device_commands::OutputsState) -> Value {
    match state.active_output() {
        Some((id, name)) => json!({"output": {"id": id, "name": name}}),
        None => json!({"output": null}),
    }
}

fn notify_output_changed(
    app: &AppHandle,
    before_profile: Option<String>,
    store: &crate::profile_store::ProfileStore,
) {
    if active_profile_id(store) != before_profile {
        let _ = app.emit(crate::tray::PROFILE_EVENT, ());
    }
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
    let (id, name, level, muted, _) = row;
    Ok(json!({"app": {"id": id, "name": name, "level": level, "muted": muted}}))
}

async fn status_report(app: &AppHandle) -> Result<StatusReport, CommandError> {
    let state = app.state::<AppState>();
    let store = app_store(app);
    let outputs = device_commands::outputs_state_for(app.clone(), store.clone()).await?;
    let output = outputs
        .active_output()
        .map(|(id, name)| NamedRef { id, name });

    let change = volume_control::current(device_commands::service().backend(), &state.correction);
    let volume = VolumeStatus {
        level: change.level.clamp(0.0, 1.0),
        percent: (change.level.clamp(0.0, 1.0) * 100.0).round() as u32,
        path: change.path,
    };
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
        output,
        volume,
        mute: change.muted,
        correction: CorrectionStatus {
            enabled: snapshot.settings.enabled,
            bypassed: snapshot.bypassed,
        },
        active_profile,
        engine,
    })
}

/// Run one read-only query against the running desktop.
pub async fn execute_query(app: &AppHandle, query: Query) -> Result<Value, CommandError> {
    match query {
        Query::Status => to_value(&status_report(app).await?),
        Query::OutputList => {
            let store = app_store(app);
            let state = device_commands::outputs_state_for(app.clone(), store).await?;
            let active_id = state.active_output().map(|(id, _)| id);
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
            let state = device_commands::apps_state_for(app.clone()).await?;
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
    let store = app_store(app);
    let before_profile = active_profile_id(&store);
    let state = match kind {
        OutputAction::Set(target) => {
            let state = device_commands::outputs_state_for(app.clone(), store.clone()).await?;
            let id = resolve_target(&target, &state.connected_outputs())?;
            device_commands::select_output(app.clone(), store.clone(), id).await?
        }
        OutputAction::Next => {
            device_commands::step_output(app.clone(), store.clone(), true).await?
        }
        OutputAction::Previous => {
            device_commands::step_output(app.clone(), store.clone(), false).await?
        }
    };
    notify_output_changed(app, before_profile, &store);
    Ok(output_result(&state))
}

enum OutputAction {
    Set(String),
    Next,
    Previous,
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
    let profile: Profile = crate::activate_profile(app, store, id).await?;
    Ok(json!({"profile": {"id": profile.id, "name": profile.name}}))
}

/// Execute one action against the running desktop. The single entry shared by
/// the CLI and future global shortcuts.
pub async fn execute_action(app: &AppHandle, action: Action) -> Result<Value, CommandError> {
    action
        .validate()
        .map_err(|message| CommandError::new("invalid_params", message))?;
    match action {
        Action::OutputSet { target } => output_action(app, OutputAction::Set(target)).await,
        Action::OutputNext => output_action(app, OutputAction::Next).await,
        Action::OutputPrevious => output_action(app, OutputAction::Previous).await,
        Action::VolumeSet { percent } => {
            let change = volume_control::apply_set_level(app, f32::from(percent) / 100.0)?;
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
        Action::CorrectionOn => correction_action(app, Some(true)).await,
        Action::CorrectionOff => correction_action(app, Some(false)).await,
        Action::CorrectionToggle => correction_action(app, None).await,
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
            let quit =
                tauri::async_runtime::spawn_blocking(move || receiver.recv().unwrap_or(false))
                    .await
                    .map_err(|error| CommandError::internal(error.to_string()))?;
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

async fn correction_action(
    app: &AppHandle,
    requested: Option<bool>,
) -> Result<Value, CommandError> {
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
    let snapshot = crate::correction_commands::set_correction_enabled(app, enabled)
        .map_err(|message| CommandError::new("correction.invalid", message))?;
    // Correction is only heard while system audio runs: start it, as the tray does.
    if enabled
        && crate::host_commands::live_correction_supported()
        && !crate::live_tap_running(&app.state::<AppState>())
    {
        crate::start_audio(app.clone(), app.state()).await?;
    }
    Ok(json!({
        "enabled": snapshot.settings.enabled,
        "bypassed": snapshot.bypassed,
        "running": crate::live_tap_running(&app.state::<AppState>()),
    }))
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
mod tests {
    use super::*;

    fn all_actions() -> Vec<Action> {
        vec![
            Action::OutputSet {
                target: "usb".to_string(),
            },
            Action::OutputNext,
            Action::OutputPrevious,
            Action::VolumeSet { percent: 40 },
            Action::VolumeUp { step: Some(5) },
            Action::VolumeDown { step: None },
            Action::MuteOn,
            Action::MuteOff,
            Action::MuteToggle,
            Action::CorrectionOn,
            Action::CorrectionOff,
            Action::CorrectionToggle,
            Action::ProfileUse {
                target: "flat".to_string(),
            },
            Action::AppVolume {
                app: "com.spotify.client".to_string(),
                percent: 30,
            },
            Action::AppMuteOn {
                app: "com.spotify.client".to_string(),
            },
            Action::AppMuteOff {
                app: "com.spotify.client".to_string(),
            },
            Action::AppMuteToggle {
                app: "com.spotify.client".to_string(),
            },
            Action::WindowShow,
            Action::AppQuit,
        ]
    }

    #[test]
    fn action_ids_match_serialized_names() {
        let mut ids = std::collections::HashSet::new();
        for action in all_actions() {
            let value = serde_json::to_value(&action).expect("serialize");
            assert_eq!(value["name"], action.id(), "{action:?}");
            assert!(ids.insert(action.id().to_string()), "duplicate id");
            let parsed: Action = serde_json::from_value(value).expect("deserialize");
            assert_eq!(parsed, action);
            action.validate().expect("valid action");
        }
    }

    #[test]
    fn action_validation_rejects_bad_parameters() {
        assert!(Action::OutputSet {
            target: "  ".to_string()
        }
        .validate()
        .is_err());
        assert!(Action::ProfileUse {
            target: "x".repeat(MAX_NAME_BYTES + 1)
        }
        .validate()
        .is_err());
        assert!(Action::VolumeSet { percent: 101 }.validate().is_err());
        assert!(Action::VolumeUp { step: Some(0) }.validate().is_err());
        assert!(Action::VolumeDown { step: Some(101) }.validate().is_err());
        assert!(Action::AppVolume {
            app: "x".to_string(),
            percent: 201
        }
        .validate()
        .is_err());
        assert!(Action::AppVolume {
            app: "x".to_string(),
            percent: 150
        }
        .validate()
        .is_ok());
        assert!(Action::AppMuteOn { app: String::new() }.validate().is_err());
        assert!(Action::VolumeUp { step: Some(1) }.validate().is_ok());
        assert!(Action::AppMuteToggle {
            app: "com.example.app".to_string()
        }
        .validate()
        .is_ok());
    }

    #[test]
    fn query_ids_match_wire_names() {
        for query in [
            Query::Status,
            Query::OutputList,
            Query::ProfileList,
            Query::AppList,
        ] {
            let value = serde_json::to_value(query).expect("serialize");
            assert_eq!(value, query.id());
            let parsed: Query = serde_json::from_value(value).expect("deserialize");
            assert_eq!(parsed, query);
        }
    }
}
