use super::{PhoneCommand, RemoteServer, ServerError};
use crate::store::{format_unix_ms, now_unix_ms};
use nf_remote_proto::{
    CaptureRequest, Message, MessageBody, MicStreamRequest, PositionUpdate, RemoteView,
    SampleEncoding, StreamPurpose, SurveyEndReason,
};
use std::sync::atomic::Ordering;

impl RemoteServer {
    /// Send a fresh `state` to every authenticated phone. The desktop calls
    /// this after a change that did not come from a phone command.
    pub fn publish_state(&self) {
        // Number first, read second: the highest number then never carries an
        // older snapshot, whichever of two publishers finishes first.
        let seq = self.next_seq();
        let mut state = self.inner.backend.state();
        state.seq = seq;
        if state.updated_at.is_none() {
            state.updated_at = Some(format_unix_ms(now_unix_ms()));
        }
        let _ = self.inner.state_tx.send(state);
    }

    /// Ask the phone that joined last to stream its mic (protocol v1.3).
    /// Returns the stream number. The backend later hears `mic_stream_started`
    /// or `mic_stream_ended` (for example `unsupported` when the phone did not
    /// offer `mic_stream`, or `no_answer`).
    pub fn request_mic_stream(
        &self,
        survey_id: &str,
        purpose: StreamPurpose,
        frame_samples: u32,
        max_seconds: u32,
    ) -> Result<u32, ServerError> {
        let Some(phone) = self.microphone() else {
            return Err(ServerError::MicStream(
                "no phone has joined a survey".to_string(),
            ));
        };
        let mut current_stream_no = self.inner.next_stream_no.load(Ordering::SeqCst);
        let stream_no = loop {
            let next = current_stream_no % 65_535 + 1;
            match self.inner.next_stream_no.compare_exchange(
                current_stream_no,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break next,
                Err(actual) => current_stream_no = actual,
            }
        };
        let request = Message::new(
            "s-check",
            MessageBody::MicStreamRequest(MicStreamRequest {
                survey_id: survey_id.to_string(),
                stream_no,
                purpose,
                sample_rate_hz: nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ,
                encoding: SampleEncoding::F32le,
                frame_samples,
                max_seconds,
            }),
        );
        request
            .validate()
            .map_err(|error| ServerError::MicStream(error.to_string()))?;
        let start = PhoneCommand::Start {
            survey_id: survey_id.to_string(),
            stream_no,
            purpose,
            frame_samples,
            max_seconds,
        };
        let _ = self.inner.stream_tx.send((Some(phone), start));
        Ok(stream_no)
    }

    /// End `survey_id` on every joined phone: send each one `survey_ended`
    /// with `reason`, clear its joined state and stream, clear the published
    /// view and live position, and stop advertising a survey once they leave.
    pub fn end_survey(&self, survey_id: &str, reason: SurveyEndReason) {
        if self
            .inner
            .remote_view_tx
            .borrow()
            .as_ref()
            .is_some_and(|view| view.survey_id == survey_id)
        {
            self.clear_remote_view();
        }
        if self
            .inner
            .position_tx
            .borrow()
            .as_ref()
            .is_some_and(|position| position.survey_id == survey_id)
        {
            self.clear_position();
        }
        let end = PhoneCommand::EndSurvey {
            survey_id: survey_id.to_string(),
            reason,
        };
        let _ = self.inner.stream_tx.send((None, end));
        if self.joined_phones() == 0 {
            self.update_advertisement(self.inner.pairing.is_armed(), false);
        }
    }

    /// Stop a mic stream the desktop asked for. The backend hears
    /// `mic_stream_ended` with reason `stopped`.
    pub fn stop_mic_stream(&self, survey_id: &str, stream_no: u32) {
        let stop = PhoneCommand::Stop {
            survey_id: survey_id.to_string(),
            stream_no,
        };
        let _ = self.inner.stream_tx.send((None, stop));
    }

    /// Ask the phone that joined last to record one capture. Its upload is
    /// the only one that counts until the next request.
    ///
    /// The desktop leads the survey: a phone never gets a `capture_request`
    /// it did not ask for. A phone gets it with or without `remote_actions`,
    /// so an older phone can still tap to record.
    pub fn request_capture(&self, request: CaptureRequest) -> Result<(), ServerError> {
        Message::new("s-check", MessageBody::CaptureRequest(request.clone()))
            .validate()
            .map_err(|error| ServerError::Capture(error.to_string()))?;
        let Some(phone) = self.ask_for_capture() else {
            return Err(ServerError::Capture(
                "no phone has joined the survey".to_string(),
            ));
        };
        self.inner
            .stream_tx
            .send((Some(phone), PhoneCommand::Capture(request)))
            .map(|_| ())
            .map_err(|_| ServerError::Capture("no phone is connected".to_string()))
    }

    /// Tell the phone that records that the desktop no longer wants `point_id`
    /// (`error` with `capture_rejected`, §7.2).
    pub fn cancel_capture(&self, survey_id: &str, point_id: &str) {
        let Some(phone) = self.capturing() else {
            return;
        };
        let cancel = PhoneCommand::CancelCapture {
            survey_id: survey_id.to_string(),
            point_id: point_id.to_string(),
        };
        let _ = self.inner.stream_tx.send((Some(phone), cancel));
    }

    /// Show `view` on the phone joined to its survey (protocol v1.3). Only
    /// phones that offered `remote_actions` see it, at most 4 views a second;
    /// a newer view replaces one not yet sent. For the same survey the
    /// revision must increase.
    pub fn publish_remote_view(&self, view: RemoteView) -> Result<(), ServerError> {
        Message::new("s-check", MessageBody::RemoteView(view.clone()))
            .validate()
            .map_err(|error| ServerError::RemoteView(error.to_string()))?;
        let stale = self
            .inner
            .remote_view_tx
            .borrow()
            .as_ref()
            .is_some_and(|current| {
                current.survey_id == view.survey_id && view.revision <= current.revision
            });
        if stale {
            return Err(ServerError::RemoteView(
                "revision must increase".to_string(),
            ));
        }
        self.inner.remote_view_tx.send_replace(Some(view));
        Ok(())
    }

    /// Stop showing a remote view, for example when the survey ends.
    pub fn clear_remote_view(&self) {
        self.inner.remote_view_tx.send_replace(None);
    }

    /// Send the live locating dot to the phone joined to its survey (protocol
    /// v1.3). Only phones that offered `mic_stream` see it, at most 10 a
    /// second; a newer position replaces one not yet sent. Positions guide
    /// the user only.
    pub fn publish_position(&self, update: PositionUpdate) -> Result<(), ServerError> {
        Message::new("s-check", MessageBody::PositionUpdate(update.clone()))
            .validate()
            .map_err(|error| ServerError::Position(error.to_string()))?;
        self.inner.position_tx.send_replace(Some(update));
        Ok(())
    }

    /// Stop sending live positions, for example when tracking stops. Nothing
    /// is sent to the phone for a clear.
    pub fn clear_position(&self) {
        self.inner.position_tx.send_replace(None);
    }
}
