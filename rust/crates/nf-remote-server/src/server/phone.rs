use super::{
    ConnectionState, HandleOutcome, OpenStream, PhoneCommand, RemoteServer,
    MIC_STREAM_ANSWER_TIMEOUT, MIC_STREAM_GAP_TIMEOUT,
};
use crate::backend::BackendError;
use nf_remote_proto::{
    Capability, ErrorCode, MessageBody, MicStreamRequest, MicStreamStop, PositionUpdate,
    RemoteAction, RemoteView, SampleEncoding, SurveyEnded,
};
use serde_json::json;
use std::sync::PoisonError;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;

/// How long the desktop takes no repeat of an action on the same revision. Not
/// for good: one that changes nothing there brings no new revision.
const REPEAT_PAUSE: Duration = Duration::from_secs(1);

impl RemoteServer {
    pub(crate) async fn handle_phone_command(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        view_rx: &watch::Receiver<Option<RemoteView>>,
        command: PhoneCommand,
    ) -> Result<(), ()> {
        match command {
            PhoneCommand::Capture(request) => {
                let Some(joined) = connection
                    .joined
                    .as_mut()
                    .filter(|joined| joined.status.survey_id == request.survey_id)
                else {
                    return Ok(());
                };
                // Upload checks follow the request this phone was given.
                joined.max_chunk_bytes = request.max_chunk_bytes;
                joined.duration_ms = request.duration_ms;
                // The phone sees the desktop's current step before the request,
                // so it knows the desktop leads this capture.
                if view_rx.has_changed().unwrap_or(false) {
                    connection.view_pending = true;
                }
                self.send_pending_view(websocket, connection, view_rx)
                    .await?;
                self.send_message(websocket, MessageBody::CaptureRequest(request))
                    .await
            }
            PhoneCommand::CancelCapture {
                survey_id,
                point_id,
            } => {
                let joined = connection
                    .joined_status()
                    .is_some_and(|status| status.survey_id == survey_id);
                if !joined {
                    return Ok(());
                }
                self.send_error(
                    websocket,
                    None,
                    ErrorCode::CaptureRejected,
                    "The desktop cancelled this capture.",
                    true,
                    Some(json!({ "surveyId": survey_id, "pointId": point_id })),
                )
                .await
            }
            PhoneCommand::Start {
                survey_id,
                stream_no,
                purpose,
                frame_samples,
                max_seconds,
            } => {
                let joined = connection
                    .joined_status()
                    .is_some_and(|status| status.survey_id == survey_id);
                if !joined {
                    return Ok(());
                }
                if !connection
                    .client_capabilities
                    .contains(&Capability::MicStream)
                {
                    self.inner
                        .backend
                        .mic_stream_ended(&survey_id, stream_no, "unsupported");
                    return Ok(());
                }
                if connection.stream.is_some() {
                    // One open stream per connection (protocol v1.3 §5).
                    self.inner
                        .backend
                        .mic_stream_ended(&survey_id, stream_no, "refused");
                    return Ok(());
                }
                let request_id = self.next_message_id();
                connection.last_stream = Some((stream_no, request_id.clone()));
                connection.stream = Some(OpenStream {
                    survey_id: survey_id.clone(),
                    stream_no,
                    request_id: request_id.clone(),
                    accepted: false,
                    requested_at: Instant::now(),
                    next_sample: 0,
                    max_samples: u64::from(max_seconds)
                        * u64::from(nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ),
                    last_frame: Instant::now(),
                });
                self.send_message_as(
                    websocket,
                    request_id,
                    MessageBody::MicStreamRequest(MicStreamRequest {
                        survey_id,
                        stream_no,
                        purpose,
                        sample_rate_hz: nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ,
                        encoding: SampleEncoding::F32le,
                        frame_samples,
                        max_seconds,
                    }),
                )
                .await
            }
            PhoneCommand::Stop {
                survey_id,
                stream_no,
            } => {
                let matches = connection.stream.as_ref().is_some_and(|stream| {
                    stream.survey_id == survey_id && stream.stream_no == stream_no
                });
                if !matches {
                    return Ok(());
                }
                connection.stream = None;
                self.inner
                    .backend
                    .mic_stream_ended(&survey_id, stream_no, "stopped");
                self.send_message(
                    websocket,
                    MessageBody::MicStreamStop(MicStreamStop {
                        survey_id,
                        stream_no,
                        reason: Some("stopped".to_string()),
                    }),
                )
                .await
            }
            PhoneCommand::EndSurvey { survey_id, reason } => {
                let joined = connection
                    .joined_status()
                    .is_some_and(|status| status.survey_id == survey_id);
                if !joined {
                    return Ok(());
                }
                self.send_message(
                    websocket,
                    MessageBody::SurveyEnded(SurveyEnded { survey_id, reason }),
                )
                .await?;
                self.leave_joined_survey(connection, "ended");
                self.publish_state();
                Ok(())
            }
        }
    }

    pub(crate) async fn check_stream_timeout(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
    ) -> Result<(), ()> {
        let Some(stream) = connection.stream.as_ref() else {
            return Ok(());
        };
        let (since, limit, reason) = if stream.accepted {
            (stream.last_frame, MIC_STREAM_GAP_TIMEOUT, "timeout")
        } else {
            (stream.requested_at, MIC_STREAM_ANSWER_TIMEOUT, "no_answer")
        };
        if since.elapsed() <= limit {
            return Ok(());
        }
        let stream = connection.stream.take().ok_or(())?;
        self.inner
            .backend
            .mic_stream_ended(&stream.survey_id, stream.stream_no, reason);
        // Also after no answer: a phone still showing its microphone prompt
        // would otherwise start a stream nobody listens to.
        self.send_message(
            websocket,
            MessageBody::MicStreamStop(MicStreamStop {
                survey_id: stream.survey_id,
                stream_no: stream.stream_no,
                reason: Some(reason.to_string()),
            }),
        )
        .await
    }

    /// Send the latest remote view if one is waiting and this phone may see it.
    pub(crate) async fn send_pending_view(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        view_rx: &watch::Receiver<Option<RemoteView>>,
    ) -> Result<(), ()> {
        if !connection.view_pending {
            return Ok(());
        }
        connection.view_pending = false;
        let Some(status) = connection.joined_status() else {
            return Ok(());
        };
        if !connection
            .client_capabilities
            .contains(&Capability::RemoteActions)
        {
            return Ok(());
        }
        let view = view_rx.borrow().clone();
        match view {
            Some(view) if view.survey_id == status.survey_id => {
                self.send_message(websocket, MessageBody::RemoteView(view))
                    .await
            }
            _ => Ok(()),
        }
    }

    /// Send the latest live position if one is waiting and this phone may see
    /// it. A position is only useful live, so a phone that is not eligible
    /// simply drops the pending flag.
    pub(crate) async fn send_pending_position(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        position_rx: &watch::Receiver<Option<PositionUpdate>>,
    ) -> Result<(), ()> {
        if !connection.position_pending {
            return Ok(());
        }
        connection.position_pending = false;
        if !connection.authenticated() {
            return Ok(());
        }
        let Some(status) = connection.joined_status() else {
            return Ok(());
        };
        if !connection
            .client_capabilities
            .contains(&Capability::MicStream)
        {
            return Ok(());
        }
        let position = position_rx.borrow().clone();
        match position {
            Some(update) if update.survey_id == status.survey_id => {
                self.send_message(websocket, MessageBody::PositionUpdate(update))
                    .await
            }
            _ => Ok(()),
        }
    }

    /// A `remote_action` from the phone: check it against the current view,
    /// then hand it to the backend.
    pub(crate) async fn handle_remote_action(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        id: &str,
        request_type: &str,
        action: RemoteAction,
    ) -> HandleOutcome {
        let joined = connection
            .joined_status()
            .is_some_and(|status| status.survey_id == action.survey_id);
        let capable = connection
            .client_capabilities
            .contains(&Capability::RemoteActions);
        let current = self.inner.remote_view_tx.borrow().clone();
        let result = if !joined || !capable {
            Err(BackendError::not_available(
                "Remote actions need a joined survey and the remote_actions capability.",
            ))
        } else {
            match current.filter(|view| view.survey_id == action.survey_id) {
                None => Err(BackendError::not_available(
                    "The desktop is not showing a survey step.",
                )),
                Some(view) if action.revision < view.revision => Err(BackendError::new(
                    ErrorCode::StaleView,
                    "The desktop has moved to a newer step.",
                    true,
                )),
                Some(view) if action.revision > view.revision => Err(BackendError::new(
                    ErrorCode::InvalidArgument,
                    "That revision has not been sent.",
                    false,
                )),
                Some(view) if !view.actions.contains(&action.action) => Err(
                    BackendError::not_available("That action is not available on this step."),
                ),
                Some(_) => self.run_action(&action),
            }
        };
        if result
            .as_ref()
            .is_err_and(|error| error.code == ErrorCode::StaleView)
        {
            // Redraw the phone from the current view.
            connection.view_pending = true;
        }
        self.apply(websocket, connection, id, request_type, result)
            .await
    }

    /// Hand the action to the desktop, but not the second half of a double tap:
    /// it was meant for a step that the first tap is about to change.
    fn run_action(&self, action: &RemoteAction) -> Result<(), BackendError> {
        let mut last = self
            .inner
            .last_action
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let used = last
            .as_ref()
            .is_some_and(|(done, at)| done == action && at.elapsed() < REPEAT_PAUSE);
        if used {
            return Err(BackendError::new(
                ErrorCode::StaleView,
                "The desktop already took this action on this step.",
                true,
            ));
        }
        self.inner.backend.remote_action(
            &action.survey_id,
            action.action,
            action.value.as_ref(),
        )?;
        *last = Some((action.clone(), Instant::now()));
        Ok(())
    }

    /// The phone's `ack` or `error` reply to a pending `mic_stream_request`.
    pub(crate) fn handle_stream_answer(
        &self,
        connection: &mut ConnectionState,
        body: &MessageBody,
    ) -> Option<HandleOutcome> {
        let Some(stream) = connection.stream.as_mut().filter(|stream| !stream.accepted) else {
            // The answer crossed a stop or came after the wait ended.
            let reply_to = match body {
                MessageBody::Ack(ack) => Some(&ack.reply_to),
                MessageBody::Error(error) => error.reply_to.as_ref(),
                _ => None,
            }?;
            let (_, request_id) = connection.last_stream.as_ref()?;
            return (reply_to == request_id).then_some(HandleOutcome::Continue);
        };
        match body {
            MessageBody::Ack(ack) if ack.reply_to == stream.request_id => {
                stream.accepted = true;
                stream.last_frame = Instant::now();
                self.inner
                    .backend
                    .mic_stream_started(&stream.survey_id, stream.stream_no);
                Some(HandleOutcome::Continue)
            }
            MessageBody::Error(error)
                if error.reply_to.as_deref() == Some(stream.request_id.as_str()) =>
            {
                let reason = if error.code == ErrorCode::PermissionDenied {
                    "permission_denied"
                } else {
                    "refused"
                };
                let stream = connection.stream.take()?;
                self.inner
                    .backend
                    .mic_stream_ended(&stream.survey_id, stream.stream_no, reason);
                Some(HandleOutcome::Continue)
            }
            _ => None,
        }
    }
}
