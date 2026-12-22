use super::{
    close_frame, is_client_body, is_known_type, new_token, session_capabilities, valid_message_id,
    ConnectionState, HandleOutcome, RemoteServer, ServerError, SessionToken, MIC_STREAM_LEAD,
};
use crate::backend::MicStreamChunk;
use crate::pairing::VerifyResult;
use crate::store::{format_unix_ms, now_unix_ms};
use nf_remote_proto::{
    Auth, AuthMethod, AuthOk, Capability, DesktopInfo, ErrorCode, Hello, HelloAck, Message,
    MessageBody, MicFrame, PROTOCOL_VERSION,
};
use serde_json::Value;
use std::net::SocketAddr;
use std::time::Instant;
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;

impl RemoteServer {
    pub(crate) async fn handle_text(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        peer: SocketAddr,
        raw: &str,
    ) -> HandleOutcome {
        let message = match Message::parse_json(raw) {
            Ok(message) => message,
            Err(error) => return self.handle_parse_error(websocket, raw, error).await,
        };

        if let Some(outcome) = self.handle_stream_answer(connection, &message.body) {
            return outcome;
        }

        if !is_client_body(&message.body) {
            let _ = self
                .send_error(
                    websocket,
                    Some(&message.id),
                    ErrorCode::InvalidArgument,
                    "That message type is sent by the desktop, not the phone.",
                    false,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        }

        match message.body {
            MessageBody::Hello(hello) => {
                self.handle_hello(websocket, connection, peer, message.id, hello)
                    .await
            }
            MessageBody::Auth(auth) => {
                self.handle_auth(websocket, connection, peer, message.id, auth)
                    .await
            }
            body => {
                let Some(device_id) = connection.device_id().map(str::to_string) else {
                    let _ = self
                        .send_error(
                            websocket,
                            Some(&message.id),
                            ErrorCode::NotAuthenticated,
                            "Pair with the desktop before sending commands.",
                            false,
                            None,
                        )
                        .await;
                    return HandleOutcome::Continue;
                };
                if self.device_revoked(connection) {
                    let _ = self
                        .send_error(
                            websocket,
                            Some(&message.id),
                            ErrorCode::PairingInvalid,
                            "This phone was removed from the desktop. Pair it again.",
                            false,
                            None,
                        )
                        .await;
                    return HandleOutcome::Close;
                }
                self.handle_command(websocket, connection, &device_id, message.id, body)
                    .await
            }
        }
    }

    /// One binary frame from the phone. Returns a user-safe problem to report.
    pub(crate) fn handle_binary(
        &self,
        connection: &mut ConnectionState,
        bytes: &[u8],
    ) -> Option<&'static str> {
        let Some(stream) = connection.stream.as_mut().filter(|stream| stream.accepted) else {
            let late = MicFrame::decode(bytes).is_ok_and(|frame| {
                connection
                    .last_stream
                    .as_ref()
                    .is_some_and(|(stream_no, _)| *stream_no == frame.stream_no)
            });
            return (!late).then_some("Binary frames need an open mic stream.");
        };
        let Ok(frame) = MicFrame::decode(bytes) else {
            return Some("Malformed mic stream frame.");
        };
        if frame.stream_no != stream.stream_no || frame.first_sample < stream.next_sample {
            // Late frames of a stopped stream, or a frame that goes back in time.
            return None;
        }
        // Audio that cannot exist yet, or that nobody asked for. It does not
        // count as heard, so the gap timeout ends a stream that brings no other.
        let recorded_ms = (stream.requested_at.elapsed() + MIC_STREAM_LEAD).as_millis() as u64;
        let possible = recorded_ms * u64::from(nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ) / 1_000;
        if frame.next_first_sample() > stream.max_samples.min(possible) {
            return None;
        }
        let gap_samples = frame.first_sample - stream.next_sample;
        stream.next_sample = frame.next_first_sample();
        stream.last_frame = Instant::now();
        let final_frame = frame.final_frame;
        self.inner.backend.mic_stream_chunk(MicStreamChunk {
            survey_id: stream.survey_id.clone(),
            stream_no: stream.stream_no,
            first_sample: frame.first_sample,
            gap_samples,
            samples: frame.samples,
            final_frame,
        });
        if final_frame {
            let stream = connection.stream.take()?;
            // The phone ended it, so nothing of it can still be on its way.
            connection.last_stream = None;
            self.inner
                .backend
                .mic_stream_ended(&stream.survey_id, stream.stream_no, "final");
        }
        None
    }

    async fn handle_parse_error(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        raw: &str,
        error: nf_remote_proto::ProtocolError,
    ) -> HandleOutcome {
        let value: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| valid_message_id(id));
        let version = value.get("version").and_then(Value::as_u64);
        if let Some(version) = version {
            if version != u64::from(PROTOCOL_VERSION) {
                let _ = self
                    .send_error(
                        websocket,
                        id,
                        ErrorCode::UnsupportedVersion,
                        "Neutrafi Remote supports protocol version 1.",
                        false,
                        None,
                    )
                    .await;
                self.close_socket(
                    websocket,
                    Some(close_frame(1002, "unsupported protocol version")),
                )
                .await;
                return HandleOutcome::Close;
            }
        }
        let known_type = value
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(is_known_type);
        let (code, message) = if known_type {
            (
                ErrorCode::InvalidArgument,
                format!(
                    "Malformed {} payload.",
                    value["type"].as_str().unwrap_or("message")
                ),
            )
        } else if value.get("type").and_then(Value::as_str).is_some() {
            (
                ErrorCode::UnknownMessage,
                "That message type is not supported in protocol v1.".to_string(),
            )
        } else {
            (
                ErrorCode::InvalidArgument,
                format!("Malformed NFRP message: {error}"),
            )
        };
        let _ = self
            .send_error(websocket, id, code, &message, false, None)
            .await;
        HandleOutcome::Continue
    }

    async fn handle_hello(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        peer: SocketAddr,
        id: String,
        hello: Hello,
    ) -> HandleOutcome {
        if connection.authenticated() || connection.hello_seen {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "hello is only valid once, before auth.",
                    false,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        }
        if let Some(retry_after_ms) = self.allow_hello(peer.ip()) {
            let _ = self
                .send_rate_limited(websocket, Some(&id), retry_after_ms)
                .await;
            return HandleOutcome::Continue;
        }
        connection.hello_seen = true;
        connection.client_capabilities = hello.capabilities.clone();
        let ack = HelloAck {
            server_name: self.inner.config.desktop_name.clone(),
            desktop_name: self.inner.config.desktop_name.clone(),
            protocol_version: PROTOCOL_VERSION,
            auth_methods: vec![
                AuthMethod::PairingToken,
                AuthMethod::PairingCode,
                AuthMethod::SessionToken,
            ],
            capabilities: vec![
                Capability::Control,
                Capability::SurveyMic,
                Capability::RemoteActions,
                Capability::MicStream,
                Capability::Motion,
                Capability::SwitchOutput,
                Capability::PhoneLog,
            ],
        };
        if self
            .send_message(websocket, MessageBody::HelloAck(ack))
            .await
            .is_err()
        {
            return HandleOutcome::Close;
        }
        HandleOutcome::Continue
    }

    async fn handle_auth(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        peer: SocketAddr,
        id: String,
        auth: Auth,
    ) -> HandleOutcome {
        if connection.authenticated() {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "This connection is already authenticated.",
                    false,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        }
        if !connection.hello_seen {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::NotAuthenticated,
                    "Send hello before auth.",
                    false,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        }
        if let Some(retry_after_ms) = self.allow_auth(peer.ip()) {
            let _ = self
                .send_rate_limited(websocket, Some(&id), retry_after_ms)
                .await;
            return HandleOutcome::Continue;
        }

        let result = match auth.method {
            AuthMethod::PairingCode => {
                let code = auth.code.as_deref().unwrap_or_default();
                match self.inner.pairing.verify_code(code) {
                    VerifyResult::Accepted => {
                        let Some(token) = new_token() else {
                            return self.send_internal(websocket, Some(&id)).await;
                        };
                        match self
                            .inner
                            .devices
                            .add(auth.device_name.as_deref().unwrap_or("Phone"), &token)
                        {
                            Ok(device) => {
                                self.update_advertisement(false, self.survey_active());
                                Ok((device.id, Some(token)))
                            }
                            Err(error) => Err(ServerError::from(error)),
                        }
                    }
                    VerifyResult::Expired => {
                        self.pairing_closed();
                        Err(ServerError::Auth(
                            ErrorCode::PairingExpired,
                            "The pairing code expired. Regenerate it on the desktop.",
                        ))
                    }
                    VerifyResult::Missing => Err(ServerError::Auth(
                        ErrorCode::PairingExpired,
                        "The pairing code expired. Regenerate it on the desktop.",
                    )),
                    VerifyResult::Burned => {
                        self.pairing_closed();
                        Err(ServerError::Auth(
                            ErrorCode::PairingInvalid,
                            "That pairing code is not valid. Regenerate it on the desktop.",
                        ))
                    }
                    VerifyResult::Invalid => Err(ServerError::Auth(
                        ErrorCode::PairingInvalid,
                        "That pairing code is not valid. Regenerate it on the desktop.",
                    )),
                }
            }
            AuthMethod::PairingToken => {
                let token = auth.token.as_deref().unwrap_or_default();
                match self.inner.devices.find_by_token(token) {
                    Ok(Some(device)) => Ok((device.id, None)),
                    Ok(None) => {
                        // The QR token is not stored as a device token. It is
                        // a one-time first-pairing credential; accepting it
                        // also mints the long-lived token returned once.
                        match self.inner.pairing.verify_token(token) {
                            VerifyResult::Accepted => {
                                let Some(pairing_token) = new_token() else {
                                    return self.send_internal(websocket, Some(&id)).await;
                                };
                                match self.inner.devices.add(
                                    auth.device_name.as_deref().unwrap_or("Phone"),
                                    &pairing_token,
                                ) {
                                    Ok(device) => {
                                        self.update_advertisement(false, self.survey_active());
                                        Ok((device.id, Some(pairing_token)))
                                    }
                                    Err(error) => Err(ServerError::from(error)),
                                }
                            }
                            VerifyResult::Missing => Err(ServerError::Auth(
                                ErrorCode::PairingInvalid,
                                "That pairing token is not valid. Pair this phone again on the desktop.",
                            )),
                            VerifyResult::Expired => {
                                self.pairing_closed();
                                Err(ServerError::Auth(
                                    ErrorCode::PairingExpired,
                                    "The QR code expired. Generate a new one on the desktop.",
                                ))
                            }
                            VerifyResult::Burned => {
                                self.pairing_closed();
                                Err(ServerError::Auth(
                                    ErrorCode::PairingInvalid,
                                    "That QR token is not valid. Generate a new one on the desktop.",
                                ))
                            }
                            VerifyResult::Invalid => Err(ServerError::Auth(
                                ErrorCode::PairingInvalid,
                                "That QR token is not valid. Generate a new one on the desktop.",
                            )),
                        }
                    }
                    Err(error) => Err(ServerError::from(error)),
                }
            }
            AuthMethod::SessionToken => {
                let token = auth.token.as_deref().unwrap_or_default();
                match self.take_session(token) {
                    Some(device_id) => {
                        if self.inner.devices.contains(&device_id).unwrap_or(false) {
                            Ok((device_id, None))
                        } else {
                            Err(ServerError::Auth(
                                ErrorCode::PairingInvalid,
                                "This phone was removed from the desktop. Pair it again.",
                            ))
                        }
                    }
                    None => Err(ServerError::Auth(
                        ErrorCode::NotAuthenticated,
                        "The session token expired. Re-authenticate with the pairing token.",
                    )),
                }
            }
        };

        let (device_id, pairing_token) = match result {
            Ok(value) => value,
            Err(ServerError::Auth(code, message)) => {
                let _ = self
                    .send_error(websocket, Some(&id), code, message, false, None)
                    .await;
                return HandleOutcome::Continue;
            }
            Err(_) => {
                let _ = self
                    .send_error(
                        websocket,
                        Some(&id),
                        ErrorCode::Internal,
                        "The desktop could not complete pairing.",
                        true,
                        None,
                    )
                    .await;
                return HandleOutcome::Continue;
            }
        };

        self.forget_attempts(peer.ip());
        let _ = self.inner.devices.touch(&device_id);
        let Some(session_token) = new_token() else {
            return self.send_internal(websocket, Some(&id)).await;
        };
        let lifetime = self.inner.config.session_lifetime;
        if let Ok(mut sessions) = self.inner.sessions.lock() {
            let now = Instant::now();
            sessions.retain(|_, session| session.expires_at > now);
            sessions.insert(
                session_token.clone(),
                SessionToken {
                    device_id: device_id.clone(),
                    expires_at: now + lifetime,
                },
            );
        }
        connection.authenticate(&device_id, &self.inner.live);

        let resume = self.inner.backend.resume_hint(&device_id);
        let auth_ok = AuthOk {
            session_token,
            pairing_token,
            expires_in_sec: lifetime.as_secs().min(86_400) as u32,
            desktop: DesktopInfo {
                name: self.inner.config.desktop_name.clone(),
                app_version: self.inner.config.app_version.clone(),
            },
            capabilities: session_capabilities(&connection.client_capabilities),
            resume,
        };
        if self
            .send_message(websocket, MessageBody::AuthOk(auth_ok))
            .await
            .is_err()
        {
            return HandleOutcome::Close;
        }
        let seq = self.next_seq();
        let mut state = self.inner.backend.state();
        state.seq = seq;
        state.survey = self.survey_for(connection);
        if state.updated_at.is_none() {
            state.updated_at = Some(format_unix_ms(now_unix_ms()));
        }
        let _ = self
            .send_message(websocket, MessageBody::State(state))
            .await;
        HandleOutcome::Continue
    }
}
