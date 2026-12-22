use super::{ConnectionState, HandleOutcome, RemoteServer};
use crate::backend::BackendError;
use nf_remote_proto::{
    BypassHold, BypassRelease, Capability, ErrorCode, MessageBody, MicStreamStop, MotionState,
    SetCorrection, SetMute, SetVolume, SwitchOutput, SwitchProfile,
};
use std::time::Instant;
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;

impl RemoteServer {
    pub(crate) async fn handle_command(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        device_id: &str,
        id: String,
        body: MessageBody,
    ) -> HandleOutcome {
        let request_type = body.type_name().to_string();
        // Capture chunks have their own budget: a long capture must not use
        // up the one for volume and bypass.
        let is_chunk = matches!(body, MessageBody::CaptureUpload(_));
        if !is_chunk && !connection.control.allow(Instant::now()) {
            let retry_after_ms = connection.control.retry_after_ms();
            let _ = self
                .send_rate_limited(websocket, Some(&id), retry_after_ms)
                .await;
            return HandleOutcome::Continue;
        }

        match body {
            MessageBody::SetVolume(SetVolume { volume }) => {
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.set_volume(volume),
                )
                .await
            }
            MessageBody::SetMute(SetMute { mute }) => {
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.set_mute(mute),
                )
                .await
            }
            MessageBody::SetCorrection(SetCorrection { enabled }) => {
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.set_correction(enabled),
                )
                .await
            }
            MessageBody::BypassHold(BypassHold {}) => {
                let result = self.inner.backend.bypass_hold();
                connection.bypass_held |= result == Ok(true);
                let result = result.map(|_| ());
                self.apply(websocket, connection, &id, &request_type, result)
                    .await
            }
            MessageBody::BypassRelease(BypassRelease {}) => {
                let result = self.inner.backend.bypass_release();
                if result.is_ok() {
                    connection.bypass_held = false;
                }
                self.apply(websocket, connection, &id, &request_type, result)
                    .await
            }
            MessageBody::ForgetDevice(_) => match self.revoke_device(device_id) {
                Ok(_) => {
                    let _ = self.send_ack(websocket, &id, &request_type).await;
                    HandleOutcome::Close
                }
                Err(_) => self.send_internal(websocket, Some(&id)).await,
            },
            MessageBody::SwitchProfile(SwitchProfile { profile_id }) => {
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.switch_profile(&profile_id),
                )
                .await
            }
            MessageBody::SwitchOutput(SwitchOutput { device_id }) => {
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.switch_output(&device_id),
                )
                .await
            }
            MessageBody::PhoneLog(log) => {
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.accept_phone_log(&log.text),
                )
                .await
            }
            MessageBody::SurveyJoin(join) => {
                self.handle_survey_join(websocket, connection, id, join)
                    .await
            }
            MessageBody::SurveyLeave(_) => {
                self.leave_joined_survey(connection, "disconnected");
                if self.send_ack(websocket, &id, &request_type).await.is_err() {
                    return HandleOutcome::Close;
                }
                HandleOutcome::Continue
            }
            MessageBody::CaptureReady(ready) => {
                self.handle_capture_ready(websocket, connection, id, ready)
                    .await
            }
            MessageBody::CaptureUpload(upload) => {
                self.handle_capture_upload(websocket, connection, id, upload)
                    .await
            }
            MessageBody::RemoteAction(action) => {
                self.handle_remote_action(websocket, connection, &id, &request_type, action)
                    .await
            }
            MessageBody::MotionState(MotionState { survey_id, still }) => {
                let joined = connection
                    .joined_status()
                    .is_some_and(|status| status.survey_id == survey_id);
                if joined && connection.client_capabilities.contains(&Capability::Motion) {
                    self.inner.backend.motion_state(&survey_id, still);
                }
                HandleOutcome::Continue
            }
            MessageBody::MicStreamStop(MicStreamStop {
                survey_id,
                stream_no,
                reason,
            }) => {
                let matches = connection.stream.as_ref().is_some_and(|stream| {
                    stream.survey_id == survey_id && stream.stream_no == stream_no
                });
                if matches {
                    connection.stream = None;
                    self.inner.backend.mic_stream_ended(
                        &survey_id,
                        stream_no,
                        reason.as_deref().unwrap_or("stopped_by_phone"),
                    );
                }
                HandleOutcome::Continue
            }
            _ => {
                let _ = self
                    .send_error(
                        websocket,
                        Some(&id),
                        ErrorCode::InvalidArgument,
                        "That message cannot be sent by a phone.",
                        false,
                        None,
                    )
                    .await;
                HandleOutcome::Continue
            }
        }
    }

    pub(crate) async fn apply(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        _connection: &mut ConnectionState,
        id: &str,
        request_type: &str,
        result: Result<(), BackendError>,
    ) -> HandleOutcome {
        match result {
            Ok(()) => {
                if self.send_ack(websocket, id, request_type).await.is_err() {
                    return HandleOutcome::Close;
                }
                self.publish_state();
                HandleOutcome::Continue
            }
            Err(error) => {
                let _ = self
                    .send_error(
                        websocket,
                        Some(id),
                        error.code,
                        &error.message,
                        error.retryable,
                        error.details,
                    )
                    .await;
                HandleOutcome::Continue
            }
        }
    }
}
