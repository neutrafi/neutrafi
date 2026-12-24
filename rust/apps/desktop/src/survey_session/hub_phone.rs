//! Hub entry points the phone link calls: join, capture and completion.

#[allow(clippy::wildcard_imports)]
use super::*;

impl SurveyHub {
    /// Join the active survey as the paired phone `device_id`.
    pub fn join(
        &self,
        device_id: &str,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        let mut slot = self
            .current
            .lock()
            .map_err(|_| BackendError::internal("The room survey state is unavailable."))?;
        let survey = slot.as_mut().ok_or_else(BackendError::survey_not_active)?;
        survey.join(device_id, survey_id, role)
    }

    /// Ask the joined phone for one capture; see [`ActiveSurvey::request`].
    pub fn request_capture(
        &self,
        ask: CaptureAsk,
    ) -> Result<(CaptureRequest, CaptureReply), SurveyError> {
        let mut slot = self.current.lock().map_err(|_| SurveyError::Locked)?;
        slot.as_mut().ok_or(SurveyError::NotActive)?.request(ask)
    }

    /// Stop waiting for the requested capture with `error`. Returns the survey
    /// and wire point id of the request that was waiting, if any.
    pub fn cancel_capture(&self, error: SurveyError) -> Option<(String, String)> {
        let mut slot = self.current.lock().ok()?;
        let survey = slot.as_mut()?;
        let point_id = survey.cancel_pending(error)?;
        Some((survey.survey_id.clone(), point_id))
    }

    /// The last joined phone left `survey_id`: its requested capture cannot arrive.
    pub fn phone_left(&self, survey_id: &str) {
        if let Ok(mut slot) = self.current.lock() {
            if let Some(survey) = slot.as_mut().filter(|survey| survey.survey_id == survey_id) {
                survey.cancel_pending(SurveyError::PhoneLeft);
            }
        }
    }

    /// Phone is recording: start the sweep worker for the requested capture.
    ///
    /// The worker runs on its own thread because a sweep is seconds long and
    /// this call comes from the Tokio connection task.
    pub fn capture_ready(
        self: &Arc<Self>,
        survey_id: &str,
        point_id: &str,
    ) -> Result<(), BackendError> {
        let (started, playback_sink) = {
            let mut slot = self
                .current
                .lock()
                .map_err(|_| BackendError::internal("The room survey state is unavailable."))?;
            let survey = slot.as_mut().ok_or_else(BackendError::survey_not_active)?;
            (
                survey.capture_ready(survey_id, point_id)?,
                survey.playback_sink.clone(),
            )
        };
        let Some((sweep, keep_live_processing, stop)) = started else {
            return Ok(());
        };
        let hub = Arc::clone(self);
        let point_id = point_id.to_string();
        let finish = move |result: Result<PlaybackReport, String>| {
            if let Ok(mut slot) = hub.current.lock() {
                if let Some(survey) = slot.as_mut() {
                    survey.playback_finished(&point_id, result);
                }
            }
        };
        let Some(sink) = playback_sink else {
            // No output configured (tests or a non-macOS build): move straight
            // to uploading so the ingest path can still be exercised.
            finish(Ok(PlaybackReport {
                start_host_time_ns: None,
                started_at_ms: unix_ms(),
                duration_ms: sweep.capture_duration_ms(),
            }));
            return Ok(());
        };
        let sweeping = Arc::clone(&self.sweeping);
        std::thread::Builder::new()
            .name("nf-survey-sweep".to_string())
            .spawn(move || {
                let _one_at_a_time = sweeping.lock().unwrap_or_else(|poison| poison.into_inner());
                let result = if stop.is_stopped() {
                    Err("The desktop cancelled this capture.".to_string())
                } else {
                    sink(sweep, keep_live_processing, stop)
                };
                finish(result)
            })
            .map_err(|error| {
                BackendError::internal(format!("cannot start sweep playback: {error}"))
            })?;
        Ok(())
    }

    /// Accept a complete capture.
    pub fn capture_complete(&self, capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        let lock = || {
            self.current
                .lock()
                .map_err(|_| BackendError::internal("The room survey state is unavailable."))
        };
        let sweep = lock()?
            .as_ref()
            .ok_or_else(BackendError::survey_not_active)?
            .sweep_for(&capture)?;
        // Without the lock: the window asks for the survey all the time.
        let measured = measure(&sweep, &capture);
        lock()?
            .as_mut()
            .ok_or_else(BackendError::survey_not_active)?
            .capture_measured(&capture, measured)
    }
}
