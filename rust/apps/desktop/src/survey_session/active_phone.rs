//! Phone join, capture requests and resume for the active survey.

#[allow(clippy::wildcard_imports)]
use super::*;

impl ActiveSurvey {
    /// Ask the joined phone for one capture. Returns the wire request and
    /// where its outcome arrives. One request at a time.
    pub fn request(
        &mut self,
        ask: CaptureAsk,
    ) -> Result<(CaptureRequest, CaptureReply), SurveyError> {
        if self.completed {
            return Err(SurveyError::NotActive);
        }
        if self.pending.is_some() {
            return Err(SurveyError::CaptureBusy);
        }
        let sweep = SweepSettings {
            output_route: Some(ask.output_route.clone()),
            ..self.sweep.clone()
        };
        sweep.validate()?;
        let request_id = format!(
            "{}.{}.{}",
            ask.point_id,
            ask.channel.as_str(),
            self.next_request
        );
        let request = CaptureRequest {
            survey_id: self.survey_id.clone(),
            point_id: request_id.clone(),
            duration_ms: sweep.capture_duration_ms(),
            sample_rate_hz: sweep.sample_rate_hz,
            channels: 1,
            encoding: SampleEncoding::F32le,
            max_chunk_bytes: CAPTURE_MAX_CHUNK_BYTES,
            output_route: sweep.output_route.clone(),
        };
        nf_remote_proto::Message::new(
            "s-check",
            nf_remote_proto::MessageBody::CaptureRequest(request.clone()),
        )
        .validate()
        .map_err(|error| SurveyError::InvalidSweep(error.to_string()))?;
        self.next_request += 1;
        let (reply, outcome) = sync_channel(1);
        self.pending = Some(PendingCapture {
            request_id,
            ask,
            sweep,
            phase: CapturePhase::Ready,
            reply,
            stop: SweepStop::default(),
        });
        Ok((request, outcome))
    }

    /// Stop waiting for the requested capture with `error`, and stop its
    /// sweep if one is playing. Returns the wire point id of the request that
    /// was waiting, if any.
    pub fn cancel_pending(&mut self, error: SurveyError) -> Option<String> {
        let pending = self.pending.take()?;
        pending.stop.stop();
        let request_id = pending.request_id.clone();
        pending.finish(Err(error));
        Some(request_id)
    }

    /// Whether `device_id` may take part in this survey right now.
    fn authorize_phone(&self, device_id: &str) -> Result<(), BackendError> {
        if self.resumed && self.link.expired(survey_link::now_ms()) {
            return Err(BackendError::new(
                ErrorCode::SurveyNotActive,
                LinkError::Expired.to_string(),
                false,
            ));
        }
        if self.resumed
            && !self.link.paired_device_ids.is_empty()
            && !self.link.is_paired_to(device_id)
        {
            return Err(BackendError::permission_denied(
                "This phone is not paired with this measurement. Pair it again on the desktop.",
            ));
        }
        Ok(())
    }

    /// Record that `device_id` joined, then persist the association.
    fn bind_phone(&mut self, device_id: &str) -> Result<(), BackendError> {
        self.link.bind_device(device_id, survey_link::now_ms());
        self.persist_link().map_err(|error| {
            tracing::error!("The phone pairing could not be saved: {error}");
            BackendError::internal("The desktop could not save the phone pairing. Try again.")
        })
    }

    pub(super) fn persist_link(&self) -> io::Result<()> {
        if !self.persist_links {
            return Ok(());
        }
        survey_link::save(&self.data_dir, &self.link)
    }

    /// What `auth_ok` tells a phone about this live survey.
    pub(super) fn resume_hint(&self, device_id: &str) -> Option<SurveyResume> {
        if self.completed || self.authorize_phone(device_id).is_err() {
            return None;
        }
        Some(resume_hint_for(&self.survey_id, &self.points, true))
    }

    /// Rebuild the per-position state from restored recordings. The survey is
    /// complete only when no speaker is missing: a phone cannot join a complete
    /// survey, so it could not record the speaker that is missing.
    pub(super) fn restore_positions(&mut self, restored: &[CaptureSummary]) {
        let has = |id: &str, channel| {
            restored
                .iter()
                .any(|summary| summary.point_id == id && summary.channel == channel)
        };
        let complete = |point: &SurveyPoint| {
            has(&point.id, CaptureChannel::Both)
                || (has(&point.id, CaptureChannel::Left) && has(&point.id, CaptureChannel::Right))
        };
        for point in self.points.iter_mut() {
            match restored.iter().find(|summary| summary.point_id == point.id) {
                Some(summary) => {
                    point.captured = true;
                    point.phase = CapturePhase::Captured;
                    point.capture = Some(capture_record_from_summary(summary, &self.survey_id));
                }
                None => {
                    point.captured = false;
                    point.phase = CapturePhase::Pending;
                    point.capture = None;
                }
            }
        }
        self.current = self
            .points
            .iter()
            .position(|point| !point.captured)
            .or_else(|| self.points.iter().position(|point| !complete(point)))
            .unwrap_or(self.points.len().saturating_sub(1));
        self.completed = self.points.iter().all(complete);
        if !self.completed {
            self.points[self.current].phase = CapturePhase::Ready;
        }
        self.link.captured_point_ids = self
            .points
            .iter()
            .filter(|point| complete(point))
            .map(|point| point.id.clone())
            .collect();
    }

    /// Join this survey as the phone microphone, as the paired phone `device_id`.
    pub fn join(
        &mut self,
        device_id: &str,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        let result = self.try_join(device_id, survey_id, role);
        self.join_rejection = result.as_ref().err().map(|error| error.message.clone());
        result
    }

    fn try_join(
        &mut self,
        device_id: &str,
        survey_id: Option<&str>,
        _role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        if self.completed {
            return Err(BackendError::survey_not_active());
        }
        if let Some(requested) = survey_id {
            if requested != self.survey_id {
                return Err(BackendError::survey_not_active());
            }
        }
        self.authorize_phone(device_id)?;
        self.bind_phone(device_id)?;
        let first_join = !self.phone_joined;
        self.phone_joined = true;
        if first_join {
            if let Some(sink) = &self.event_sink {
                sink(SurveyEvent::PhoneJoined {
                    survey_id: self.survey_id.clone(),
                    point_index: self.status().point_index,
                    point_count: self.points.len() as u32,
                });
            }
        }
        // The desktop leads: joining never starts a capture.
        Ok(SurveySession {
            status: self.status(),
            guidance: self.guidance(),
            capture_request: None,
        })
    }
}
