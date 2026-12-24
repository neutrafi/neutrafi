use super::{
    profile_not_available, volume_control, AppHandle, Arc, BackendError, CaptureOutcome,
    CapturedPoint, CorrectionControl, CorrectionSnapshot, DeviceBackend, DeviceError,
    MicStreamChunk, Mutex, OutputInfo, ProfileKind, ProfileList, ProfileStore, RemoteActionId,
    RemoteActionNotice, RemoteBackend, RemoteProfileSummary, RemoteState, StoreError, SurveyHub,
    SurveyRole, SurveySession, SurveyStatus, Value, VolumeChange, MANAGER, MAX_STATE_OUTPUTS,
    MAX_STATE_PROFILES,
};
use crate::CommandError;
use std::sync::PoisonError;
use tauri::Manager;

/// Sink used to forward a live Correction snapshot to the desktop UI.
pub(super) type CorrectionEventSink = Arc<dyn Fn(&CorrectionSnapshot) + Send + Sync>;

/// Sink for the follow-up to a phone volume or mute change on the desktop.
pub(super) type VolumeEventSink = Arc<dyn Fn(&VolumeChange) + Send + Sync>;

/// Sink for the follow-up to a phone profile switch on the desktop.
pub(super) type ProfileEventSink = Arc<dyn Fn() + Send + Sync>;

/// Sink notified when Remote's pairing, device, connection or survey status
/// changes, so the desktop UI can re-read it once.
pub(super) type StatusEventSink = Arc<dyn Fn() + Send + Sync>;

/// What the devices said when they last answered.
#[derive(Clone)]
pub(super) struct Heard {
    volume: VolumeChange,
    output: Option<OutputInfo>,
    outputs: Vec<OutputInfo>,
}

/// Backend implementation over the profile store and the live desktop
/// controls.
///
/// Volume and mute go through [`volume_control`], the same path as the volume
/// keys and the tray: the output's own volume and mute when the device allows
/// it, otherwise Neutrafi's software volume. Correction is the same
/// [`CorrectionControl`] the desktop UI drives, so phone commands update the
/// live stage, publish a new bank and emit the desktop's correction event.
#[derive(Clone)]
pub(super) struct DesktopRemoteBackend {
    /// Present in the desktop app so `switch_output` can use the Outputs page
    /// path and its profile, fallback and saved-output rules.
    pub(super) app: Option<AppHandle>,
    pub(super) store: ProfileStore,
    pub(super) surveys: Arc<SurveyHub>,
    pub(super) correction: Arc<Mutex<CorrectionControl>>,
    pub(super) events: Option<CorrectionEventSink>,
    pub(super) devices: &'static dyn DeviceBackend,
    /// Whether the devices can answer now. A phone must not wait until someone
    /// at the desktop answers macOS.
    pub(super) devices_ready: fn() -> Result<(), CommandError>,
    pub(super) heard: Arc<Mutex<Option<Heard>>>,
    pub(super) volume_events: Option<VolumeEventSink>,
    pub(super) profile_events: Option<ProfileEventSink>,
    pub(super) status_events: Option<StatusEventSink>,
}

impl DesktopRemoteBackend {
    pub(super) fn new(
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
            devices_ready: crate::audio_start::devices_ready,
            heard: Arc::default(),
            volume_events,
            profile_events: None,
            status_events: None,
        }
    }

    pub(super) fn with_profile_events(mut self, events: ProfileEventSink) -> Self {
        self.profile_events = Some(events);
        self
    }

    pub(super) fn with_status_events(mut self, events: StatusEventSink) -> Self {
        self.status_events = Some(events);
        self
    }

    /// Whether the software level and mute reach the output, or will.
    fn volume_active(&self) -> bool {
        self.app.as_ref().is_some_and(volume_control::volume_active)
    }

    fn processing(&self) -> bool {
        self.app
            .as_ref()
            .is_some_and(|app| crate::live_tap_running(&app.state()))
    }

    fn wait_for_devices(&self) -> Result<(), BackendError> {
        (self.devices_ready)().map_err(|error| BackendError::not_available(error.message))
    }

    /// The volume and outputs, or the last known ones while the devices cannot
    /// answer. None when they never did.
    fn heard(&self) -> Option<Heard> {
        let now = (self.devices_ready)().is_ok().then(|| Heard {
            volume: volume_control::current(self.devices, &self.correction, self.volume_active()),
            output: self.output(),
            outputs: self.outputs(),
        });
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        if now.is_some() {
            *heard = now;
        }
        heard.clone()
    }

    pub(super) fn volume_changed(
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
    pub(super) fn output_from_device(device: &nf_devices::AudioDevice) -> Option<OutputInfo> {
        let output = OutputInfo {
            sample_rate_hz: device.nominal_sample_rate.round() as u32,
            channels: u16::try_from(device.output_channels).ok()?,
            device_id: device.uid.clone(),
            name: fit(device.name.clone(), 128),
        };
        let fits = (1..=256).contains(&output.device_id.chars().count())
            && !output.name.is_empty()
            && (8_000..=384_000).contains(&output.sample_rate_hz)
            && (1..=32).contains(&output.channels);
        fits.then_some(output)
    }

    /// The output in use as the phone shows it: a playing group, or the default
    /// output. Absent when there is none or
    /// it falls outside the protocol's ranges, since an invalid `state` cannot
    /// be sent.
    pub(super) fn output(&self) -> Option<OutputInfo> {
        #[cfg(target_os = "macos")]
        if let Some((id, name, rate)) = self
            .app
            .as_ref()
            .and_then(crate::device_commands::running_group)
        {
            return Some(OutputInfo {
                sample_rate_hz: rate.round() as u32,
                channels: 2,
                device_id: id,
                name: fit(name, 128),
            });
        }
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
    pub(super) fn outputs(&self) -> Vec<OutputInfo> {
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

    pub(super) fn correction(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, CorrectionControl>, BackendError> {
        self.correction
            .lock()
            .map_err(|_| BackendError::internal("The desktop correction state is unavailable."))
    }

    pub(super) fn emit_correction(&self, snapshot: &CorrectionSnapshot) {
        if let Some(events) = &self.events {
            events(snapshot);
        }
    }

    pub(super) fn store_error(error: StoreError) -> BackendError {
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
    fn status_changed(&self) {
        if let Some(events) = &self.status_events {
            events();
        }
    }

    fn warn(&self, message: &str) {
        tracing::warn!("Remote: {message}");
    }

    fn state(&self) -> RemoteState {
        let list = self.store.list().unwrap_or(ProfileList {
            profiles: Vec::new(),
            active_id: None,
        });
        let heard = self.heard();
        // The live Correction stage is the source of truth, so the phone sees
        // the same switch and A/B state as the desktop UI.
        let (neutrafi_enabled, bypassed, plays, headroom_db, software_volume) = self
            .correction
            .lock()
            .ok()
            .map(|control| {
                let snapshot = control.snapshot();
                (
                    snapshot.settings.enabled,
                    snapshot.bypassed,
                    fit(snapshot.plays, 80),
                    f64::from(snapshot.headroom_db),
                    control.software_volume(),
                )
            })
            .unwrap_or((false, false, "Original sound".to_string(), 0.0, 1.0));
        let (level, mute, output, outputs) = match heard {
            Some(heard) => (
                heard.volume.level,
                heard.volume.muted,
                heard.output,
                heard.outputs,
            ),
            None => (software_volume, false, None, Vec::new()),
        };
        let (effect_state, effect_message) = self
            .app
            .as_ref()
            .and_then(|app| crate::audio_status_for(&app.state()).ok())
            .map(|audio| match audio.effect_state {
                Some(state) => (Some(state), effect_message(audio.message)),
                None => (None, None),
            })
            .unwrap_or((None, None));
        let mut profiles = list.profiles;
        if profiles.len() > MAX_STATE_PROFILES {
            // The active profile keeps a place in the list the phone gets.
            let active = profiles
                .iter()
                .skip(MAX_STATE_PROFILES)
                .position(|profile| Some(&profile.id) == list.active_id.as_ref());
            if let Some(index) = active {
                profiles.swap(MAX_STATE_PROFILES - 1, MAX_STATE_PROFILES + index);
            }
            profiles.truncate(MAX_STATE_PROFILES);
        }
        RemoteState {
            seq: 0,
            // 0–100 on the wire, rounded to 0.01 so a phone value echoes back.
            volume: (f64::from(level) * 10_000.0).round() / 100.0,
            mute,
            neutrafi_enabled,
            bypassed,
            processing: Some(self.processing()),
            plays,
            active_profile_id: list.active_id,
            profiles: profiles
                .into_iter()
                .map(|profile| RemoteProfileSummary {
                    id: profile.id,
                    name: fit(profile.name, 80),
                    kind: profile_kind(&profile.kind),
                    correction_enabled: profile.kind != "flat",
                })
                .collect(),
            output,
            outputs: Some(outputs),
            // A large EQ cut on top of the correction can pass the wire's range.
            headroom_db: headroom_db.clamp(-24.0, 24.0),
            survey: None,
            updated_at: None,
            effect_state,
            effect_message,
        }
    }

    fn set_volume(&self, volume: f64) -> Result<(), BackendError> {
        self.wait_for_devices()?;
        let level = (volume / 100.0).clamp(0.0, 1.0) as f32;
        self.volume_changed(volume_control::set_level(
            self.devices,
            &self.correction,
            level,
            None,
            self.volume_active(),
        ))
    }

    fn set_mute(&self, mute: bool) -> Result<(), BackendError> {
        self.wait_for_devices()?;
        self.volume_changed(volume_control::set_muted(
            self.devices,
            &self.correction,
            mute,
            self.volume_active(),
        ))
    }

    fn set_neutrafi(&self, enabled: bool) -> Result<(), BackendError> {
        // Bypass is intentionally independent: turning Neutrafi off while a
        // hold is active leaves `bypassed` true until release.
        let snapshot = self
            .correction()?
            .switch(enabled)
            .map_err(BackendError::internal)?;
        self.emit_correction(&snapshot);
        Ok(())
    }

    fn bypass_hold(&self) -> Result<bool, BackendError> {
        let snapshot = {
            let mut control = self.correction()?;
            let now = control.snapshot();
            if !now.settings.enabled || now.bypassed {
                // Product rule: no correction to compare, so this is a no-op.
                return Ok(false);
            }
            control.set_bypass(true)
        };
        self.emit_correction(&snapshot);
        Ok(true)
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
        // The phone acts on the output that plays, as the tray does.
        let profile = self.store.get(profile_id).map_err(Self::store_error)?;
        let snapshot = {
            let mut control = self.correction()?;
            let output = control.output().unwrap_or_default().to_string();
            control
                .set_correction(&output, &profile)
                .map_err(BackendError::internal)?;
            control.snapshot()
        };
        self.emit_correction(&snapshot);
        if let Some(events) = &self.profile_events {
            events();
        }
        Ok(())
    }

    fn switch_output(&self, device_id: &str) -> Result<(), BackendError> {
        let app = self.app.as_ref().ok_or_else(|| {
            BackendError::not_available("This desktop cannot switch outputs in this session.")
        })?;
        self.wait_for_devices()?;
        // Same path as picking an output in the Outputs page: the sound of the
        // device, the saved last choice and the fallback rules apply.
        crate::device_commands::select_output_blocking(app, device_id.to_string())
            .map(|_| ())
            .map_err(|error| {
                if error.code == "outputs.device_not_found"
                    || error.code == "outputs.device_missing"
                {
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

    fn open_survey(&self, device_id: &str) -> Option<SurveyStatus> {
        // Without a live survey the hint would be read from the saved links.
        if !self.surveys.is_active() {
            return None;
        }
        let hint = self.surveys.resume_hint(device_id)?;
        hint.active.then_some(SurveyStatus {
            survey_id: hint.survey_id,
            point_index: hint.point_index,
            point_count: hint.point_count,
            role: SurveyRole::PhoneMic,
        })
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
                    let key = (session.survey_id.clone(), session.train.clone());
                    if let Some(kept) = session.end_keeping(&reason) {
                        if let Ok(mut slot) = manager.kept_tracking.lock() {
                            *slot = Some((key.0, key.1, kept));
                        }
                    }
                });
            }
        }
    }
}

/// The state text for the phone, or none when there is no text.
fn effect_message(message: String) -> Option<String> {
    (!message.is_empty()).then(|| fit(message, 300))
}

/// `text` within the protocol's `max` characters; a cut one ends with `…`.
fn fit(text: String, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some(_) => text.chars().take(max - 1).chain(['…']).collect(),
        None => text,
    }
}

pub(super) fn profile_kind(kind: &str) -> ProfileKind {
    match kind {
        "room" => ProfileKind::Speaker,
        "headphone" => ProfileKind::Headphone,
        _ => ProfileKind::None,
    }
}

#[cfg(test)]
mod tests {
    use super::effect_message;

    #[test]
    fn effect_message_drops_empty_and_clips_a_long_output_name() {
        assert_eq!(effect_message(String::new()), None);
        let short = "Neutrafi is not set up on Speakers.".to_string();
        assert_eq!(effect_message(short.clone()), Some(short));

        let name = "Very Long Output Name ".repeat(20);
        let original = format!("Neutrafi is not set up on {name}.");
        let clipped = effect_message(original).expect("clipped message");
        assert_eq!(clipped.chars().count(), 300);
        assert!(clipped.ends_with('…'));
        assert!(clipped.starts_with("Neutrafi is not set up on Very Long"));

        // The limit counts characters: a name in another script is not cut early.
        let unicode = format!("Neutrafi is not set up on {}.", "音".repeat(200));
        assert_eq!(effect_message(unicode.clone()), Some(unicode));
    }
}
