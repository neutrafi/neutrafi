//! Desktop Tauri commands for the Neutrafi Remote phone companion.
//!
//! Remote is **off by default**. Nothing binds, advertises or generates a
//! certificate until the user calls [`remote_enable`]. The server core lives in
//! the GPL-3.0 `nf-remote-server` crate; this module only supplies the desktop
//! state seam and Tauri command shapes.

use crate::profile_store::{ProfileList, ProfileStore, StoreError};
use neutrafi_desktop::survey_session::{SurveyError, SurveyEvent, SurveyHub, SurveySnapshot};
use nf_remote_proto::{
    OutputInfo, ProfileKind, ProfileSummary as RemoteProfileSummary, State as RemoteState,
    SurveyEndReason, SurveyRole,
};
use nf_remote_server::{
    profile_not_available, BackendError, CaptureOutcome, CapturedPoint, PairedDevice,
    RemoteBackend, RemoteServer, RemoteServerConfig, ServerError, SurveySession,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager, State};

/// Default remote data directory under the app-data folder.
const REMOTE_DIR: &str = "remote";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairing {
    pub code: String,
    pub uri: String,
    pub expires_at_ms: u64,
    pub expires_in_sec: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    /// The user has switched Remote on for this app run.
    pub enabled: bool,
    /// The listener is running.
    pub running: bool,
    pub desktop_name: String,
    pub pin: Option<String>,
    pub port: Option<u16>,
    pub host: Option<String>,
    pub path: Option<String>,
    pub mdns: bool,
    pub pairing: Option<RemotePairing>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDevices {
    pub devices: Vec<PairedDevice>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSurveyStatus {
    /// Whether a survey is accepting phone captures.
    pub active: bool,
    /// Current survey snapshot, when active.
    pub survey: Option<SurveySnapshot>,
    /// Arming details while a pairing window is open.
    pub pairing: Option<RemotePairing>,
    /// The remote listener status this survey belongs to.
    pub remote: RemoteStatus,
}

/// Structured command error, matching the `{ code, message }` shape the UI
/// already normalizes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteError {
    pub code: String,
    pub message: String,
}

impl RemoteError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl From<ServerError> for RemoteError {
    fn from(error: ServerError) -> Self {
        Self::new("remote", error.to_string())
    }
}

impl From<StoreError> for RemoteError {
    fn from(error: StoreError) -> Self {
        Self::new("remote.store", error.to_string())
    }
}

impl From<std::io::Error> for RemoteError {
    fn from(error: std::io::Error) -> Self {
        Self::new("remote.io", error.to_string())
    }
}

impl From<SurveyError> for RemoteError {
    fn from(error: SurveyError) -> Self {
        let code = match error {
            SurveyError::AlreadyActive => "remote.survey.active",
            SurveyError::NotActive => "remote.survey.not_active",
            SurveyError::InvalidSweep(_) => "remote.survey.sweep",
            SurveyError::Io(_) | SurveyError::Sidecar(_) => "remote.survey.io",
            _ => "remote.survey",
        };
        Self::new(code, error.to_string())
    }
}

/// In-memory control state. There is no shared desktop volume object in this
/// slice; when one exists, replace this struct rather than layering another
/// source of truth on top.
#[derive(Debug, Clone)]
struct AudioState {
    volume: f64,
    mute: bool,
    correction_enabled: bool,
    bypassed: bool,
    output: Option<OutputInfo>,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            volume: 68.0,
            mute: false,
            correction_enabled: true,
            bypassed: false,
            output: Some(OutputInfo {
                device_id: "system-default".to_string(),
                name: "System output".to_string(),
                sample_rate_hz: 48_000,
                channels: 2,
            }),
        }
    }
}

/// Backend implementation over the profile store plus the in-memory controls.
#[derive(Debug, Clone)]
struct DesktopRemoteBackend {
    store: ProfileStore,
    audio: Arc<Mutex<AudioState>>,
    surveys: Arc<SurveyHub>,
}

impl DesktopRemoteBackend {
    fn new(store: ProfileStore, surveys: Arc<SurveyHub>) -> Self {
        Self {
            store,
            audio: Arc::new(Mutex::new(AudioState::default())),
            surveys,
        }
    }

    fn audio(&self) -> Result<std::sync::MutexGuard<'_, AudioState>, BackendError> {
        self.audio
            .lock()
            .map_err(|_| BackendError::internal("The desktop audio state is unavailable."))
    }

    fn store_error(error: StoreError) -> BackendError {
        match error {
            StoreError::NotFound(id) => profile_not_available(&id),
            StoreError::InvalidId(id) => BackendError::new(
                nf_remote_proto::ErrorCode::InvalidArgument,
                format!("Invalid profile id `{id}`."),
                false,
            ),
            other => BackendError::internal(other.to_string()),
        }
    }
}

impl RemoteBackend for DesktopRemoteBackend {
    fn state(&self) -> RemoteState {
        let list = self.store.list().unwrap_or(ProfileList {
            profiles: Vec::new(),
            active_id: None,
        });
        let audio = self.audio.lock().ok();
        let (volume, mute, correction_enabled, bypassed, output) = audio
            .as_deref()
            .map(|audio| {
                (
                    audio.volume,
                    audio.mute,
                    audio.correction_enabled,
                    audio.bypassed,
                    audio.output.clone(),
                )
            })
            .unwrap_or((0.0, false, false, false, None));
        RemoteState {
            seq: 0,
            volume,
            mute,
            correction_enabled,
            bypassed,
            active_profile_id: list.active_id.clone(),
            profiles: list
                .profiles
                .iter()
                .map(|profile| RemoteProfileSummary {
                    id: profile.id.clone(),
                    name: profile.name.clone(),
                    kind: profile_kind(&profile.kind),
                    correction_enabled: profile.kind != "flat",
                })
                .collect(),
            output,
            headroom_db: 0.0,
            survey: None,
            updated_at: None,
        }
    }

    fn set_volume(&self, volume: f64) -> Result<(), BackendError> {
        self.audio()?.volume = volume.clamp(0.0, 100.0);
        Ok(())
    }

    fn set_mute(&self, mute: bool) -> Result<(), BackendError> {
        self.audio()?.mute = mute;
        Ok(())
    }

    fn set_correction(&self, enabled: bool) -> Result<(), BackendError> {
        // Bypass is intentionally independent: disabling Correction while a
        // hold is active leaves `bypassed` true until release.
        self.audio()?.correction_enabled = enabled;
        Ok(())
    }

    fn bypass_hold(&self) -> Result<(), BackendError> {
        let mut audio = self.audio()?;
        audio.bypassed = audio.correction_enabled;
        Ok(())
    }

    fn bypass_release(&self) -> Result<(), BackendError> {
        self.audio()?.bypassed = false;
        Ok(())
    }

    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError> {
        let list = self.store.list().map_err(Self::store_error)?;
        let row = list
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .ok_or_else(|| profile_not_available(profile_id))?;
        let kind = row.kind.clone();
        self.store.activate(profile_id).map_err(Self::store_error)?;
        let mut audio = self.audio()?;
        audio.correction_enabled = kind != "flat";
        audio.bypassed = false;
        Ok(())
    }

    fn join_survey(
        &self,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        self.surveys.join(survey_id, role)
    }

    fn capture_complete(&self, capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        self.surveys.capture_complete(capture)
    }
}

fn profile_kind(kind: &str) -> ProfileKind {
    match kind {
        "room" => ProfileKind::Speaker,
        "headphone" => ProfileKind::Headphone,
        _ => ProfileKind::None,
    }
}

struct RemoteManager {
    data_dir: PathBuf,
    surveys: Arc<SurveyHub>,
    server: Mutex<Option<Arc<RemoteServer>>>,
}

impl RemoteManager {
    fn new(data_dir: PathBuf, app_data_dir: PathBuf, app: &AppHandle) -> Self {
        let surveys = SurveyHub::new(app_data_dir);
        let event_app = app.clone();
        surveys.set_event_sink(Arc::new(move |event: SurveyEvent| {
            let _ = event_app.emit(event.event_name(), &event);
        }));
        surveys.set_analysis_sink(Arc::new(|ir, sample_rate, source| {
            crate::room_commands::ingest_survey_capture(ir, sample_rate, source)
        }));
        Self {
            data_dir,
            surveys,
            server: Mutex::new(None),
        }
    }

    fn current(&self) -> Option<Arc<RemoteServer>> {
        self.server.lock().ok().and_then(|slot| slot.clone())
    }

    fn replace(&self, server: Option<Arc<RemoteServer>>) {
        if let Ok(mut slot) = self.server.lock() {
            *slot = server;
        }
    }
}

static MANAGER: OnceLock<Arc<RemoteManager>> = OnceLock::new();

fn manager(app: &AppHandle) -> Result<Arc<RemoteManager>, RemoteError> {
    if let Some(manager) = MANAGER.get() {
        return Ok(manager.clone());
    }
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| RemoteError::new("remote.path", error.to_string()))?;
    let data_dir = app_data_dir.join(REMOTE_DIR);
    std::fs::create_dir_all(&data_dir)?;
    let created = Arc::new(RemoteManager::new(data_dir, app_data_dir, app));
    if MANAGER.set(created.clone()).is_err() {
        return Ok(MANAGER.get().cloned().unwrap_or(created));
    }
    Ok(created)
}

#[tauri::command]
pub async fn remote_enable(
    app: AppHandle,
    store: State<'_, ProfileStore>,
) -> Result<RemoteStatus, RemoteError> {
    let manager = manager(&app)?;
    if let Some(server) = manager.current() {
        return status_for(Some(server), &app);
    }

    let store = store.inner().clone();
    let mut config = RemoteServerConfig::new(manager.data_dir.clone());
    config.desktop_name = app.package_info().name.clone();
    config.app_version = app.package_info().version.to_string();
    config.advertised_host = None;
    let backend = Arc::new(DesktopRemoteBackend::new(store, manager.surveys.clone()));
    let server = RemoteServer::start(config, backend).await?;
    manager.replace(Some(server.clone()));
    status_for(Some(server), &app)
}

#[tauri::command]
pub fn remote_disable(app: AppHandle) -> Result<RemoteStatus, RemoteError> {
    let manager = manager(&app)?;
    if let Some(server) = manager.current() {
        server.shutdown();
        manager.replace(None);
    }
    status_for(None, &app)
}

#[tauri::command]
pub fn remote_status(app: AppHandle) -> Result<RemoteStatus, RemoteError> {
    let manager = manager(&app)?;
    status_for(manager.current(), &app)
}

#[tauri::command]
pub fn remote_pairing_start(app: AppHandle) -> Result<RemotePairing, RemoteError> {
    let manager = manager(&app)?;
    let server = manager.current().ok_or_else(|| {
        RemoteError::new("remote.disabled", "Turn on Remote before pairing a phone.")
    })?;
    let ticket = server.start_pairing()?;
    Ok(pairing_view(&server, ticket))
}

/// Start a room survey that accepts the phone as a measurement microphone.
///
/// The remote listener must already be on. A pairing window is armed when one
/// is not already open so the hand-off sheet has a code to show.
#[tauri::command]
pub fn remote_survey_start(
    app: AppHandle,
    name: Option<String>,
    point_count: Option<usize>,
) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    let server = manager.current().ok_or_else(|| {
        RemoteError::new(
            "remote.disabled",
            "Turn on Remote before starting a phone survey.",
        )
    })?;
    if server.pairing_status().is_none() {
        server.start_pairing()?;
    }
    manager.surveys.start(name, point_count)?;
    survey_status_for(&manager, &app)
}

#[tauri::command]
pub fn remote_survey_stop(app: AppHandle) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    manager.surveys.stop(SurveyEndReason::DesktopEnded)?;
    survey_status_for(&manager, &app)
}

#[tauri::command]
pub fn remote_survey_status(app: AppHandle) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    survey_status_for(&manager, &app)
}

#[tauri::command]
pub fn remote_devices_list(app: AppHandle) -> Result<RemoteDevices, RemoteError> {
    let manager = manager(&app)?;
    let devices = manager
        .current()
        .map(|server| server.devices())
        .transpose()?
        .unwrap_or_default();
    Ok(RemoteDevices { devices })
}

#[tauri::command]
pub fn remote_devices_revoke(app: AppHandle, id: String) -> Result<RemoteDevices, RemoteError> {
    let manager = manager(&app)?;
    if let Some(server) = manager.current() {
        server.revoke_device(&id)?;
    }
    remote_devices_list(app)
}

fn status_for(
    server: Option<Arc<RemoteServer>>,
    app: &AppHandle,
) -> Result<RemoteStatus, RemoteError> {
    if let Some(server) = server {
        let info = server.info();
        let pairing = server
            .pairing_status()
            .map(|ticket| pairing_view(&server, ticket));
        Ok(RemoteStatus {
            enabled: true,
            running: true,
            desktop_name: info.desktop_name,
            pin: Some(info.pin),
            port: Some(info.local_addr.port()),
            host: Some(info.advertised_host),
            path: Some(info.path),
            mdns: info.advertised,
            pairing,
        })
    } else {
        Ok(RemoteStatus {
            enabled: false,
            running: false,
            desktop_name: app.package_info().name.clone(),
            pin: None,
            port: None,
            host: None,
            path: None,
            mdns: false,
            pairing: None,
        })
    }
}

fn survey_status_for(
    manager: &RemoteManager,
    app: &AppHandle,
) -> Result<RemoteSurveyStatus, RemoteError> {
    let (pairing, remote) = match manager.current() {
        Some(server) => {
            let pairing = server
                .pairing_status()
                .map(|ticket| pairing_view(&server, ticket));
            (pairing, status_for(Some(server), app)?)
        }
        None => (None, status_for(None, app)?),
    };
    Ok(RemoteSurveyStatus {
        active: manager.surveys.is_active(),
        survey: manager.surveys.snapshot(),
        pairing,
        remote,
    })
}

fn pairing_view(server: &RemoteServer, ticket: nf_remote_server::PairingTicket) -> RemotePairing {
    RemotePairing {
        uri: server.pairing_uri(&ticket),
        code: ticket.code,
        expires_at_ms: ticket.expires_at_ms,
        expires_in_sec: ticket.expires_in_sec,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_store() -> (PathBuf, ProfileStore) {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("nf-desktop-remote-{}-{unique}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let store = ProfileStore::new(root.join("profiles"));
        store.ensure_seeded().unwrap();
        (root, store)
    }

    #[test]
    fn backend_controls_volume_mute_and_bypass_independently() {
        let (root, store) = temp_store();
        let backend = DesktopRemoteBackend::new(store, SurveyHub::new(root.join("app-data")));
        backend.set_volume(72.5).unwrap();
        backend.set_mute(true).unwrap();
        backend.bypass_hold().unwrap();
        let state = backend.state();
        assert_eq!(state.volume, 72.5);
        assert!(state.mute);
        assert!(state.bypassed);
        assert!(state.correction_enabled, "bypass never disables Correction");

        backend.set_correction(false).unwrap();
        let state = backend.state();
        assert!(!state.correction_enabled);
        assert!(
            state.bypassed,
            "disabling Correction leaves the hold visible"
        );
        backend.bypass_release().unwrap();
        assert!(!backend.state().bypassed);
        assert!(!backend.state().correction_enabled);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn backend_switches_profiles_and_maps_protocol_kinds() {
        let (root, store) = temp_store();
        let backend = DesktopRemoteBackend::new(store, SurveyHub::new(root.join("app-data")));
        let before = backend.state();
        assert_eq!(before.active_profile_id.as_deref(), Some("studio-room"));
        assert_eq!(
            before
                .profiles
                .iter()
                .find(|profile| profile.id == "studio-room")
                .map(|profile| profile.kind),
            Some(ProfileKind::Speaker)
        );

        backend.switch_profile("flat").unwrap();
        let after = backend.state();
        assert_eq!(after.active_profile_id.as_deref(), Some("flat"));
        assert!(!after.correction_enabled);
        assert!(backend.switch_profile("missing").is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn survey_join_reports_not_active_without_an_active_survey() {
        let (root, store) = temp_store();
        let backend = DesktopRemoteBackend::new(store, SurveyHub::new(root.join("app-data")));
        let error = backend.join_survey(None, SurveyRole::PhoneMic).unwrap_err();
        assert_eq!(error.code, nf_remote_proto::ErrorCode::SurveyNotActive);
        let _ = fs::remove_dir_all(root);
    }
}
