//! The LAN listener's life: started at launch or by the user, retried while the
//! computer has no local network, stopped when Remote is switched off.

use super::manager::{emit_status, manager, RemoteManager};
use super::{
    computer_name, AppHandle, AppState, Arc, CorrectionControl, CorrectionEventSink,
    CorrectionSnapshot, DesktopRemoteBackend, Manager, Mutex, PathBuf, ProfileEventSink,
    ProfileStore, RemoteError, RemoteServer, RemoteServerConfig, StatusEventSink, VolumeChange,
    VolumeEventSink, NO_NETWORK_CODE,
};

/// Status line while Remote waits for the computer to get a local network.
pub(super) const WAITING_FOR_NETWORK: &str =
    "Waiting for a local network. Connect to Wi-Fi or Ethernet and Remote starts by itself.";

/// Pause between start attempts while the Mac has no local network.
const NETWORK_RETRY: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether a failed start is tried again: only for a missing local network,
/// and only while the wait that started it is still the current one.
pub(super) fn should_retry_start(error: &RemoteError, still_waiting: bool) -> bool {
    still_waiting && error.code == NO_NETWORK_CODE
}

pub(super) fn server_config_for_launch(
    enabled: bool,
    data_dir: PathBuf,
    desktop_name: String,
    app_version: String,
) -> Option<RemoteServerConfig> {
    if !enabled {
        return None;
    }
    let mut config = RemoteServerConfig::new(data_dir);
    config.desktop_name = desktop_name;
    config.app_version = app_version;
    config.advertised_host = None;
    Some(config)
}

pub(crate) async fn start_server(
    app: &AppHandle,
    manager: &Arc<RemoteManager>,
    config: RemoteServerConfig,
    store: ProfileStore,
    correction: Arc<Mutex<CorrectionControl>>,
) -> Result<Arc<RemoteServer>, RemoteError> {
    let event_app = app.clone();
    let events: CorrectionEventSink = Arc::new(move |snapshot: &CorrectionSnapshot| {
        crate::correction_commands::emit_correction(&event_app, snapshot);
    });
    let volume_app = app.clone();
    let volume_events: VolumeEventSink = Arc::new(move |change: &VolumeChange| {
        // The same follow-up as a volume key or the UI: save a software level
        // for the next launch and publish through the shared volume path.
        if change.path == "software" {
            if let Err(error) =
                crate::device_commands::save_software_volume(&volume_app, change.level)
            {
                tracing::warn!("could not save the software volume: {}", error.message);
            }
        }
        let pending = change.device_id.as_deref().map(|id| (id, change.level));
        crate::volume_control::emit_current(&volume_app, pending);
    });
    let profile_app = app.clone();
    let profile_events: ProfileEventSink = Arc::new(move || {
        crate::profile_commands::notify_profile_activated(&profile_app);
    });
    let status_app = app.clone();
    let status_events: StatusEventSink = Arc::new(move || emit_status(&status_app));
    let backend = Arc::new(
        DesktopRemoteBackend::new(
            Some(app.clone()),
            store,
            manager.surveys.clone(),
            correction,
            Some(events),
            crate::device_commands::service().backend(),
            Some(volume_events),
        )
        .with_profile_events(profile_events)
        .with_status_events(status_events),
    );
    RemoteServer::start(config, backend)
        .await
        .map_err(RemoteError::from)
}

pub(super) fn stop_remote(app: &AppHandle, manager: &RemoteManager) {
    manager.cancel_wait();
    manager.stop_tracking();
    if let Some(server) = manager.current() {
        server.shutdown();
        manager.replace(None);
    }
    manager.set_error(None);
    emit_status(app);
}

/// Last `[remote] enabled` value acted on. Pairing and phone surveys start
/// Remote without saving it, so a hand edit to another key must not stop them.
pub(super) static REMOTE_PREFERENCE: Mutex<Option<bool>> = Mutex::new(None);

/// Record `enabled`; true when it differs from the last value acted on.
pub(super) fn preference_changed(last: &Mutex<Option<bool>>, enabled: bool) -> bool {
    let mut last = last.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    last.replace(enabled) != Some(enabled)
}

pub(super) fn set_remote_preference(app: &AppHandle, enabled: bool) -> Result<(), RemoteError> {
    crate::config::save_section(app, "remote", &crate::config::RemoteConfig { enabled })
        .map_err(|error| RemoteError::new(error.code, error.message))?;
    preference_changed(&REMOTE_PREFERENCE, enabled);
    Ok(())
}

/// Apply a hand edit to `[remote] enabled` while the app runs. Config reloads
/// for other keys pass the same value again and change nothing.
pub fn apply_config(app: &AppHandle, enabled: bool) {
    if !preference_changed(&REMOTE_PREFERENCE, enabled) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = sync_remote_config(&app, enabled).await {
            tracing::warn!("Neutrafi Remote could not start: {}", error.message);
        }
    });
}

/// Start the LAN listener when `[remote] enabled` is true, including hidden starts.
pub fn start_on_launch(app: &AppHandle) {
    let enabled = crate::config::manager(app).config().remote.enabled;
    if preference_changed(&REMOTE_PREFERENCE, enabled) && enabled {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = sync_remote_config(&app, true).await {
                tracing::warn!("Neutrafi Remote could not start: {}", error.message);
            }
        });
    }
}

pub(super) async fn sync_remote_config(app: &AppHandle, enabled: bool) -> Result<(), RemoteError> {
    let manager = manager(app)?;
    if !enabled {
        stop_remote(app, &manager);
        return Ok(());
    }
    match start_listener(app, &manager).await {
        Err(error) if error.code == NO_NETWORK_CODE => {
            wait_for_network(app, &manager);
            Ok(())
        }
        result => result,
    }
}

/// Start the listener unless it runs. A failure sets the status line.
async fn start_listener(app: &AppHandle, manager: &Arc<RemoteManager>) -> Result<(), RemoteError> {
    if manager.current().is_some() {
        manager.set_error(None);
        return Ok(());
    }
    let Some(store) = app.try_state::<ProfileStore>() else {
        return Ok(());
    };
    let Some(state) = app.try_state::<AppState>() else {
        return Ok(());
    };
    let store = store.inner().clone();
    let correction = Arc::clone(&state.correction);
    let config = server_config_for_launch(
        true,
        manager.data_dir.clone(),
        computer_name(),
        app.package_info().version.to_string(),
    )
    .ok_or_else(|| RemoteError::new("remote.config", "Remote is off."))?;
    match start_server(app, manager, config, store, correction).await {
        Ok(server) => {
            manager.replace(Some(server));
            manager.set_error(None);
            manager.cancel_wait();
            emit_status(app);
            Ok(())
        }
        Err(error) => {
            let message = if error.code == NO_NETWORK_CODE {
                WAITING_FOR_NETWORK.to_string()
            } else {
                error.message.clone()
            };
            let changed = manager.error().as_deref() != Some(message.as_str());
            manager.set_error(Some(message));
            if changed {
                emit_status(app);
            }
            Err(error)
        }
    }
}

/// Retry the start every 10 seconds until it works, Remote is switched off
/// (which cancels the wait) or the app quits.
fn wait_for_network(app: &AppHandle, manager: &Arc<RemoteManager>) {
    let id = manager.begin_wait();
    let app = app.clone();
    let manager = Arc::clone(manager);
    // A thread, not a runtime task: the sleep must not hold a runtime worker.
    std::thread::spawn(move || loop {
        std::thread::sleep(NETWORK_RETRY);
        if !manager.still_waiting(id) {
            return;
        }
        let result = tauri::async_runtime::block_on(start_listener(&app, &manager));
        let retry =
            matches!(&result, Err(error) if should_retry_start(error, manager.still_waiting(id)));
        if !retry {
            manager.end_wait(id);
            return;
        }
    });
}
