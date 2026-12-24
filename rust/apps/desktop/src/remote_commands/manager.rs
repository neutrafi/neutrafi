use super::listener::ListenerSlot;
use super::{
    live_tracking, AppHandle, AppState, Arc, AtomicU64, Emitter, KeptTracking, Listener, Manager,
    MicStreamChunk, Mutex, NoticeSink, OnceLock, PathBuf, RemoteActionNotice, RemoteError,
    RemoteServer, SurveyEvent, SurveyHub, TrackingNotice, TrackingWorker, TRACKING_EVENT,
};
use neutrafi_desktop::survey_session::{
    CaptureAsk, PlaybackReport, SurveyError, SweepSettings, SweepStop,
};
use nf_measure::ClickTrainConfig;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Default remote data directory under the app-data folder.
pub(super) const REMOTE_DIR: &str = "remote";

/// Event the desktop UI receives when the phone picks an action on the
/// remote view; the survey screen applies it as if clicked on the Mac.
pub const REMOTE_ACTION_EVENT: &str = "remote://action";

/// Event the desktop UI receives when Remote's status changes: pairing,
/// paired devices, live connections, survey joins, or listener start/error.
pub const REMOTE_STATUS_EVENT: &str = "remote://status";

/// Events after which connected phones get a new `state`. Volume and output
/// changes call [`publish_state`] themselves.
const DESKTOP_CHANGES: [&str; 3] = [
    crate::correction_commands::CORRECTION_EVENT,
    crate::tray::PROFILE_EVENT,
    crate::tray::AUDIO_EVENT,
];

/// Changes this close together reach the phone as one `state`.
const PUBLISH_PAUSE: Duration = Duration::from_millis(100);

/// Tell the desktop UI to re-read Remote status and devices.
pub(crate) fn emit_status(app: &AppHandle) {
    let _ = app.emit(REMOTE_STATUS_EVENT, ());
}

pub(crate) struct RemoteManager {
    pub(super) data_dir: PathBuf,
    pub(super) surveys: Arc<SurveyHub>,
    pub(super) listener: ListenerSlot,
    pub(super) tracking: Mutex<Option<TrackingSession>>,
    /// Locating kept when the phone's mic stream ended: survey id, clicks and
    /// state. The next start for the same survey and speakers carries on
    /// without a new speaker check.
    pub(super) kept_tracking: Mutex<Option<(String, ClickTrainConfig, KeptTracking)>>,
    /// Last remote view revision sent; each view must carry a higher one.
    pub(super) view_revision: AtomicU64,
    /// Phone samples for a level check; off unless one runs.
    pub(super) level_tap: neutrafi_desktop::phone_level::LevelTap,
    pub(super) on_action: Arc<dyn Fn(&RemoteActionNotice) + Send + Sync>,
    /// Why the listener could not start, shown in Settings > Remote devices.
    pub(super) start_error: Mutex<Option<String>>,
}

/// Live locating for the active phone survey: the click train, the phone's
/// mic stream and the worker that turns it into positions.
pub(super) struct TrackingSession {
    pub(super) survey_id: String,
    pub(super) stream_no: u32,
    pub(super) worker: TrackingWorker,
    pub(super) server: std::sync::Weak<RemoteServer>,
    /// The click train; `None` while a survey sweep plays.
    pub(super) clicks: Option<nf_measure::ClickTrainPlayer>,
    /// The speakers and the level, to restart the clicks.
    pub(super) train: ClickTrainConfig,
}

impl TrackingSession {
    /// Stop the clicks, finish the worker with `reason` and clear the phone's dot.
    pub(super) fn end(self, reason: &str) {
        if let Some(clicks) = self.clicks {
            stop_clicks(clicks);
        }
        self.worker.end(reason);
        if let Some(server) = self.server.upgrade() {
            server.clear_position();
        }
    }

    /// Like [`Self::end`], returning the locating state when the grille was found.
    pub(super) fn end_keeping(self, reason: &str) -> Option<KeptTracking> {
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
        {
            let playback_app = app.clone();
            surveys.set_playback_sink(Arc::new(move |settings, ask, stop| {
                // The player plays one thing at a time, and clicks would spoil
                // the capture: pause locating around the sweep.
                let manager = MANAGER.get();
                let paused = manager.and_then(|manager| manager.pause_clicks(ask.level_dbfs));
                let report = play_survey_sweep(&playback_app, settings, ask, &stop);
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
            listener: ListenerSlot::default(),
            tracking: Mutex::new(None),
            kept_tracking: Mutex::new(None),
            view_revision: AtomicU64::new(0),
            level_tap: Default::default(),
            on_action: Arc::new(move |notice: &RemoteActionNotice| {
                let _ = action_app.emit(REMOTE_ACTION_EVENT, notice);
            }),
            start_error: Mutex::new(None),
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

    /// Take the kept locating state if it belongs to `survey_id` and the
    /// speakers of `train`.
    pub(super) fn take_kept(
        &self,
        survey_id: &str,
        train: &ClickTrainConfig,
    ) -> Option<KeptTracking> {
        let speakers = |train: &ClickTrainConfig| {
            (
                train.output_uid.clone(),
                train.left_channel,
                train.right_channel,
            )
        };
        let (id, kept_train, kept) = self.kept_tracking.lock().ok()?.take()?;
        (id == survey_id && speakers(&kept_train) == speakers(train)).then_some(kept)
    }

    /// Stop live locating, if it runs.
    pub(super) fn stop_tracking(&self) {
        if let Some(session) = self.take_tracking(None) {
            end_tracking(session, "stopped");
        }
    }

    /// Stop the clicks for a sweep or a test sound at `level_dbfs`, keeping the
    /// worker, the grille result and the phone's mic stream. The clicks come
    /// back at that level at most. Returns the paused session's stream.
    pub(super) fn pause_clicks(&self, level_dbfs: f32) -> Option<(String, u32)> {
        let (clicks, stream) = {
            let mut slot = self.tracking.lock().ok()?;
            let session = slot.as_mut()?;
            session.worker.pause();
            session.train.level_dbfs = click_level(level_dbfs);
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
    pub(super) fn resume_clicks(&self, app: &AppHandle, (survey_id, stream_no): (String, u32)) {
        let paused = |session: &TrackingSession| {
            session.survey_id == survey_id
                && session.stream_no == stream_no
                && session.clicks.is_none()
        };
        let Some(train) = self.tracking.lock().ok().and_then(|slot| {
            slot.as_ref()
                .filter(|session| paused(session))
                .map(|session| session.train.clone())
        }) else {
            return;
        };
        let started = start_clicks(app, &train);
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
        self.listener.current()
    }
}

/// The sweep a wired measurement would play for `ask`: on the output of the
/// survey, whatever the default is now, and at the level the person checked.
pub(super) fn sweep_config(
    settings: &SweepSettings,
    ask: &CaptureAsk,
) -> nf_measure::SweepPlaybackConfig {
    let output_uid = if ask.keep_live_processing {
        crate::measure_commands::check_output(ask.output_uid.clone())
    } else {
        ask.output_uid.clone()
    };
    nf_measure::SweepPlaybackConfig {
        output_uid,
        output_channel: 0,
        sample_rate: settings.sample_rate_hz,
        sweep_spec: nf_room::SweepSpec {
            start_hz: settings.start_hz,
            end_hz: settings.end_hz,
            duration_s: settings.duration_s,
            sample_rate: settings.sample_rate_hz,
            fade_s: settings.fade_s,
        },
        level_dbfs: ask.level_dbfs,
        pre_roll_s: nf_measure::DEFAULT_PLAYBACK_PRE_ROLL_S,
        tail_s: f64::from(settings.tail_ms) / 1_000.0,
        timing_marks: true,
    }
}

/// Output-side sweep playback for a phone capture.
///
/// Runs on the survey worker thread once the phone records. Live correction
/// is suspended through the same hook the local measurement path uses and
/// restored before this returns, unless the ask keeps it on, for a
/// verification sweep that measures through it.
pub(super) fn play_survey_sweep(
    app: &AppHandle,
    settings: SweepSettings,
    ask: &CaptureAsk,
    stop: &SweepStop,
) -> Result<PlaybackReport, SurveyError> {
    use nf_measure::{play_sweep, CancelToken, OutputRoute, PlaybackOptions};

    let check_rate = ask
        .keep_live_processing
        .then_some(f64::from(settings.sample_rate_hz));
    let hook = crate::measure_commands::build_hook(app, check_rate).map_err(|error| {
        SurveyError::Playback {
            code: error.code,
            message: error.message,
        }
    })?;
    let config = sweep_config(&settings, ask);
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
    .map_err(|error| SurveyError::Playback {
        code: error.code().to_string(),
        message: error.to_string(),
    })?;
    if stop.is_stopped() {
        return Err(SurveyError::CaptureCancelled);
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

/// Send connected phones a fresh `state` after a change made on the desktop. A
/// no-op while Remote is off. It goes out shortly and from a worker: a caller
/// may hold the correction or the live lock, and one slider drag calls this
/// many times.
pub(crate) fn publish_state() {
    static PENDING: AtomicBool = AtomicBool::new(false);
    let server = || MANAGER.get().and_then(|manager| manager.current());
    if server().is_none() || PENDING.swap(true, SeqCst) {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(PUBLISH_PAUSE);
        PENDING.store(false, SeqCst);
        if let Some(server) = server() {
            server.publish_state();
        }
    });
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
    // Phones show the same switch, profile and audio state as the desktop,
    // whoever changed it: a window, the tray, a shortcut or the command line.
    for event in DESKTOP_CHANGES {
        app.listen_any(event, |_| publish_state());
    }
    Ok(created)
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
                    // As deep as the rings of the step on the phone, or one spacing without rings.
                    let shown = manager(&app).ok()?.listener.map_depth();
                    let depth = shown.unwrap_or(spacing);
                    live_tracking::phone_position(&survey_id, spacing, depth, position)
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
pub(crate) fn stop_clicks(clicks: nf_measure::ClickTrainPlayer) {
    if let Err(error) = clicks.stop() {
        tracing::warn!("click playback ended with an error: {error}");
    }
}

/// Peak level of the clicks: never above the level the person checked.
pub(crate) fn click_level(checked_dbfs: f32) -> f32 {
    nf_measure::DEFAULT_CLICK_LEVEL_DBFS.min(checked_dbfs)
}

/// Loop the click train on the output of the survey, with live processing suspended.
pub(crate) fn start_clicks(
    app: &AppHandle,
    train: &ClickTrainConfig,
) -> Result<nf_measure::ClickTrainPlayer, RemoteError> {
    let clicks_error = |message: String| RemoteError::new("remote.tracking.clicks", message);
    let hook = crate::measure_commands::build_hook(app, None)
        .map_err(|error| clicks_error(error.message.clone()))?;
    nf_measure::start_click_train(train, nf_measure::PlaybackOptions::new().with_hook(hook))
        .map_err(|error| clicks_error(error.to_string()))
}
