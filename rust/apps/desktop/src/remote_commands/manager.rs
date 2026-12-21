use super::{
    computer_name, live_tracking, AppHandle, AppState, Arc, AtomicU64, CorrectionControl,
    CorrectionEventSink, CorrectionSnapshot, DesktopRemoteBackend, Emitter, KeptTracking, Manager,
    MicStreamChunk, Mutex, NoticeSink, OnceLock, PathBuf, ProfileEventSink, ProfileStore,
    RemoteActionNotice, RemoteError, RemoteServer, RemoteServerConfig, StatusEventSink,
    SurveyEvent, SurveyHub, TrackingNotice, TrackingWorker, VolumeChange, VolumeEventSink,
    NO_NETWORK_CODE, TRACKING_EVENT,
};
#[cfg(target_os = "macos")]
use neutrafi_desktop::survey_session::PlaybackReport;
use std::sync::atomic::Ordering::SeqCst;
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "macos")]
use std::time::Duration;

/// Default remote data directory under the app-data folder.
pub(super) const REMOTE_DIR: &str = "remote";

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

/// Event the desktop UI receives when the phone picks an action on the
/// remote view; the survey screen applies it as if clicked on the Mac.
pub const REMOTE_ACTION_EVENT: &str = "remote://action";

/// Event the desktop UI receives when Remote's status changes: pairing,
/// paired devices, live connections, survey joins, or listener start/error.
pub const REMOTE_STATUS_EVENT: &str = "remote://status";

/// Tell the desktop UI to re-read Remote status and devices.
pub(crate) fn emit_status(app: &AppHandle) {
    let _ = app.emit(REMOTE_STATUS_EVENT, ());
}

pub(crate) struct RemoteManager {
    pub(super) data_dir: PathBuf,
    pub(super) surveys: Arc<SurveyHub>,
    pub(super) server: Mutex<Option<Arc<RemoteServer>>>,
    pub(super) tracking: Mutex<Option<TrackingSession>>,
    /// Locating kept when the phone's mic stream ended: survey id, speaker
    /// channels and state. The next start for the same survey and channels
    /// carries on without a new speaker check.
    pub(super) kept_tracking: Mutex<Option<(String, [u16; 2], KeptTracking)>>,
    /// Last remote view revision sent; each view must carry a higher one.
    pub(super) view_revision: AtomicU64,
    /// Phone samples for a level check; off unless one runs.
    pub(super) level_tap: neutrafi_desktop::phone_level::LevelTap,
    pub(super) on_action: Arc<dyn Fn(&RemoteActionNotice) + Send + Sync>,
    /// Why the listener could not start, shown in Settings > Remote devices.
    pub(super) start_error: Mutex<Option<String>>,
    /// Id of the active wait for a local network; 0 when none runs.
    network_wait: AtomicU64,
    /// Last wait id handed out.
    wait_seq: AtomicU64,
}

/// Live locating for the active phone survey: the click train, the phone's
/// mic stream and the worker that turns it into positions.
pub(super) struct TrackingSession {
    pub(super) survey_id: String,
    pub(super) stream_no: u32,
    pub(super) worker: TrackingWorker,
    pub(super) server: std::sync::Weak<RemoteServer>,
    /// The click train; `None` while a survey sweep plays.
    #[cfg(target_os = "macos")]
    pub(super) clicks: Option<nf_measure::ClickTrainPlayer>,
    /// Output channels of the left and right speakers, to restart the clicks.
    #[cfg(target_os = "macos")]
    pub(super) channels: [u16; 2],
}

impl TrackingSession {
    /// Stop the clicks, finish the worker with `reason` and clear the phone's dot.
    pub(super) fn end(self, reason: &str) {
        #[cfg(target_os = "macos")]
        if let Some(clicks) = self.clicks {
            stop_clicks(clicks);
        }
        self.worker.end(reason);
        if let Some(server) = self.server.upgrade() {
            server.clear_position();
        }
    }

    /// Like [`Self::end`], returning the locating state when the grille was found.
    #[cfg(target_os = "macos")]
    pub(super) fn end_keeping(self, reason: &str) -> Option<KeptTracking> {
        #[cfg(target_os = "macos")]
        if let Some(clicks) = self.clicks {
            stop_clicks(clicks);
        }
        let kept = self.worker.end_keeping(reason);
        if let Some(server) = self.server.upgrade() {
            server.clear_position();
        }
        kept
    }
}

impl RemoteManager {
    pub(super) fn new(data_dir: PathBuf, app_data_dir: PathBuf, app: &AppHandle) -> Self {
        let surveys = SurveyHub::new(app_data_dir);
        let event_app = app.clone();
        surveys.set_event_sink(Arc::new(move |event: SurveyEvent| {
            let _ = event_app.emit(event.event_name(), &event);
        }));
        let capture_store = Arc::clone(&app.state::<AppState>().captures);
        surveys.set_capture_sink(Arc::new(move |capture| {
            crate::capture_store::store_phone_capture(&capture_store, capture)
        }));
        #[cfg(target_os = "macos")]
        {
            let playback_app = app.clone();
            surveys.set_playback_sink(Arc::new(move |settings, keep_live_processing, stop| {
                // The player plays one thing at a time, and clicks would spoil
                // the capture: pause locating around the sweep.
                let manager = MANAGER.get();
                let paused = manager.and_then(|manager| manager.pause_clicks());
                let report =
                    play_survey_sweep(&playback_app, settings, keep_live_processing, &stop);
                if let (Some(manager), Some(stream)) = (manager, paused) {
                    manager.resume_clicks(&playback_app, stream);
                }
                report
            }));
        }
        let action_app = app.clone();
        Self {
            data_dir,
            surveys,
            server: Mutex::new(None),
            tracking: Mutex::new(None),
            kept_tracking: Mutex::new(None),
            view_revision: AtomicU64::new(0),
            level_tap: Default::default(),
            on_action: Arc::new(move |notice: &RemoteActionNotice| {
                let _ = action_app.emit(REMOTE_ACTION_EVENT, notice);
            }),
            start_error: Mutex::new(None),
            network_wait: AtomicU64::new(0),
            wait_seq: AtomicU64::new(0),
        }
    }

    pub(super) fn error(&self) -> Option<String> {
        self.start_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(super) fn set_error(&self, error: Option<String>) {
        *self
            .start_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = error;
    }

    /// Hand phone mic samples to the tracking session they belong to.
    pub(super) fn tracking_chunk(&self, chunk: MicStreamChunk) {
        if let Ok(slot) = self.tracking.lock() {
            if let Some(session) = slot.as_ref().filter(|session| {
                session.survey_id == chunk.survey_id && session.stream_no == chunk.stream_no
            }) {
                self.level_tap.push(&chunk.samples);
                session.worker.push(chunk.first_sample, chunk.samples);
            }
        }
    }

    /// Take the tracking session, only if it uses `stream` when one is given.
    pub(super) fn take_tracking(&self, stream: Option<(&str, u32)>) -> Option<TrackingSession> {
        let mut slot = self.tracking.lock().ok()?;
        let matches = slot.as_ref().is_some_and(|session| {
            stream.is_none_or(|(survey_id, stream_no)| {
                session.survey_id == survey_id && session.stream_no == stream_no
            })
        });
        if matches {
            slot.take()
        } else {
            None
        }
    }

    /// Take the kept locating state if it belongs to `survey_id` and `channels`.
    pub(super) fn take_kept(&self, survey_id: &str, channels: [u16; 2]) -> Option<KeptTracking> {
        let mut slot = self.kept_tracking.lock().ok()?;
        match slot.take() {
            Some((id, kept_channels, kept)) if id == survey_id && kept_channels == channels => {
                Some(kept)
            }
            _ => None,
        }
    }

    /// Stop live locating, if it runs.
    pub(super) fn stop_tracking(&self) {
        if let Some(session) = self.take_tracking(None) {
            end_tracking(session, "stopped");
        }
    }

    /// Stop the clicks for a sweep, keeping the worker, the grille result and
    /// the phone's mic stream. Returns the paused session's stream.
    #[cfg(target_os = "macos")]
    pub(super) fn pause_clicks(&self) -> Option<(String, u32)> {
        let (clicks, stream) = {
            let mut slot = self.tracking.lock().ok()?;
            let session = slot.as_mut()?;
            session.worker.pause();
            (
                session.clicks.take(),
                (session.survey_id.clone(), session.stream_no),
            )
        };
        // Stopping joins the click thread; keep it outside the lock.
        if let Some(clicks) = clicks {
            stop_clicks(clicks);
        }
        Some(stream)
    }

    /// Restart the clicks after a sweep and resume locating, if the session
    /// paused for it still runs. Ends the session when the clicks fail.
    #[cfg(target_os = "macos")]
    pub(super) fn resume_clicks(&self, app: &AppHandle, (survey_id, stream_no): (String, u32)) {
        let paused = |session: &TrackingSession| {
            session.survey_id == survey_id
                && session.stream_no == stream_no
                && session.clicks.is_none()
        };
        let Some(channels) = self.tracking.lock().ok().and_then(|slot| {
            slot.as_ref()
                .filter(|session| paused(session))
                .map(|session| session.channels)
        }) else {
            return;
        };
        let started = start_clicks(app, channels, nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ);
        let Ok(mut slot) = self.tracking.lock() else {
            return;
        };
        match (slot.as_mut().filter(|session| paused(session)), started) {
            (Some(session), Ok(clicks)) => {
                session.clicks = Some(clicks);
                session.worker.resume();
            }
            (Some(_), Err(error)) => {
                if let Some(session) = slot.take() {
                    drop(slot);
                    end_tracking(
                        session,
                        &format!("The clicks did not restart: {}", error.message),
                    );
                }
            }
            // Locating stopped during the sweep.
            (None, Ok(clicks)) => {
                drop(slot);
                stop_clicks(clicks);
            }
            (None, Err(_)) => {}
        }
    }

    pub(super) fn current(&self) -> Option<Arc<RemoteServer>> {
        self.server.lock().ok().and_then(|slot| slot.clone())
    }

    pub(super) fn replace(&self, server: Option<Arc<RemoteServer>>) {
        if let Ok(mut slot) = self.server.lock() {
            *slot = server;
        }
    }

    /// Start waiting for a local network; the id names this wait.
    fn begin_wait(&self) -> u64 {
        let id = self.wait_seq.fetch_add(1, SeqCst) + 1;
        self.network_wait.store(id, SeqCst);
        id
    }

    pub(super) fn waiting(&self) -> bool {
        self.network_wait.load(SeqCst) != 0
    }

    fn still_waiting(&self, id: u64) -> bool {
        self.network_wait.load(SeqCst) == id
    }

    /// Clear the wait only if it is still `id`.
    fn end_wait(&self, id: u64) {
        let _ = self.network_wait.compare_exchange(id, 0, SeqCst, SeqCst);
    }

    /// Stop any wait for a local network.
    pub(super) fn cancel_wait(&self) {
        self.network_wait.store(0, SeqCst);
    }
}

/// Output-side sweep playback for a phone capture.
///
/// Runs on the survey worker thread once the phone records. Live correction
/// is suspended through the same hook the local measurement path uses and
/// restored before this returns, unless `keep_live_processing` asks a
/// verification sweep to measure through it.
#[cfg(target_os = "macos")]
pub(super) fn play_survey_sweep(
    app: &AppHandle,
    settings: neutrafi_desktop::survey_session::SweepSettings,
    keep_live_processing: bool,
    stop: &neutrafi_desktop::survey_session::SweepStop,
) -> Result<PlaybackReport, String> {
    use nf_measure::{
        play_sweep, CancelToken, OutputRoute, PlaybackOptions, SweepPlaybackConfig,
        DEFAULT_PLAYBACK_LEVEL_DBFS, DEFAULT_PLAYBACK_PRE_ROLL_S,
    };

    let output_uid = nf_measure::default_output_uid().map_err(|error| error.to_string())?;
    let hook = crate::measure_commands::build_hook(app, !keep_live_processing)
        .map_err(|error| error.message.clone())?;
    let config = SweepPlaybackConfig {
        output_uid,
        output_channel: 0,
        sample_rate: settings.sample_rate_hz,
        sweep_spec: nf_audio_macos::SweepSpec {
            start_hz: settings.start_hz,
            end_hz: settings.end_hz,
            duration_s: settings.duration_s,
            sample_rate: settings.sample_rate_hz,
            fade_s: settings.fade_s,
        },
        level_dbfs: DEFAULT_PLAYBACK_LEVEL_DBFS,
        pre_roll_s: DEFAULT_PLAYBACK_PRE_ROLL_S,
        tail_s: f64::from(settings.tail_ms) / 1_000.0,
        timing_marks: true,
    };
    let cancel = CancelToken::new();
    let mut options = PlaybackOptions::new()
        .with_hook(hook)
        .with_cancel(cancel.clone());
    if let Some(route) = settings.output_route {
        options = options.with_output_route(OutputRoute::Channels(route));
    }
    // A cancelled, timed-out or abandoned capture stops its sweep the way the
    // wired cancel does: playback ends early and restores live processing.
    let playing = AtomicBool::new(true);
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            while playing.load(Ordering::SeqCst) {
                if stop.is_stopped() {
                    cancel.cancel();
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let result = play_sweep(&config, options);
        playing.store(false, Ordering::SeqCst);
        result
    })
    .map_err(|error| error.to_string())?;
    if stop.is_stopped() {
        return Err("The desktop cancelled this capture.".to_string());
    }
    let duration_ms =
        (result.total_frames as u64 * 1_000 / u64::from(settings.sample_rate_hz.max(1))) as u32;
    Ok(PlaybackReport {
        start_host_time_ns: result.start_host_time_ns,
        started_at_ms: result.started_at_unix_ms,
        duration_ms,
    })
}

/// Stop the phone's mic stream and end `session` with `reason`.
pub(super) fn end_tracking(session: TrackingSession, reason: &str) {
    if let Some(server) = session.server.upgrade() {
        server.stop_mic_stream(&session.survey_id, session.stream_no);
    }
    session.end(reason);
}

pub(super) static MANAGER: OnceLock<Arc<RemoteManager>> = OnceLock::new();

/// Whether a phone survey is in progress (the tray asks before quitting).
pub(crate) fn survey_active() -> bool {
    MANAGER
        .get()
        .is_some_and(|manager| manager.surveys.is_active())
}

/// Send connected phones a fresh `state` after a change made on the Mac. A
/// no-op while Remote is off.
pub(crate) fn publish_state() {
    if let Some(server) = MANAGER.get().and_then(|manager| manager.current()) {
        server.publish_state();
    }
}

pub(crate) fn manager(app: &AppHandle) -> Result<Arc<RemoteManager>, RemoteError> {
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

/// Sends each notice to the desktop UI and each dot to the phone.
pub(super) fn tracking_sink(
    app: &AppHandle,
    server: &Arc<RemoteServer>,
    survey_id: &str,
) -> NoticeSink {
    let app = app.clone();
    let server = Arc::downgrade(server);
    let survey_id = survey_id.to_string();
    let spacing_m = Mutex::new(None::<f64>);
    Arc::new(move |notice: &TrackingNotice| {
        let _ = app.emit(TRACKING_EVENT, notice);
        let Ok(mut spacing) = spacing_m.lock() else {
            return;
        };
        match notice {
            TrackingNotice::Grille { spacing_m, .. } => *spacing = Some(*spacing_m),
            // Resuming keeps the grille, and with it the spacing.
            TrackingNotice::Resumed { .. } => {}
            TrackingNotice::Position(position) => {
                let update = spacing.and_then(|spacing| {
                    live_tracking::phone_position(&survey_id, spacing, position)
                });
                if let (Some(update), Some(server)) = (update, server.upgrade()) {
                    let _ = server.publish_position(update);
                }
            }
            _ => *spacing = None,
        }
    })
}

/// Stop the clicks, logging how playback ended.
#[cfg(target_os = "macos")]
pub(crate) fn stop_clicks(clicks: nf_measure::ClickTrainPlayer) {
    if let Err(error) = clicks.stop() {
        tracing::warn!("click playback ended with an error: {error}");
    }
}

/// Loop the click train on the default output, with live processing suspended.
#[cfg(target_os = "macos")]
pub(crate) fn start_clicks(
    app: &AppHandle,
    [left_channel, right_channel]: [u16; 2],
    sample_rate: u32,
) -> Result<nf_measure::ClickTrainPlayer, RemoteError> {
    use nf_measure::{
        start_click_train, ClickTrainConfig, PlaybackOptions, DEFAULT_CLICK_LEVEL_DBFS,
    };
    let clicks_error = |message: String| RemoteError::new("remote.tracking.clicks", message);
    let output_uid =
        nf_measure::default_output_uid().map_err(|error| clicks_error(error.to_string()))?;
    let hook = crate::measure_commands::build_hook(app, true)
        .map_err(|error| clicks_error(error.message.clone()))?;
    start_click_train(
        &ClickTrainConfig {
            output_uid,
            left_channel,
            right_channel,
            sample_rate,
            level_dbfs: DEFAULT_CLICK_LEVEL_DBFS,
        },
        PlaybackOptions::new().with_hook(hook),
    )
    .map_err(|error| clicks_error(error.to_string()))
}
