//! The LAN listener's life: started at launch or by the user, started anew when
//! the computer's network changes, stopped when Remote is switched off.

use super::manager::{emit_status, manager, RemoteManager};
use super::{
    computer_name, AppHandle, AppState, Arc, CorrectionControl, CorrectionEventSink,
    CorrectionSnapshot, DesktopRemoteBackend, Manager, Mutex, PathBuf, ProfileEventSink,
    ProfileStore, RemoteError, RemoteServer, RemoteServerConfig, RemoteView, ServerError,
    StatusEventSink, VolumeChange, VolumeEventSink, NO_NETWORK_CODE,
};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Status line while Remote waits for the computer to get a local network.
pub(super) const WAITING_FOR_NETWORK: &str =
    "Waiting for a local network. Connect to Wi-Fi or Ethernet and Remote starts by itself.";

/// How often the computer's address is checked while Remote is on.
const NETWORK_CHECK: std::time::Duration = std::time::Duration::from_secs(10);

/// The running listener and whether Remote is on. A start takes a moment and
/// can overlap a second start or switching off, so all of them meet here.
#[derive(Default)]
pub(super) struct ListenerSlot {
    /// Names the current time Remote is on; 0 while it is off.
    on: AtomicU64,
    last_id: AtomicU64,
    server: Mutex<Option<Arc<RemoteServer>>>,
    /// The last listener that was shut down; the next one needs its port.
    stopped: Mutex<Option<Arc<RemoteServer>>>,
    /// The survey step for the phone. The survey screen sends each step once,
    /// so a listener that starts later gets it from here.
    view: Mutex<Option<RemoteView>>,
    /// Held during a start, so two starts give one listener.
    starting: tauri::async_runtime::Mutex<()>,
}

impl ListenerSlot {
    /// Remote goes on: the id of this time, or `None` when it was on already.
    pub(super) fn switch_on(&self) -> Option<u64> {
        let id = self.last_id.fetch_add(1, SeqCst) + 1;
        self.on
            .compare_exchange(0, id, SeqCst, SeqCst)
            .is_ok()
            .then_some(id)
    }

    /// Remote goes off, also for a listener that is still starting.
    pub(super) fn switch_off(&self) {
        self.on.store(0, SeqCst);
        self.shut_down();
    }

    pub(super) fn is_on(&self) -> bool {
        self.on.load(SeqCst) != 0
    }

    pub(super) fn current(&self) -> Option<Arc<RemoteServer>> {
        self.slot().clone()
    }

    /// The running listener. Without one, `off` says what needs Remote, unless
    /// Remote is on already.
    pub(super) fn running(&self, off: &str) -> Result<Arc<RemoteServer>, RemoteError> {
        self.current().ok_or_else(|| {
            if self.is_on() {
                RemoteError::new(NO_NETWORK_CODE, WAITING_FOR_NETWORK)
            } else {
                RemoteError::new("remote.disabled", off)
            }
        })
    }

    /// Keep a listener that started, or shut it down when Remote went off
    /// during the start.
    pub(super) fn keep(&self, server: Arc<RemoteServer>) {
        let mut slot = self.slot();
        if self.is_on() {
            if let Some(view) = lock(&self.view).clone() {
                let _ = server.publish_remote_view(view);
            }
            *slot = Some(server);
        } else {
            self.stop(server);
        }
    }

    /// Show a survey step on the phone, or none.
    pub(super) fn show(&self, view: Option<RemoteView>) -> Result<(), ServerError> {
        lock(&self.view).clone_from(&view);
        match (self.current(), view) {
            (Some(server), Some(view)) => server.publish_remote_view(view)?,
            (Some(server), None) => server.clear_remote_view(),
            (None, _) => {}
        }
        Ok(())
    }

    /// `mapDepthM` of the survey step for the phone, when it has rings.
    pub(super) fn map_depth(&self) -> Option<f64> {
        lock(&self.view).as_ref()?.data["mapDepthM"].as_f64()
    }

    /// The status line for a failed start. Only a missing local network keeps
    /// Remote on, because `watch_network` tries that again.
    pub(super) fn failed(&self, error: &RemoteError) -> String {
        if error.code == NO_NETWORK_CODE {
            return WAITING_FOR_NETWORK.to_string();
        }
        self.switch_off();
        error.message.clone()
    }

    fn shut_down(&self) {
        if let Some(server) = self.slot().take() {
            self.stop(server);
        }
    }

    fn stop(&self, server: Arc<RemoteServer>) {
        server.shutdown();
        *lock(&self.stopped) = Some(server);
    }

    /// Wait until the last listener has closed, so a new one can have its port.
    pub(super) async fn port_free(&self) {
        let stopped = lock(&self.stopped).take();
        if let Some(server) = stopped {
            server.closed().await;
        }
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Arc<RemoteServer>>> {
        lock(&self.server)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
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
    manager.stop_tracking();
    manager.listener.switch_off();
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
    let went_on = manager.listener.switch_on();
    let started = start_listener(app, &manager).await;
    if let Some(id) = went_on {
        watch_network(app, &manager, id);
    }
    match started {
        Err(error) if error.code == NO_NETWORK_CODE => Ok(()),
        result => result,
    }
}

/// Start the listener unless it runs or Remote is off. A failure sets the
/// status line.
async fn start_listener(app: &AppHandle, manager: &Arc<RemoteManager>) -> Result<(), RemoteError> {
    let _one_at_a_time = manager.listener.starting.lock().await;
    if !manager.listener.is_on() {
        return Ok(());
    }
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
    manager.listener.port_free().await;
    match start_server(app, manager, config, store, correction).await {
        Ok(server) => {
            manager.listener.keep(server);
            manager.set_error(None);
            emit_status(app);
            Ok(())
        }
        Err(_) if !manager.listener.is_on() => Ok(()),
        Err(error) => {
            let message = manager.listener.failed(&error);
            let changed = manager.error().as_deref() != Some(message.as_str());
            manager.set_error(Some(message));
            if changed {
                emit_status(app);
            }
            Err(error)
        }
    }
}

/// While Remote is on: start the listener once the computer has a local
/// network, and start it anew when the computer's address changed, because it
/// listens on one address only.
fn watch_network(app: &AppHandle, manager: &Arc<RemoteManager>, id: u64) {
    let app = app.clone();
    let manager = Arc::clone(manager);
    // A thread, not a runtime task: the sleep must not hold a runtime worker.
    std::thread::spawn(move || loop {
        std::thread::sleep(NETWORK_CHECK);
        if manager.listener.on.load(SeqCst) != id {
            return;
        }
        if let Some(server) = manager.current() {
            if !server.should_move() {
                continue;
            }
            tracing::info!("the computer's local address changed; Remote starts again");
            manager.listener.shut_down();
        }
        // A failure is in the status line already.
        let _ = tauri::async_runtime::block_on(start_listener(&app, &manager));
    });
}
