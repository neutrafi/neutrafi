//! Desktop Tauri commands for the Neutrafi Remote phone companion.
//!
//! Remote is **off by default**. Nothing binds, advertises or generates a
//! certificate until the user calls [`remote_enable`]. The server core lives in
//! the AGPL-3.0 `nf-remote-server` crate; this module only supplies the desktop
//! state seam and Tauri command shapes.

use crate::correction_commands::{CorrectionControl, CorrectionSnapshot, CORRECTION_EVENT};
use crate::profile_store::{ProfileList, ProfileStore, StoreError};
use crate::volume_control::{self, VolumeChange, VOLUME_EVENT};
use crate::AppState;
use neutrafi_desktop::capture_store::CaptureChannel;
use neutrafi_desktop::capture_store::RestoreFailure;
use neutrafi_desktop::live_tracking::{
    self, KeptTracking, NoticeSink, TrackingNotice, TrackingSetup, TrackingWorker, TRACKING_EVENT,
};
use neutrafi_desktop::survey_link::{self, LinkError};
#[cfg(target_os = "macos")]
use neutrafi_desktop::survey_session::PlaybackReport;
use neutrafi_desktop::survey_session::{
    CaptureAsk, PhoneCaptureDone, SurveyError, SurveyEvent, SurveyHub, SurveySnapshot,
};
use nf_devices::{DeviceBackend, DeviceError};
use nf_remote_proto::{
    OutputInfo, ProfileKind, ProfileSummary as RemoteProfileSummary, RemoteActionId, RemoteView,
    RemoteViewId, State as RemoteState, SurveyEndReason, SurveyRole, MAX_STATE_OUTPUTS,
};
use nf_remote_server::{
    profile_not_available, BackendError, CaptureOutcome, CapturedPoint, MicStreamChunk,
    PairedDevice, RemoteBackend, RemoteServer, RemoteServerConfig, ServerError, SurveySession,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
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
    /// Authenticated phone connections open right now (sockets, not devices).
    pub connected_phones: usize,
    /// Paired device ids with at least one open authenticated connection.
    pub connected_device_ids: Vec<String>,
    /// Why the listener could not start, when it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A paired phone plus whether it has an open authenticated connection.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDeviceEntry {
    #[serde(flatten)]
    pub device: PairedDevice,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDevices {
    pub devices: Vec<RemoteDeviceEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSurveyStatus {
    /// Whether a survey is accepting phone captures.
    pub active: bool,
    /// A phone is joined to the survey right now.
    pub phone_connected: bool,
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
    pub(crate) fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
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
            SurveyError::AlreadyActive | SurveyError::ResumeBlocked => "remote.survey.active",
            SurveyError::Link(LinkError::Expired) => "remote.survey.link_expired",
            SurveyError::Link(LinkError::PinChanged) => "remote.survey.link_pin",
            SurveyError::NotActive => "remote.survey.not_active",
            SurveyError::InvalidSweep(_) => "remote.survey.sweep",
            SurveyError::Io(_) | SurveyError::Sidecar(_) => "remote.survey.io",
            SurveyError::CaptureBusy => "measure.busy",
            SurveyError::CaptureCancelled => "measure.cancelled",
            SurveyError::PhoneLeft => "remote.capture.phone_left",
            SurveyError::CaptureTimeout => "remote.capture.timeout",
            SurveyError::CaptureFailed(_) | SurveyError::Playback(_) => "remote.capture.failed",
            _ => "remote.survey",
        };
        Self::new(code, error.to_string())
    }
}

/// Sink used to forward a live Correction snapshot to the desktop UI.
type CorrectionEventSink = Arc<dyn Fn(&CorrectionSnapshot) + Send + Sync>;
/// Sink for the follow-up to a phone volume or mute change on the desktop.
type VolumeEventSink = Arc<dyn Fn(&VolumeChange) + Send + Sync>;

/// Backend implementation over the profile store and the live desktop
/// controls.
///
/// Volume and mute go through [`volume_control`], the same path as the volume
/// keys and the tray: the output's own volume and mute when the device allows
/// it, otherwise Neutrafi's software volume. Correction is the same
/// [`CorrectionControl`] the desktop UI drives, so phone commands update the
/// live stage, publish a new bank and emit the desktop's correction event.
#[derive(Clone)]
struct DesktopRemoteBackend {
    /// Present in the desktop app so `switch_output` can use the Outputs page
    /// path and its profile, fallback and saved-output rules.
    app: Option<AppHandle>,
    store: ProfileStore,
    surveys: Arc<SurveyHub>,
    correction: Arc<Mutex<CorrectionControl>>,
    events: Option<CorrectionEventSink>,
    devices: &'static dyn DeviceBackend,
    volume_events: Option<VolumeEventSink>,
}

impl DesktopRemoteBackend {
    fn new(
        app: Option<AppHandle>,
        store: ProfileStore,
        surveys: Arc<SurveyHub>,
        correction: Arc<Mutex<CorrectionControl>>,
        events: Option<CorrectionEventSink>,
        devices: &'static dyn DeviceBackend,
        volume_events: Option<VolumeEventSink>,
    ) -> Self {
        Self {
            app,
            store,
            surveys,
            correction,
            events,
            devices,
            volume_events,
        }
    }

    fn volume_changed(
        &self,
        result: Result<VolumeChange, DeviceError>,
    ) -> Result<(), BackendError> {
        let change = result.map_err(|error| {
            BackendError::not_available(format!("The desktop could not change the volume: {error}"))
        })?;
        if let Some(events) = &self.volume_events {
            events(&change);
        }
        Ok(())
    }

    /// One output as the phone shows it. None when it falls outside the
    /// protocol's ranges, since an invalid `state` cannot be sent.
    fn output_from_device(device: &nf_devices::AudioDevice) -> Option<OutputInfo> {
        let output = OutputInfo {
            sample_rate_hz: device.nominal_sample_rate.round() as u32,
            channels: u16::try_from(device.output_channels).ok()?,
            device_id: device.uid.clone(),
            name: device.name.clone(),
        };
        let fits = (1..=256).contains(&output.device_id.len())
            && (1..=128).contains(&output.name.len())
            && (8_000..=384_000).contains(&output.sample_rate_hz)
            && (1..=32).contains(&output.channels);
        fits.then_some(output)
    }

    /// The default output as the phone shows it. Absent when there is none or
    /// it falls outside the protocol's ranges, since an invalid `state` cannot
    /// be sent.
    fn output(&self) -> Option<OutputInfo> {
        let uid = self.devices.default_output_uid().ok().flatten()?;
        let device = self
            .devices
            .list_devices()
            .ok()?
            .into_iter()
            .find(|device| device.uid == uid)?;
        Self::output_from_device(&device)
    }

    /// Switchable outputs in the desktop's listing order. The Outputs page
    /// hides inputs and non-stereo outputs; entries that do not fit the
    /// protocol are left out and the list is capped at 32.
    fn outputs(&self) -> Vec<OutputInfo> {
        let Ok(devices) = self.devices.list_devices() else {
            return Vec::new();
        };
        devices
            .iter()
            .filter(|device| device.is_output() && device.alive && device.output_channels >= 2)
            .filter_map(Self::output_from_device)
            .take(MAX_STATE_OUTPUTS)
            .collect()
    }

    fn correction(&self) -> Result<std::sync::MutexGuard<'_, CorrectionControl>, BackendError> {
        self.correction
            .lock()
            .map_err(|_| BackendError::internal("The desktop correction state is unavailable."))
    }

    fn emit_correction(&self, snapshot: &CorrectionSnapshot) {
        if let Some(events) = &self.events {
            events(snapshot);
        }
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
        let volume = volume_control::current(self.devices, &self.correction);
        // The live Correction stage is the source of truth, so the phone sees
        // the same switch and A/B state as the desktop UI.
        let (correction_enabled, bypassed, headroom_db) = self
            .correction
            .lock()
            .ok()
            .map(|control| {
                let snapshot = control.snapshot();
                (
                    snapshot.settings.enabled,
                    snapshot.bypassed,
                    f64::from(snapshot.headroom_db),
                )
            })
            .unwrap_or((false, false, 0.0));
        RemoteState {
            seq: 0,
            // 0–100 on the wire, rounded to 0.01 so a phone value echoes back.
            volume: (f64::from(volume.level) * 10_000.0).round() / 100.0,
            mute: volume.muted,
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
            output: self.output(),
            outputs: Some(self.outputs()),
            headroom_db,
            survey: None,
            updated_at: None,
        }
    }

    fn set_volume(&self, volume: f64) -> Result<(), BackendError> {
        let level = (volume / 100.0).clamp(0.0, 1.0) as f32;
        self.volume_changed(volume_control::set_level(
            self.devices,
            &self.correction,
            level,
        ))
    }

    fn set_mute(&self, mute: bool) -> Result<(), BackendError> {
        self.volume_changed(volume_control::set_muted(
            self.devices,
            &self.correction,
            mute,
        ))
    }

    fn set_correction(&self, enabled: bool) -> Result<(), BackendError> {
        // Bypass is intentionally independent: disabling Correction while a
        // hold is active leaves `bypassed` true until release. This is the
        // same path as the desktop command, so the live bank is republished.
        let snapshot = {
            let mut control = self.correction()?;
            let mut settings = control.snapshot().settings;
            settings.enabled = enabled;
            control
                .set_settings(settings)
                .map_err(BackendError::internal)?
        };
        self.emit_correction(&snapshot);
        Ok(())
    }

    fn bypass_hold(&self) -> Result<(), BackendError> {
        let snapshot = {
            let mut control = self.correction()?;
            let enabled = control.snapshot().settings.enabled;
            if !enabled {
                // Product rule: no correction to compare, so this is a no-op.
                return Ok(());
            }
            control.set_bypass(true)
        };
        self.emit_correction(&snapshot);
        Ok(())
    }

    fn bypass_release(&self) -> Result<(), BackendError> {
        let snapshot = {
            let mut control = self.correction()?;
            control.set_bypass(false)
        };
        self.emit_correction(&snapshot);
        Ok(())
    }

    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError> {
        // `activate` both validates the id and returns the document, so the
        // same profile the store points at is applied to the live stage.
        let profile = self.store.activate(profile_id).map_err(Self::store_error)?;
        let snapshot = {
            let mut control = self.correction()?;
            control
                .apply_profile(&profile)
                .map_err(BackendError::internal)?
        };
        self.emit_correction(&snapshot);
        Ok(())
    }

    fn switch_output(&self, device_id: &str) -> Result<(), BackendError> {
        let app = self.app.as_ref().ok_or_else(|| {
            BackendError::not_available("This desktop cannot switch outputs in this session.")
        })?;
        // Same path as picking an output in the Outputs page: the profile
        // bound to the device, saved last choice and fallback rules apply.
        crate::device_commands::select_output_blocking(
            app,
            self.store.clone(),
            device_id.to_string(),
        )
        .map(|_| ())
        .map_err(|error| {
            if error.code == "outputs.device_not_found" || error.code == "outputs.device_missing" {
                return nf_remote_server::output_not_available(device_id);
            }
            let mut unavailable = BackendError::not_available(error.message);
            unavailable.details = Some(serde_json::json!({ "deviceId": device_id }));
            unavailable
        })
    }

    fn accept_phone_log(&self, text: &str) -> Result<(), BackendError> {
        let dir = crate::logging::log_dir_from(&|key| std::env::var(key).ok());
        crate::logging::write_phone_log(
            &dir,
            text,
            &crate::redact::Redactor::from_environment(),
            std::time::SystemTime::now(),
        )
        .map(|_| ())
        .map_err(|error| {
            tracing::warn!(%error, "could not save the phone log");
            BackendError::not_available("The desktop could not save the phone log.")
        })
    }

    fn join_survey(
        &self,
        device_id: &str,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        self.surveys.join(device_id, survey_id, role)
    }

    fn resume_hint(&self, device_id: &str) -> Option<nf_remote_proto::SurveyResume> {
        self.surveys.resume_hint(device_id)
    }

    fn capture_ready(&self, survey_id: &str, point_id: &str) -> Result<(), BackendError> {
        self.surveys.capture_ready(survey_id, point_id)
    }

    fn capture_complete(&self, capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        self.surveys.capture_complete(capture)
    }

    fn phone_left(&self, survey_id: &str) {
        self.surveys.phone_left(survey_id);
    }

    fn mic_stream_chunk(&self, chunk: MicStreamChunk) {
        if let Some(manager) = MANAGER.get() {
            manager.tracking_chunk(chunk);
        }
    }

    fn remote_action(
        &self,
        survey_id: &str,
        action: RemoteActionId,
        value: Option<&Value>,
    ) -> Result<(), BackendError> {
        let manager = MANAGER
            .get()
            .ok_or_else(|| BackendError::not_available("The survey is not open on the desktop."))?;
        (manager.on_action)(&RemoteActionNotice {
            survey_id: survey_id.to_string(),
            action,
            value: value.cloned(),
        });
        Ok(())
    }

    fn mic_stream_ended(&self, survey_id: &str, stream_no: u32, reason: &str) {
        if let Some(manager) = MANAGER.get() {
            if let Some(session) = manager.take_tracking(Some((survey_id, stream_no))) {
                // Joining the worker and the click thread can take a moment;
                // keep it off the connection task.
                let reason = reason.to_string();
                let manager = Arc::clone(manager);
                std::thread::spawn(move || {
                    #[cfg(target_os = "macos")]
                    {
                        let key = (session.survey_id.clone(), session.channels);
                        if let Some(kept) = session.end_keeping(&reason) {
                            if let Ok(mut slot) = manager.kept_tracking.lock() {
                                *slot = Some((key.0, key.1, kept));
                            }
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = &manager;
                        session.end(&reason);
                    }
                });
            }
        }
    }
}

fn profile_kind(kind: &str) -> ProfileKind {
    match kind {
        "room" => ProfileKind::Speaker,
        "headphone" => ProfileKind::Headphone,
        _ => ProfileKind::None,
    }
}

/// Event the desktop UI receives when the phone picks an action on the
/// remote view; the survey screen applies it as if clicked on the Mac.
pub const REMOTE_ACTION_EVENT: &str = "remote://action";

/// Payload of [`REMOTE_ACTION_EVENT`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteActionNotice {
    pub survey_id: String,
    pub action: RemoteActionId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

struct RemoteManager {
    data_dir: PathBuf,
    surveys: Arc<SurveyHub>,
    server: Mutex<Option<Arc<RemoteServer>>>,
    tracking: Mutex<Option<TrackingSession>>,
    /// Locating kept when the phone's mic stream ended: survey id, speaker
    /// channels and state. The next start for the same survey and channels
    /// carries on without a new speaker check.
    kept_tracking: Mutex<Option<(String, [u16; 2], KeptTracking)>>,
    /// Last remote view revision sent; each view must carry a higher one.
    view_revision: AtomicU64,
    /// Phone samples for a level check; off unless one runs.
    level_tap: neutrafi_desktop::phone_level::LevelTap,
    on_action: Arc<dyn Fn(&RemoteActionNotice) + Send + Sync>,
    /// Why the listener could not start, shown in Settings > Remote devices.
    start_error: Mutex<Option<String>>,
}

/// Live locating for the active phone survey: the click train, the phone's
/// mic stream and the worker that turns it into positions.
struct TrackingSession {
    survey_id: String,
    stream_no: u32,
    worker: TrackingWorker,
    server: std::sync::Weak<RemoteServer>,
    /// The click train; `None` while a survey sweep plays.
    #[cfg(target_os = "macos")]
    clicks: Option<nf_audio_macos::measurement::ClickTrainPlayer>,
    /// Output channels of the left and right speakers, to restart the clicks.
    #[cfg(target_os = "macos")]
    channels: [u16; 2],
}

impl TrackingSession {
    /// Stop the clicks, finish the worker with `reason` and clear the phone's dot.
    fn end(self, reason: &str) {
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
    fn end_keeping(self, reason: &str) -> Option<KeptTracking> {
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
    fn new(data_dir: PathBuf, app_data_dir: PathBuf, app: &AppHandle) -> Self {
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
        }
    }

    fn error(&self) -> Option<String> {
        self.start_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_error(&self, error: Option<String>) {
        *self
            .start_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = error;
    }

    /// Hand phone mic samples to the tracking session they belong to.
    fn tracking_chunk(&self, chunk: MicStreamChunk) {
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
    fn take_tracking(&self, stream: Option<(&str, u32)>) -> Option<TrackingSession> {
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
    fn take_kept(&self, survey_id: &str, channels: [u16; 2]) -> Option<KeptTracking> {
        let mut slot = self.kept_tracking.lock().ok()?;
        match slot.take() {
            Some((id, kept_channels, kept)) if id == survey_id && kept_channels == channels => {
                Some(kept)
            }
            _ => None,
        }
    }

    /// Stop live locating, if it runs.
    fn stop_tracking(&self) {
        if let Some(session) = self.take_tracking(None) {
            end_tracking(session, "stopped");
        }
    }

    /// Stop the clicks for a sweep, keeping the worker, the grille result and
    /// the phone's mic stream. Returns the paused session's stream.
    #[cfg(target_os = "macos")]
    fn pause_clicks(&self) -> Option<(String, u32)> {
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
    fn resume_clicks(&self, app: &AppHandle, (survey_id, stream_no): (String, u32)) {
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

    fn current(&self) -> Option<Arc<RemoteServer>> {
        self.server.lock().ok().and_then(|slot| slot.clone())
    }

    fn replace(&self, server: Option<Arc<RemoteServer>>) {
        if let Ok(mut slot) = self.server.lock() {
            *slot = server;
        }
    }
}

/// Output-side sweep playback for a phone capture.
///
/// Runs on the survey worker thread once the phone records. Live correction
/// is suspended through the same hook the local measurement path uses and
/// restored before this returns, unless `keep_live_processing` asks a
/// verification sweep to measure through it.
#[cfg(target_os = "macos")]
fn play_survey_sweep(
    app: &AppHandle,
    settings: neutrafi_desktop::survey_session::SweepSettings,
    keep_live_processing: bool,
    stop: &neutrafi_desktop::survey_session::SweepStop,
) -> Result<PlaybackReport, String> {
    use nf_audio_macos::{
        play_sweep, CancelToken, OutputRoute, PlaybackOptions, SweepPlaybackConfig,
        DEFAULT_PLAYBACK_LEVEL_DBFS, DEFAULT_PLAYBACK_PRE_ROLL_S,
    };

    let output_uid = nf_audio_macos::default_output_uid().map_err(|error| error.to_string())?;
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
fn end_tracking(session: TrackingSession, reason: &str) {
    if let Some(server) = session.server.upgrade() {
        server.stop_mic_stream(&session.survey_id, session.stream_no);
    }
    session.end(reason);
}

static MANAGER: OnceLock<Arc<RemoteManager>> = OnceLock::new();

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

fn server_config_for_launch(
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

async fn start_server(
    app: &AppHandle,
    manager: &Arc<RemoteManager>,
    config: RemoteServerConfig,
    store: ProfileStore,
    correction: Arc<Mutex<CorrectionControl>>,
) -> Result<Arc<RemoteServer>, RemoteError> {
    let event_app = app.clone();
    let events: CorrectionEventSink = Arc::new(move |snapshot: &CorrectionSnapshot| {
        let _ = event_app.emit(CORRECTION_EVENT, snapshot);
    });
    let volume_app = app.clone();
    let volume_events: VolumeEventSink = Arc::new(move |change: &VolumeChange| {
        // The same follow-up as a volume key: keep a software level for the
        // next launch and update the desktop's volume controls.
        if change.path == "software" {
            if let Err(error) =
                crate::device_commands::save_software_volume(&volume_app, change.level)
            {
                tracing::warn!("could not save the software volume: {}", error.message);
            }
        }
        let _ = volume_app.emit(VOLUME_EVENT, change);
    });
    let backend = Arc::new(DesktopRemoteBackend::new(
        Some(app.clone()),
        store,
        manager.surveys.clone(),
        correction,
        Some(events),
        crate::device_commands::service().backend(),
        Some(volume_events),
    ));
    RemoteServer::start(config, backend)
        .await
        .map_err(RemoteError::from)
}

fn stop_remote(manager: &RemoteManager) {
    manager.stop_tracking();
    if let Some(server) = manager.current() {
        server.shutdown();
        manager.replace(None);
    }
    manager.set_error(None);
}

/// Last `[remote] enabled` value acted on. Pairing and phone surveys start
/// Remote without saving it, so a hand edit to another key must not stop them.
static REMOTE_PREFERENCE: Mutex<Option<bool>> = Mutex::new(None);

/// Record `enabled`; true when it differs from the last value acted on.
fn preference_changed(last: &Mutex<Option<bool>>, enabled: bool) -> bool {
    let mut last = last.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    last.replace(enabled) != Some(enabled)
}

fn set_remote_preference(app: &AppHandle, enabled: bool) -> Result<(), RemoteError> {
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

async fn sync_remote_config(app: &AppHandle, enabled: bool) -> Result<(), RemoteError> {
    let manager = manager(app)?;
    if !enabled {
        stop_remote(&manager);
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
    match start_server(app, &manager, config, store, correction).await {
        Ok(server) => {
            manager.replace(Some(server));
            manager.set_error(None);
            Ok(())
        }
        Err(error) => {
            manager.set_error(Some(error.message.clone()));
            Err(error)
        }
    }
}

#[tauri::command]
pub async fn remote_enable(
    app: AppHandle,
    store: State<'_, ProfileStore>,
    state: State<'_, AppState>,
    remember: Option<bool>,
) -> Result<RemoteStatus, RemoteError> {
    if remember.unwrap_or(false) {
        set_remote_preference(&app, true)?;
    }
    let manager = manager(&app)?;
    if let Some(server) = manager.current() {
        manager.set_error(None);
        return status_for(Some(server), &manager, &app);
    }

    let store = store.inner().clone();
    let correction = Arc::clone(&state.correction);
    let config = server_config_for_launch(
        true,
        manager.data_dir.clone(),
        computer_name(),
        app.package_info().version.to_string(),
    )
    .ok_or_else(|| RemoteError::new("remote.config", "Remote is off."))?;
    match start_server(&app, &manager, config, store, correction).await {
        Ok(server) => {
            manager.replace(Some(server.clone()));
            manager.set_error(None);
            status_for(Some(server), &manager, &app)
        }
        Err(error) => {
            manager.set_error(Some(error.message.clone()));
            Err(error)
        }
    }
}

#[tauri::command]
pub fn remote_disable(app: AppHandle, remember: Option<bool>) -> Result<RemoteStatus, RemoteError> {
    if remember.unwrap_or(false) {
        set_remote_preference(&app, false)?;
    }
    let manager = manager(&app)?;
    stop_remote(&manager);
    status_for(None, &manager, &app)
}

#[tauri::command]
pub fn remote_status(app: AppHandle) -> Result<RemoteStatus, RemoteError> {
    let manager = manager(&app)?;
    status_for(manager.current(), &manager, &app)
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

/// Outcome of resuming a saved phone survey.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSurveyResume {
    /// Survey status after the resume. The paired phone's join is reflected in
    /// `survey.phoneJoined` and `survey.joinRejection` once it reconnects.
    pub status: RemoteSurveyStatus,
    /// Positions restored from the desktop's recordings.
    pub restored_positions: usize,
    /// Recordings that could not be reloaded, each with its reason.
    pub restore_failures: Vec<RestoreFailure>,
}

/// Start a room survey that accepts the phone as a measurement microphone.
///
/// The remote listener must already be on. A pairing window is armed when one
/// is not already open so the hand-off sheet has a code to show. `draft_id`
/// ties the saved phone association to the wizard draft so it can be resumed.
#[tauri::command]
pub fn remote_survey_start(
    app: AppHandle,
    name: Option<String>,
    point_count: Option<usize>,
    output_route: Option<Vec<u16>>,
    draft_id: Option<String>,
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
    let sweep = neutrafi_desktop::survey_session::SweepSettings {
        output_route,
        ..Default::default()
    };
    manager
        .surveys
        .start_linked(name, point_count, sweep, draft_id, Some(server.pin()))?;
    survey_status_for(&manager, &app)
}

/// Reattach the phone survey saved for `draft_id` after a desktop restart.
///
/// Reloads the survey's recordings and re-arms the survey under its original
/// id. A phone that was paired to it then rejoins with its existing pairing
/// token: the `auth_ok` resume hint tells it where to continue, and the desktop
/// accepts the join only from a phone paired to this survey. Expired or
/// re-keyed pairings fail here with a reason the UI shows.
#[tauri::command]
pub fn remote_survey_resume(
    app: AppHandle,
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<RemoteSurveyResume, RemoteError> {
    let manager = manager(&app)?;
    if manager.surveys.active_draft_id().as_deref() == Some(draft_id.as_str()) {
        let status = survey_status_for(&manager, &app)?;
        let restored_positions = status
            .survey
            .as_ref()
            .map_or(0, |survey| survey.captures.len());
        return Ok(RemoteSurveyResume {
            status,
            restored_positions,
            restore_failures: Vec::new(),
        });
    }
    // No saved link means this survey never had a phone: report that first, so
    // the resume screen stays quiet instead of asking the user to enable Remote.
    let link = survey_link::find_for_draft(manager.surveys.data_dir(), &draft_id).ok_or_else(|| {
        RemoteError::new(
            "remote.survey.link_unknown",
            "No phone pairing was saved for this survey on this desktop. Start a phone hand-off to pair a phone.",
        )
    })?;
    let server = manager.current().ok_or_else(|| {
        RemoteError::new("remote.disabled", "Turn on Remote to reconnect your phone.")
    })?;
    let pin = server.pin();
    link.check_resumable(survey_link::now_ms(), &pin)
        .map_err(|error| RemoteError::from(SurveyError::from(error)))?;
    let restored = state
        .captures
        .load_survey(&link.survey_id)
        .map_err(|error| RemoteError::new(error.code(), error.to_string()))?;
    manager.surveys.resume(link, &restored.restored, &pin)?;
    Ok(RemoteSurveyResume {
        status: survey_status_for(&manager, &app)?,
        restored_positions: restored.restored.len(),
        restore_failures: restored.failures,
    })
}

#[tauri::command]
pub fn remote_survey_stop(app: AppHandle) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    manager.stop_tracking();
    if let Some(server) = manager.current() {
        server.clear_remote_view();
    }
    manager.surveys.stop(SurveyEndReason::DesktopEnded)?;
    survey_status_for(&manager, &app)
}

#[tauri::command]
pub fn remote_survey_status(app: AppHandle) -> Result<RemoteSurveyStatus, RemoteError> {
    let manager = manager(&app)?;
    survey_status_for(&manager, &app)
}

/// How long a phone capture may take from the request to the stored IR: the
/// recording itself is about 10 s, an older phone waits for a tap.
const PHONE_CAPTURE_TIMEOUT: Duration = Duration::from_secs(60);

/// One capture the survey screen asks the phone for.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneCaptureRequest {
    /// Wizard draft the recording is stored under.
    pub draft_id: String,
    pub point_id: String,
    /// `left`, `right` or `both`.
    pub channel: String,
    pub label: String,
    /// Output channels carrying the sweep.
    pub output_route: Vec<u16>,
    /// Keep the live correction on (the verification sweep).
    #[serde(default)]
    pub keep_live_processing: bool,
}

/// Record one capture on the joined phone and store it like a wired capture.
///
/// Sends the phone a single `capture_request`, waits for its upload and
/// resolves with the same payload as `measure://done`, so the survey screen
/// maps both microphones the same way. Fails with a clear error when no phone
/// has joined, the phone leaves, the capture is cancelled or nothing arrives
/// within [`PHONE_CAPTURE_TIMEOUT`].
#[tauri::command]
pub async fn remote_survey_capture(
    app: AppHandle,
    request: PhoneCaptureRequest,
) -> Result<crate::measure_commands::DoneDto, RemoteError> {
    let manager = manager(&app)?;
    let server = manager.current().ok_or_else(|| {
        RemoteError::new(
            "remote.disabled",
            "Turn on Remote to measure with the phone.",
        )
    })?;
    if server.joined_phones() == 0 {
        return Err(no_phone());
    }
    let channel = CaptureChannel::parse(&request.channel).ok_or_else(|| {
        RemoteError::new(
            "remote.capture.channel",
            "Pick the left, right or both speakers.",
        )
    })?;
    let (wire, reply) = manager.surveys.request_capture(CaptureAsk {
        draft_id: request.draft_id,
        point_id: request.point_id,
        channel,
        label: request.label,
        output_route: request.output_route,
        keep_live_processing: request.keep_live_processing,
    })?;
    if server.request_capture(wire).is_err() {
        manager.surveys.cancel_capture(SurveyError::PhoneLeft);
        return Err(no_phone());
    }
    let waited =
        tauri::async_runtime::spawn_blocking(move || reply.recv_timeout(PHONE_CAPTURE_TIMEOUT))
            .await
            .map_err(|error| RemoteError::new("remote.capture", error.to_string()))?;
    match waited {
        Ok(Ok(done)) => Ok(phone_done(done)),
        Ok(Err(error)) => Err(error.into()),
        Err(RecvTimeoutError::Timeout) => {
            cancel_phone_capture(&manager, SurveyError::CaptureTimeout);
            Err(SurveyError::CaptureTimeout.into())
        }
        Err(RecvTimeoutError::Disconnected) => Err(RemoteError::new(
            "remote.survey.not_active",
            "The phone measurement ended before the recording arrived.",
        )),
    }
}

/// Cancel the phone capture the survey screen is waiting for, if any.
#[tauri::command]
pub fn remote_survey_capture_cancel(app: AppHandle) -> Result<(), RemoteError> {
    let manager = manager(&app)?;
    cancel_phone_capture(&manager, SurveyError::CaptureCancelled);
    Ok(())
}

fn no_phone() -> RemoteError {
    RemoteError::new(
        "remote.capture.no_phone",
        "No phone is connected to this measurement. Open Calibrate on the phone and join.",
    )
}

/// Stop waiting for the requested capture and tell the phone.
fn cancel_phone_capture(manager: &RemoteManager, error: SurveyError) {
    if let Some((survey_id, point_id)) = manager.surveys.cancel_capture(error) {
        if let Some(server) = manager.current() {
            server.cancel_capture(&survey_id, &point_id);
        }
    }
}

/// The stored phone capture in the `measure://done` shape.
fn phone_done(done: PhoneCaptureDone) -> crate::measure_commands::DoneDto {
    use crate::measure_commands::{BandSnrDto, DoneDto, WarningDto};
    DoneDto {
        job_id: format!("phone-{}", done.summary.handle),
        sample_rate: done.summary.sample_rate,
        takes: Vec::new(),
        drift_ppm: done.drift_ppm,
        drift_samples: done
            .drift_ms
            .map(|ms| ms * f64::from(done.summary.sample_rate) / 1_000.0),
        drift_span_seconds: None,
        noise_floor_dbfs: None,
        peak_dbfs: done.peak_dbfs as f32,
        clipped: done.clipped,
        too_quiet: done.too_quiet,
        warnings: done
            .warning
            .map(|message| WarningDto {
                code: "measure.drift".to_string(),
                message,
            })
            .into_iter()
            .collect(),
        band_snr: done.band_snr.map(|snr| BandSnrDto {
            low_db: snr.low_db,
            mid_db: snr.mid_db,
            high_db: snr.high_db,
            passes: snr.passes(),
            bass_fails: snr.bass_fails(),
        }),
        capture: Some(done.summary),
    }
}

/// Start live locating for the active phone survey: play the click train on
/// the survey's two speakers and ask the phone to stream its mic. Progress
/// arrives as `room://tracking` events; positions only guide the user.
#[tauri::command]
pub fn room_tracking_start(
    app: AppHandle,
    speaker_height_m: Option<f64>,
    ear_height_m: Option<f64>,
    swapped: Option<bool>,
    output_pair: Option<u16>,
) -> Result<(), RemoteError> {
    let heights = [
        speaker_height_m.unwrap_or(live_tracking::DEFAULT_SPEAKER_HEIGHT_M),
        ear_height_m.unwrap_or(live_tracking::DEFAULT_EAR_HEIGHT_M),
    ];
    if heights
        .iter()
        .any(|height| !height.is_finite() || !(0.2..=3.0).contains(height))
    {
        return Err(RemoteError::new(
            "remote.tracking.height",
            "Speaker and ear heights must be between 0.2 and 3 m.",
        ));
    }
    let manager = manager(&app)?;
    let server = manager.current().ok_or_else(|| {
        RemoteError::new(
            "remote.disabled",
            "Turn on Remote before locating the phone.",
        )
    })?;
    let survey = manager
        .surveys
        .snapshot()
        .ok_or_else(|| RemoteError::from(SurveyError::NotActive))?;
    // The person may pick another pair after the phone survey started.
    let pair = output_pair.map(|first| [first, first.saturating_add(1)]);
    let route = pair
        .as_ref()
        .map(|pair| pair.as_slice())
        .or(survey.sweep.output_route.as_deref());
    let mut channels = match route {
        None => [0, 1],
        Some([left, right, ..]) => [*left, *right],
        Some(_) => {
            return Err(RemoteError::new(
                "remote.tracking.channels",
                "Locating needs two speakers on separate channels.",
            ))
        }
    };
    // The person swapped the channels after the grille found them reversed.
    if swapped == Some(true) {
        channels.swap(0, 1);
    }
    let kept = manager.take_kept(&survey.survey_id, channels);
    manager.stop_tracking();
    let mut slot = manager
        .tracking
        .lock()
        .map_err(|_| RemoteError::new("remote.tracking", "The tracking state is unavailable."))?;
    let setup = TrackingSetup {
        sample_rate: nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ,
        speaker_height_m: heights[0],
        ear_height_m: heights[1],
    };
    let sink = tracking_sink(&app, &server, &survey.survey_id);
    // After a reconnect the kept grille carries on: no new speaker check.
    let worker = match kept {
        Some(kept) => TrackingWorker::start_kept(setup, sink, kept)?,
        None => TrackingWorker::start(setup, sink)?,
    };
    let stream_no = server
        .request_mic_stream(
            &survey.survey_id,
            nf_remote_proto::StreamPurpose::Locate,
            960,
            nf_remote_proto::MAX_MIC_STREAM_SECONDS,
        )
        .map_err(|error| RemoteError::new("remote.tracking.stream", error.to_string()))?;
    #[cfg(target_os = "macos")]
    {
        let clicks = start_clicks(&app, channels, nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ)
            .inspect_err(|_| {
                server.stop_mic_stream(&survey.survey_id, stream_no);
            })?;
        *slot = Some(TrackingSession {
            survey_id: survey.survey_id,
            stream_no,
            worker,
            server: Arc::downgrade(&server),
            clicks: Some(clicks),
            channels,
        });
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (channels, worker, &mut slot);
        server.stop_mic_stream(&survey.survey_id, stream_no);
        Err(RemoteError::new(
            "remote.tracking.unsupported",
            "Locating the phone needs click playback, which this platform lacks.",
        ))
    }
}

/// Record a hold at a speaker's grille: 0 left, 1 right.
#[tauri::command]
pub fn room_tracking_hold(app: AppHandle, speaker: usize) -> Result<(), RemoteError> {
    if speaker > 1 {
        return Err(RemoteError::new(
            "remote.tracking.speaker",
            "Hold the left (0) or right (1) speaker.",
        ));
    }
    // A wired mic's session takes the hold when one runs.
    if crate::wired_tracking::hold(&app, speaker) {
        return Ok(());
    }
    let manager = manager(&app)?;
    let slot = manager
        .tracking
        .lock()
        .map_err(|_| RemoteError::new("remote.tracking", "The tracking state is unavailable."))?;
    let session = slot
        .as_ref()
        .ok_or_else(|| RemoteError::new("remote.tracking.not_active", "Start locating first."))?;
    session.worker.hold(speaker);
    Ok(())
}

/// Stop live locating: the clicks, the mic stream and the phone's dot.
#[tauri::command]
pub fn room_tracking_stop(app: AppHandle) -> Result<(), RemoteError> {
    crate::wired_tracking::stop(&app);
    manager(&app)?.stop_tracking();
    Ok(())
}

/// `room_phone_level_check` input.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct PhoneLevelRequest {
    /// Output channel for the burst; the default output's first when absent.
    pub output_channel: Option<u16>,
    /// Burst RMS level, dBFS.
    pub level_dbfs: f32,
    /// Output sample rate for the burst.
    pub sample_rate: u32,
}

/// What the phone heard, in the shape of the wired level check.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLevelDto {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
    pub snr_db: Option<f32>,
    pub clipped: bool,
    pub bands: nf_room::BandLevels,
}

/// Check the level with the phone's mic stream. Needs live locating, whose
/// stream it borrows; the clicks pause around the burst.
#[tauri::command]
pub async fn room_phone_level_check(
    app: AppHandle,
    request: PhoneLevelRequest,
) -> Result<PhoneLevelDto, RemoteError> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || phone_level_check_blocking(&app, &request))
            .await
            .map_err(|error| {
                RemoteError::new("remote.level", format!("level worker failed: {error}"))
            })?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, request);
        Err(RemoteError::new(
            "remote.level.unsupported",
            "Checking the level with the phone needs macOS.",
        ))
    }
}

#[cfg(target_os = "macos")]
fn phone_level_check_blocking(
    app: &AppHandle,
    request: &PhoneLevelRequest,
) -> Result<PhoneLevelDto, RemoteError> {
    use neutrafi_desktop::phone_level;
    use nf_audio_macos::{play_noise_burst, NoiseBurstConfig, OutputRoute, PlaybackOptions};
    let manager = manager(app)?;
    let stream = manager.pause_clicks().ok_or_else(|| {
        RemoteError::new(
            "remote.level.no_stream",
            "Live locating must run to check the level with the phone.",
        )
    })?;
    let result = (|| {
        // Let the last click die away before the noise floor.
        std::thread::sleep(std::time::Duration::from_millis(300));
        manager.level_tap.start();
        std::thread::sleep(std::time::Duration::from_secs(1));
        let noise = manager.level_tap.take();
        let output_uid = nf_audio_macos::default_output_uid()
            .map_err(|error| RemoteError::new("remote.level.output", error.to_string()))?;
        let hook = crate::measure_commands::build_hook(app, true)
            .map_err(|error| RemoteError::new("remote.level.output", error.message.clone()))?;
        let mut options = PlaybackOptions::new().with_hook(hook);
        if let Some(channel) = request.output_channel {
            options = options.with_output_route(OutputRoute::Channels(vec![channel]));
        }
        play_noise_burst(
            &NoiseBurstConfig {
                output_uid,
                sample_rate: request.sample_rate,
                level_dbfs: request.level_dbfs,
                burst_s: 2.0,
                pad_s: 0.25,
            },
            options,
        )
        .map_err(|error| RemoteError::new("remote.level.play", error.to_string()))?;
        // The stream arrives late over the network.
        std::thread::sleep(std::time::Duration::from_secs(1));
        let heard = manager.level_tap.take();
        phone_level::reading(&noise, &heard, phone_level::SAMPLE_RATE_HZ * 3 / 2).ok_or_else(|| {
            RemoteError::new(
                "remote.level.no_burst",
                "The phone did not hear the test sound.",
            )
        })
    })();
    manager.level_tap.stop();
    manager.resume_clicks(app, stream);
    result.map(|level| PhoneLevelDto {
        rms_dbfs: level.rms_dbfs,
        peak_dbfs: level.peak_dbfs,
        noise_floor_dbfs: level.noise_floor_dbfs,
        snr_db: level.snr_db,
        clipped: level.clipped,
        bands: level.bands,
    })
}

/// Show the survey step on the phone (protocol v1.3 `remote_view`). A no-op
/// while Remote is off or no phone survey is open, so the survey screen can
/// publish every step without checking.
#[tauri::command]
pub fn remote_view_publish(
    app: AppHandle,
    view: RemoteViewId,
    actions: Vec<RemoteActionId>,
    data: Option<Value>,
) -> Result<(), RemoteError> {
    let manager = manager(&app)?;
    let (Some(server), Some(survey)) = (manager.current(), manager.surveys.snapshot()) else {
        return Ok(());
    };
    let revision = manager.view_revision.fetch_add(1, Ordering::Relaxed) + 1;
    server
        .publish_remote_view(RemoteView {
            survey_id: survey.survey_id,
            revision,
            view,
            actions,
            data: data.unwrap_or(Value::Object(Default::default())),
        })
        .map_err(|error| RemoteError::new("remote.view", error.to_string()))
}

/// Stop showing a survey step on the phone.
#[tauri::command]
pub fn remote_view_clear(app: AppHandle) -> Result<(), RemoteError> {
    if let Some(server) = manager(&app)?.current() {
        server.clear_remote_view();
    }
    Ok(())
}

/// Sends each notice to the desktop UI and each dot to the phone.
fn tracking_sink(app: &AppHandle, server: &Arc<RemoteServer>, survey_id: &str) -> NoticeSink {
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
pub(crate) fn stop_clicks(clicks: nf_audio_macos::measurement::ClickTrainPlayer) {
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
) -> Result<nf_audio_macos::measurement::ClickTrainPlayer, RemoteError> {
    use nf_audio_macos::measurement::{
        start_click_train, ClickTrainConfig, PlaybackOptions, DEFAULT_CLICK_LEVEL_DBFS,
    };
    let clicks_error = |message: String| RemoteError::new("remote.tracking.clicks", message);
    let output_uid =
        nf_audio_macos::default_output_uid().map_err(|error| clicks_error(error.to_string()))?;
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

#[tauri::command]
pub fn remote_devices_list(app: AppHandle) -> Result<RemoteDevices, RemoteError> {
    let manager = manager(&app)?;
    let (devices, live) = match manager.current() {
        Some(server) => (server.devices()?, server.live_connections()),
        None => (Vec::new(), Default::default()),
    };
    let devices = devices
        .into_iter()
        .map(|device| {
            let connected = live.is_connected(&device.id);
            RemoteDeviceEntry { device, connected }
        })
        .collect();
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
    manager: &RemoteManager,
    _app: &AppHandle,
) -> Result<RemoteStatus, RemoteError> {
    let error = manager.error();
    if let Some(server) = server {
        let info = server.info();
        let pairing = server
            .pairing_status()
            .map(|ticket| pairing_view(&server, ticket));
        let live = server.live_connections();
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
            connected_phones: live.connections,
            connected_device_ids: live.device_ids,
            error,
        })
    } else {
        Ok(RemoteStatus {
            enabled: false,
            running: false,
            desktop_name: computer_name(),
            pin: None,
            port: None,
            host: None,
            path: None,
            mdns: false,
            pairing: None,
            connected_phones: 0,
            connected_device_ids: Vec::new(),
            error,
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
            (pairing, status_for(Some(server), manager, app)?)
        }
        None => (None, status_for(None, manager, app)?),
    };
    Ok(RemoteSurveyStatus {
        active: manager.surveys.is_active(),
        phone_connected: manager
            .current()
            .is_some_and(|server| server.joined_phones() > 0),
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

/// The computer's name as the phone and mDNS advertise it, within the
/// protocol's 128-character desktop name limit. Falls back to Neutrafi.
pub(crate) fn computer_name_from(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Neutrafi".to_string();
    }
    let mut end = trimmed.len().min(128);
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let fitted = trimmed[..end].trim();
    if fitted.is_empty() {
        "Neutrafi".to_string()
    } else {
        fitted.to_string()
    }
}

pub(crate) fn computer_name() -> String {
    let raw = gethostname::gethostname().to_string_lossy().into_owned();
    computer_name_from(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::correction_commands::CorrectionControl;
    use nf_correction::{CorrectionSettings, CorrectionSource};
    use nf_devices::{sample_output, DeviceVolume, FakeBackend};
    use nf_eq::{Channel, FilterKind, ParametricBand};
    use nf_profile::Correction;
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

    type RecordedEvents = Arc<Mutex<Vec<CorrectionSnapshot>>>;
    type RecordedVolume = Arc<Mutex<Vec<VolumeChange>>>;

    /// A default output with writable volume (50 %) and mute, like a USB DAC.
    fn usb_output() -> FakeBackend {
        let mut device = sample_output("dac", "Desk DAC");
        device.is_default_output = true;
        device.volume = Some(DeviceVolume {
            level: 0.5,
            writable: true,
            path: "usb".to_string(),
        });
        FakeBackend::with_devices(vec![device])
    }

    fn backend_with_correction(
        root: &std::path::Path,
        store: ProfileStore,
    ) -> (
        DesktopRemoteBackend,
        Arc<Mutex<CorrectionControl>>,
        RecordedEvents,
    ) {
        let (backend, control, events, _) = backend_with_devices(root, store, usb_output());
        (backend, control, events)
    }

    fn backend_with_devices(
        root: &std::path::Path,
        store: ProfileStore,
        devices: FakeBackend,
    ) -> (
        DesktopRemoteBackend,
        Arc<Mutex<CorrectionControl>>,
        RecordedEvents,
        RecordedVolume,
    ) {
        let control = Arc::new(Mutex::new(CorrectionControl::default()));
        control
            .lock()
            .unwrap()
            .set_settings(CorrectionSettings {
                enabled: true,
                source: CorrectionSource::Headphone,
                bands: vec![ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 1_000.0,
                    gain_db: 3.0,
                    q: 1.0,
                    channel: Channel::Both,
                }],
                preamp_db: 0.0,
            })
            .expect("correction settings");
        let events: RecordedEvents = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let events = Arc::clone(&events);
            Arc::new(move |snapshot: &CorrectionSnapshot| {
                events.lock().unwrap().push(snapshot.clone());
            }) as CorrectionEventSink
        };
        let volume: RecordedVolume = Arc::new(Mutex::new(Vec::new()));
        let volume_sink = {
            let volume = Arc::clone(&volume);
            Arc::new(move |change: &VolumeChange| {
                volume.lock().unwrap().push(change.clone());
            }) as VolumeEventSink
        };
        (
            DesktopRemoteBackend::new(
                None,
                store,
                SurveyHub::new(root.join("app-data")),
                Arc::clone(&control),
                Some(sink),
                // The backend lives for the server's lifetime; tests leak one fake.
                Box::leak(Box::new(devices)),
                Some(volume_sink),
            ),
            control,
            events,
            volume,
        )
    }

    #[test]
    fn phone_volume_and_mute_drive_a_writable_output_device() {
        let (root, store) = temp_store();
        let devices = usb_output();
        let (backend, control, _, volume) = backend_with_devices(&root, store, devices.clone());

        let initial = backend.state();
        assert_eq!(initial.volume, 50.0);
        assert!(!initial.mute);
        let output = initial.output.expect("the default output is reported");
        assert_eq!(output.device_id, "dac");
        assert_eq!(output.name, "Desk DAC");
        assert_eq!(output.sample_rate_hz, 48_000);
        assert_eq!(output.channels, 2);

        backend.set_volume(72.5).unwrap();
        assert_eq!(devices.get_volume("dac").unwrap().unwrap().level, 0.725);
        assert_eq!(
            control.lock().unwrap().software_volume(),
            1.0,
            "the software volume stays at unity when the device has its own"
        );
        backend.set_mute(true).unwrap();
        assert!(devices.get_mute("dac").unwrap().unwrap().muted);
        assert!(!control.lock().unwrap().software_muted());

        let state = backend.state();
        assert_eq!(state.volume, 72.5);
        assert!(state.mute, "set_volume and set_mute are independent");
        let recorded = volume.lock().unwrap().clone();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[1].path, "usb");
        assert!(recorded[1].muted);

        // A volume key on the Mac is reported without a phone command.
        volume_control::step(&devices, &control, volume_control::STEP).unwrap();
        let state = backend.state();
        assert_eq!(state.volume, 74.0);
        assert!(!state.mute, "a key step unmutes, like macOS");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn only_a_changed_remote_preference_acts() {
        let last = Mutex::new(None);
        assert!(preference_changed(&last, false), "first value acts");
        assert!(
            !preference_changed(&last, false),
            "a reload of other keys does not stop Remote"
        );
        assert!(preference_changed(&last, true));
        assert!(!preference_changed(&last, true));
        assert!(preference_changed(&last, false));
    }

    #[tokio::test]
    async fn remote_preference_on_starts_a_listener_at_launch() {
        let (root, store) = temp_store();
        let path = root.join("config.toml");
        fs::write(&path, "[remote]\nenabled = true\n").unwrap();
        let manager = crate::config::ConfigManager::open(path.clone());
        assert!(manager.config().remote.enabled);
        let mut config = server_config_for_launch(
            manager.config().remote.enabled,
            root.join("remote"),
            "Study Mac".to_string(),
            "0.1.0".to_string(),
        )
        .expect("enabled preference asks for a listener");
        config.port = 0;
        config.bind = nf_remote_server::BindMode::Loopback;
        config.bind_addr = Some("127.0.0.1".parse().unwrap());
        config.advertise = false;
        let (backend, _, _) = backend_with_correction(&root, store);
        let server = RemoteServer::start(config, Arc::new(backend))
            .await
            .expect("listener starts");
        assert_eq!(server.info().desktop_name, "Study Mac");
        assert!(server.local_addr().port() > 0);
        assert!(server_config_for_launch(
            false,
            root.join("remote"),
            "Study Mac".to_string(),
            "0.1.0".to_string(),
        )
        .is_none());
        server.shutdown();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn computer_name_fits_the_protocol_limit_and_falls_back() {
        assert_eq!(computer_name_from("  Study-Mac  "), "Study-Mac");
        assert_eq!(computer_name_from("   "), "Neutrafi");
        let long = format!("{}-{}", "a".repeat(120), "b".repeat(30));
        let fitted = computer_name_from(&long);
        assert!(fitted.len() <= 128);
        assert_eq!(fitted, format!("{}-{}", "a".repeat(120), "bbbbbbb"));
        assert!(!computer_name().is_empty());
        assert!(computer_name().len() <= 128);
    }

    #[test]
    fn state_lists_switchable_outputs_in_device_order() {
        let (root, store) = temp_store();
        let mut main = sample_output("main", "Main Output");
        main.is_default_output = true;
        let mut phones = sample_output("phones", "Headphones");
        phones.nominal_sample_rate = 44_100.0;
        let mut input = sample_output("input", "USB Mic");
        input.kind = nf_devices::DeviceKind::Input;
        input.output_channels = 0;
        input.input_channels = 2;
        let mut mono = sample_output("mono", "Mono Out");
        mono.output_channels = 1;
        let mut gone = sample_output("gone", "Gone");
        gone.alive = false;
        let mut long_name = sample_output("long", "Long");
        long_name.name = "x".repeat(129);
        let devices = FakeBackend::with_devices(vec![main, phones, input, mono, gone, long_name]);
        let (backend, _, _, _) = backend_with_devices(&root, store, devices);

        let state = backend.state();
        assert_eq!(
            state
                .output
                .as_ref()
                .map(|output| output.device_id.as_str()),
            Some("main")
        );
        let outputs = state.outputs.expect("output list");
        assert_eq!(
            outputs
                .iter()
                .map(|output| output.device_id.as_str())
                .collect::<Vec<_>>(),
            ["main", "phones"]
        );
        assert_eq!(outputs[1].sample_rate_hz, 44_100);
        assert_eq!(outputs[1].channels, 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn phone_volume_and_mute_fall_back_to_the_software_volume() {
        let (root, store) = temp_store();
        let mut device = sample_output("hdmi", "TV");
        device.is_default_output = true;
        device.volume = None;
        device.mute = None;
        let devices = FakeBackend::with_devices(vec![device]);
        let (backend, control, _, volume) = backend_with_devices(&root, store, devices);

        backend.set_volume(40.0).unwrap();
        backend.set_mute(true).unwrap();
        assert_eq!(control.lock().unwrap().software_volume(), 0.4);
        assert!(control.lock().unwrap().software_muted());
        let state = backend.state();
        assert_eq!(state.volume, 40.0);
        assert!(state.mute);
        assert!(volume
            .lock()
            .unwrap()
            .iter()
            .all(|change| change.path == "software"));

        backend.set_mute(false).unwrap();
        assert!(!control.lock().unwrap().software_muted());
        assert_eq!(control.lock().unwrap().software_volume(), 0.4);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn backend_drives_the_live_correction_stage_and_reports_it() {
        let (root, store) = temp_store();
        let (backend, control, events) = backend_with_correction(&root, store);
        let mut runtime = control
            .lock()
            .unwrap()
            .prepare_session(48_000)
            .expect("session");

        backend.set_volume(72.5).unwrap();
        backend.set_mute(true).unwrap();
        backend.bypass_hold().unwrap();

        let state = backend.state();
        assert_eq!(state.volume, 72.5);
        assert!(state.mute);
        assert!(state.bypassed);
        assert!(state.correction_enabled, "bypass never disables Correction");
        assert!(state.headroom_db <= 0.0);
        assert_eq!(
            events.lock().unwrap().last().map(|event| event.bypassed),
            Some(true)
        );
        // The hold is an atomic on the live stage, not a bank rebuild.
        let held_build = runtime.consumer.read().build_id();

        backend.set_correction(false).unwrap();
        let state = backend.state();
        assert!(!state.correction_enabled);
        assert!(
            state.bypassed,
            "disabling Correction leaves the hold visible"
        );
        let published = *runtime.consumer.read();
        assert!(
            !published.enabled(),
            "the live correction bank must follow the phone switch"
        );
        assert_ne!(published.build_id(), held_build);
        assert!(!events.lock().unwrap().last().unwrap().settings.enabled);

        backend.bypass_release().unwrap();
        assert!(!backend.state().bypassed);
        assert!(!backend.state().correction_enabled);

        // A change made by the desktop UI (here directly on the shared
        // control) is reported to the phone without a phone command.
        control.lock().unwrap().set_bypass(true);
        assert!(backend.state().bypassed);
        control.lock().unwrap().set_bypass(false);
        control.lock().unwrap().clear_session();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn backend_switches_profiles_and_applies_their_correction() {
        let (root, store) = temp_store();
        let mut headphone = store.get("flat").unwrap();
        headphone.id = "headphone-test".to_string();
        headphone.name = "Headphone test".to_string();
        headphone.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
            model_name: "Test".to_string(),
            source: "user.txt".to_string(),
            file_sha256: "a".repeat(64),
            kind: nf_profile::HeadphoneCorrectionKind::Parametric,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 2_000.0,
                gain_db: -3.0,
                q: 1.0,
                channel: Channel::Both,
            }],
            points: Vec::new(),
            preamp_db: 0.0,
        });
        store.save(&headphone).unwrap();

        let (backend, control, events) = backend_with_correction(&root, store);
        let before = backend.state();
        assert_eq!(before.active_profile_id.as_deref(), Some("flat"));
        assert_eq!(
            before
                .profiles
                .iter()
                .find(|profile| profile.id == "flat")
                .map(|profile| profile.kind),
            Some(ProfileKind::None)
        );

        backend.switch_profile("flat").unwrap();
        let after = backend.state();
        assert_eq!(after.active_profile_id.as_deref(), Some("flat"));
        assert!(!after.correction_enabled);
        assert!(!control.lock().unwrap().snapshot().settings.enabled);

        backend.switch_profile("headphone-test").unwrap();
        let headphone_state = backend.state();
        assert_eq!(
            headphone_state.active_profile_id.as_deref(),
            Some("headphone-test")
        );
        assert!(headphone_state.correction_enabled);
        let snapshot = control.lock().unwrap().snapshot();
        assert_eq!(snapshot.settings.source, CorrectionSource::Headphone);
        assert_eq!(snapshot.settings.bands.len(), 1);
        assert_eq!(
            events
                .lock()
                .unwrap()
                .last()
                .map(|event| event.settings.bands.len()),
            Some(1)
        );

        assert!(backend.switch_profile("missing").is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn survey_join_reports_not_active_without_an_active_survey() {
        let (root, store) = temp_store();
        let (backend, _, _) = backend_with_correction(&root, store);
        let error = backend
            .join_survey("phone-test", None, SurveyRole::PhoneMic)
            .unwrap_err();
        assert_eq!(error.code, nf_remote_proto::ErrorCode::SurveyNotActive);
        let _ = fs::remove_dir_all(root);
    }
}
