//! Shared owner of the current survey: start, stop and resume.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Shared owner of the current survey.
pub struct SurveyHub {
    pub(super) data_dir: PathBuf,
    pub(super) current: Mutex<Option<ActiveSurvey>>,
    pub(super) event_sink: Mutex<Option<SurveyEventSink>>,
    pub(super) capture_sink: Mutex<Option<PhoneCaptureSink>>,
    pub(super) playback_sink: Mutex<Option<SweepPlaybackSink>>,
    /// Held while a sweep plays, so a sweep for a new request waits until a
    /// cancelled one has stopped and restored live processing.
    pub(super) sweeping: Arc<Mutex<()>>,
}

impl std::fmt::Debug for SurveyHub {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SurveyHub")
            .field("data_dir", &self.data_dir)
            .field("active", &self.is_active())
            .finish_non_exhaustive()
    }
}

impl SurveyHub {
    /// Create a hub that stores IR sidecars under `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            data_dir: data_dir.into(),
            current: Mutex::new(None),
            event_sink: Mutex::new(None),
            capture_sink: Mutex::new(None),
            playback_sink: Mutex::new(None),
            sweeping: Arc::new(Mutex::new(())),
        })
    }

    /// Install the shell event sink.
    pub fn set_event_sink(&self, sink: SurveyEventSink) {
        if let Ok(mut slot) = self.event_sink.lock() {
            *slot = Some(sink);
        }
    }

    /// Install the durable capture sink.
    pub fn set_capture_sink(&self, sink: PhoneCaptureSink) {
        if let Ok(mut slot) = self.capture_sink.lock() {
            *slot = Some(sink);
        }
    }

    /// Install the output-side sweep player.
    pub fn set_playback_sink(&self, sink: SweepPlaybackSink) {
        if let Ok(mut slot) = self.playback_sink.lock() {
            *slot = Some(sink);
        }
    }

    /// Directory holding the survey recordings and links (the app data root).
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Draft id of the active survey, when it was started from the wizard.
    pub fn active_draft_id(&self) -> Option<String> {
        self.current.lock().ok().and_then(|slot| {
            slot.as_ref()
                .and_then(|survey| survey.link.draft_id.clone())
        })
    }

    /// Start a survey unless one is already active.
    pub fn start(
        &self,
        name: Option<String>,
        point_count: Option<usize>,
    ) -> Result<SurveySnapshot, SurveyError> {
        self.start_with_sweep(name, point_count, SweepSettings::default())
    }

    /// Start a survey with explicit sweep settings (tests and future UI).
    pub fn start_with_sweep(
        &self,
        name: Option<String>,
        point_count: Option<usize>,
        sweep: SweepSettings,
    ) -> Result<SurveySnapshot, SurveyError> {
        self.start_linked(name, point_count, sweep, None, None)
    }

    /// Start a survey whose phone association is saved, so a phone can rejoin
    /// it after a restart. `draft_id` ties it to the wizard draft and
    /// `desktop_pin` records the certificate the phone trusts.
    pub fn start_linked(
        &self,
        name: Option<String>,
        point_count: Option<usize>,
        sweep: SweepSettings,
        draft_id: Option<String>,
        desktop_pin: Option<String>,
    ) -> Result<SurveySnapshot, SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        if slot.is_some() {
            return Err(SurveyError::AlreadyActive);
        }
        if let Some(draft_id) = &draft_id {
            // The new survey takes over; an older link would offer the old one.
            survey_link::remove_for_draft(&self.data_dir, draft_id)?;
        }
        let event_sink = self.event_sink.lock().ok().and_then(|slot| slot.clone());
        let playback_sink = self.playback_sink.lock().ok().and_then(|slot| slot.clone());
        let mut survey = ActiveSurvey::new(
            self.data_dir.clone(),
            name.unwrap_or_else(|| "Phone measurement".to_string()),
            point_count.unwrap_or(DEFAULT_POINT_COUNT),
            sweep,
            event_sink,
            playback_sink,
        )?;
        survey.capture_sink = self.capture_sink.lock().ok().and_then(|slot| slot.clone());
        survey.link.draft_id = draft_id;
        survey.link.desktop_pin = desktop_pin;
        survey.persist_links = true;
        survey.persist_link()?;
        let snapshot = survey.snapshot();
        *slot = Some(survey);
        Ok(snapshot)
    }

    /// The measurement is saved, though its last page is still open: a quit from
    /// here must not leave the phone with an unfinished measurement.
    pub fn forget_link(&self) -> Result<(), SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        let Some(survey) = slot.as_mut().filter(|survey| survey.persist_links) else {
            return Ok(());
        };
        if let Some(draft_id) = &survey.link.draft_id {
            survey_link::remove_for_draft(&self.data_dir, draft_id)?;
        }
        survey.persist_links = false;
        Ok(())
    }

    /// Stop the active survey, if any.
    pub fn stop(&self, reason: SurveyEndReason) -> Result<Option<SurveySnapshot>, SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        let Some(mut survey) = slot.take() else {
            return Ok(None);
        };
        survey.cancel_pending(SurveyError::NotActive);
        survey.completed = true;
        let snapshot = survey.snapshot();
        if let Some(sink) = &survey.event_sink {
            sink(SurveyEvent::SurveyEnded {
                survey_id: survey.survey_id.clone(),
                reason,
            });
        }
        Ok(Some(snapshot))
    }

    /// Current snapshot, if a survey is active.
    pub fn snapshot(&self) -> Option<SurveySnapshot> {
        self.current
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(ActiveSurvey::snapshot))
    }

    /// Whether a survey is active.
    pub fn is_active(&self) -> bool {
        self.current
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }

    /// Reattach a saved survey after a restart. `restored` are the recordings
    /// reloaded from the capture store; their positions are not asked again.
    pub fn resume(
        &self,
        link: SurveyLink,
        restored: &[CaptureSummary],
        desktop_pin: &str,
    ) -> Result<SurveySnapshot, SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        if slot.is_some() {
            return Err(SurveyError::ResumeBlocked);
        }
        link.check_resumable(survey_link::now_ms(), desktop_pin)?;
        let event_sink = self.event_sink.lock().ok().and_then(|slot| slot.clone());
        let playback_sink = self.playback_sink.lock().ok().and_then(|slot| slot.clone());
        let mut survey = ActiveSurvey::new(
            self.data_dir.clone(),
            link.name.clone(),
            link.point_count,
            link.sweep.clone(),
            event_sink,
            playback_sink,
        )?;
        survey.capture_sink = self.capture_sink.lock().ok().and_then(|slot| slot.clone());
        survey.survey_id = link.survey_id.clone();
        survey.started_at_ms = link.created_at_ms;
        survey.link = link;
        survey.persist_links = true;
        survey.resumed = true;
        survey.restore_positions(restored);
        survey.persist_link()?;
        let snapshot = survey.snapshot();
        *slot = Some(survey);
        Ok(snapshot)
    }

    /// Resume hint for `auth_ok`: the live survey this phone may join, or else
    /// a saved, unexpired survey it was paired to (inactive until resumed).
    pub fn resume_hint(&self, device_id: &str) -> Option<SurveyResume> {
        if let Ok(slot) = self.current.lock() {
            if let Some(survey) = slot.as_ref() {
                return survey.resume_hint(device_id);
            }
        }
        let link = survey_link::find_for_device(&self.data_dir, device_id, survey_link::now_ms())?;
        let hint = SurveyResume {
            survey_id: link.survey_id.clone(),
            point_index: next_point_index(link.point_count, &link.captured_point_ids),
            point_count: link.point_count as u32,
            captured_point_ids: link.captured_point_ids.clone(),
            active: false,
        };
        Some(hint)
    }
}
