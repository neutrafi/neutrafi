use super::{ConnectionState, HandleOutcome, JoinedSurvey, RemoteServer, MAX_CAPTURE_BYTES};
use crate::backend::CapturedPoint;
use crate::store::{constant_time_eq, sha256_hex};
use base64::Engine as _;
use nf_remote_proto::{
    CaptureReady, CaptureUpload, ErrorCode, MessageBody, SurveyJoin, SurveyRole, SurveyStatus,
};
use serde_json::json;
use std::time::Instant;
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;

impl RemoteServer {
    /// The survey this phone joined, or else the live one it may join.
    pub(crate) fn survey_for(&self, connection: &ConnectionState) -> Option<SurveyStatus> {
        connection
            .joined_status()
            .or_else(|| self.inner.backend.open_survey(connection.device_id()?))
    }

    pub(crate) async fn handle_survey_join(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        id: String,
        join: SurveyJoin,
    ) -> HandleOutcome {
        if !connection.survey_join.allow(Instant::now()) {
            let retry_after_ms = connection.survey_join.retry_after_ms();
            let _ = self
                .send_rate_limited(websocket, Some(&id), retry_after_ms)
                .await;
            return HandleOutcome::Continue;
        }
        let Some(device_id) = connection.device_id().map(str::to_string) else {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::NotAuthenticated,
                    "Pair with the desktop before joining a survey.",
                    false,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        };
        let result = self.inner.backend.join_survey(
            &device_id,
            join.survey_id.as_deref(),
            SurveyRole::PhoneMic,
        );
        let session = match result {
            Ok(session) => session,
            Err(error) => {
                let _ = self
                    .send_error(
                        websocket,
                        Some(&id),
                        error.code,
                        &error.message,
                        error.retryable,
                        error.details,
                    )
                    .await;
                return HandleOutcome::Continue;
            }
        };

        connection.joined = Some(JoinedSurvey {
            status: session.status.clone(),
            max_chunk_bytes: session
                .capture_request
                .as_ref()
                .map(|request| request.max_chunk_bytes)
                .unwrap_or(65_536),
            duration_ms: session
                .capture_request
                .as_ref()
                .map(|request| request.duration_ms)
                .unwrap_or(0),
        });
        self.add_joined(connection.no);
        // Show the current remote view, if any, at the next send slot.
        connection.view_pending = true;
        if self.send_ack(websocket, &id, "survey_join").await.is_err() {
            return HandleOutcome::Close;
        }
        if self
            .send_message(websocket, MessageBody::PositionGuidance(session.guidance))
            .await
            .is_err()
        {
            return HandleOutcome::Close;
        }
        if let Some(request) = session.capture_request {
            if self
                .send_message(websocket, MessageBody::CaptureRequest(request))
                .await
                .is_err()
            {
                return HandleOutcome::Close;
            }
        }
        self.publish_state();
        self.update_advertisement(self.inner.pairing.is_armed(), true);
        self.inner.backend.status_changed();
        HandleOutcome::Continue
    }

    pub(crate) async fn handle_capture_ready(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        id: String,
        ready: CaptureReady,
    ) -> HandleOutcome {
        let Some(joined) = connection.joined.as_ref() else {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::SurveyNotActive,
                    "Join a room survey before starting a capture.",
                    true,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        };
        if joined.status.survey_id != ready.survey_id {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "That survey id does not match the joined survey.",
                    false,
                    Some(json!({ "surveyId": ready.survey_id })),
                )
                .await;
            return HandleOutcome::Continue;
        }
        let result = self.check_capturing(connection).and_then(|()| {
            self.inner
                .backend
                .capture_ready(&ready.survey_id, &ready.point_id)
        });
        match result {
            Ok(()) => {
                if self
                    .send_ack(websocket, &id, "capture_ready")
                    .await
                    .is_err()
                {
                    return HandleOutcome::Close;
                }
                HandleOutcome::Continue
            }
            Err(error) => {
                let _ = self
                    .send_error(
                        websocket,
                        Some(&id),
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

    pub(crate) async fn handle_capture_upload(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        id: String,
        upload: CaptureUpload,
    ) -> HandleOutcome {
        if !connection.capture.allow(Instant::now()) {
            let retry_after_ms = connection.capture.retry_after_ms();
            let _ = self
                .send_rate_limited(websocket, Some(&id), retry_after_ms)
                .await;
            return HandleOutcome::Continue;
        }
        let Some(joined) = connection.joined.as_ref() else {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::SurveyNotActive,
                    "Join a room survey before uploading a capture.",
                    true,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        };
        if joined.status.survey_id != upload.survey_id {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "That survey id does not match the joined survey.",
                    false,
                    Some(json!({ "surveyId": upload.survey_id })),
                )
                .await;
            return HandleOutcome::Continue;
        }
        let max_chunk_bytes = joined.max_chunk_bytes as usize;
        let duration_ms = joined.duration_ms;
        if let Err(error) = self.check_capturing(connection) {
            connection.upload = None;
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    error.code,
                    &error.message,
                    error.retryable,
                    error.details,
                )
                .await;
            return HandleOutcome::Continue;
        }

        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&upload.pcm_base64)
        else {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "pcmBase64 is not valid standard base64.",
                    false,
                    Some(json!({ "field": "pcmBase64" })),
                )
                .await;
            return HandleOutcome::Continue;
        };
        let expected = upload.sample_count as usize * 4;
        if decoded.len() != expected
            || decoded.len() > max_chunk_bytes
            || decoded.len() > MAX_CAPTURE_BYTES
        {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "The capture chunk length does not match sampleCount or maxChunkBytes.",
                    false,
                    Some(json!({ "field": "pcmBase64" })),
                )
                .await;
            return HandleOutcome::Continue;
        }
        let digest = sha256_hex(&decoded);
        if !constant_time_eq(digest.as_bytes(), upload.sha256.as_bytes()) {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "The capture chunk SHA-256 does not match its bytes.",
                    false,
                    Some(json!({ "field": "sha256" })),
                )
                .await;
            return HandleOutcome::Continue;
        }

        // The samples the desktop asked for, with 1 % to spare. Before any
        // request only the protocol's longest capture is a limit.
        let (shortest, longest) = match u64::from(duration_ms) * 48 {
            0 => (0, 30 * u64::from(nf_remote_proto::CAPTURE_SAMPLE_RATE_HZ)),
            requested => {
                let tolerance = (requested / 100).max(1);
                (requested - tolerance, requested + tolerance)
            }
        };
        let pending = connection.upload_for(&upload.survey_id, &upload.point_id);
        let next = pending.hashes.len() as u64;
        let samples = (pending.bytes.len() + decoded.len()) as u64 / 4;
        let problem = if upload.sequence > next {
            Some((
                "Capture chunks must arrive in contiguous sequence order.",
                "sequence",
            ))
        } else if upload.sequence < next {
            let known = &pending.hashes[upload.sequence as usize];
            if constant_time_eq(known.as_bytes(), digest.as_bytes()) {
                // Idempotent duplicate: no per-chunk ack, as §8.2 discourages.
                return HandleOutcome::Continue;
            }
            Some((
                "A duplicate capture chunk had a different SHA-256.",
                "sequence",
            ))
        } else if samples > longest || (upload.final_chunk && samples < shortest) {
            Some((
                "The capture duration does not match capture_request.",
                "sampleCount",
            ))
        } else {
            None
        };
        if let Some((message, field)) = problem {
            connection.upload = None;
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    message,
                    false,
                    Some(json!({ "field": field })),
                )
                .await;
            return HandleOutcome::Continue;
        }
        pending.bytes.extend_from_slice(&decoded);
        pending.hashes.push(digest);
        if !upload.final_chunk {
            return HandleOutcome::Continue;
        }
        let Some(pending) = connection.upload.take() else {
            return HandleOutcome::Continue;
        };
        let samples: Vec<f32> = pending
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect();
        let total_sha256 = sha256_hex(&pending.bytes);
        let capture = CapturedPoint {
            survey_id: upload.survey_id,
            point_id: upload.point_id,
            sample_rate_hz: nf_remote_proto::CAPTURE_SAMPLE_RATE_HZ,
            samples,
            sha256: total_sha256,
        };
        match self.inner.backend.capture_complete(capture) {
            Ok(outcome) => {
                if self
                    .send_ack(websocket, &id, "capture_upload")
                    .await
                    .is_err()
                {
                    return HandleOutcome::Close;
                }
                if self
                    .send_message(websocket, MessageBody::CaptureResult(outcome.result))
                    .await
                    .is_err()
                {
                    return HandleOutcome::Close;
                }
                if let Some(guidance) = outcome.guidance {
                    if self
                        .send_message(websocket, MessageBody::PositionGuidance(guidance))
                        .await
                        .is_err()
                    {
                        return HandleOutcome::Close;
                    }
                }
                if let Some(request) = outcome.capture_request {
                    if self
                        .send_message(websocket, MessageBody::CaptureRequest(request))
                        .await
                        .is_err()
                    {
                        return HandleOutcome::Close;
                    }
                }
                if let Some(ended) = outcome.ended {
                    if self
                        .send_message(websocket, MessageBody::SurveyEnded(ended))
                        .await
                        .is_err()
                    {
                        return HandleOutcome::Close;
                    }
                    // The phone leaves the survey after `survey_ended`: its
                    // joined count, stream and advertisement go with it.
                    self.leave_joined_survey(connection, "ended");
                }
                self.publish_state();
                HandleOutcome::Continue
            }
            Err(error) => {
                let _ = self
                    .send_error(
                        websocket,
                        Some(&id),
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
