use super::{ConnectionState, HandleOutcome, JoinedSurvey, RemoteServer, MAX_CAPTURE_BYTES};
use crate::backend::CapturedPoint;
use crate::store::{constant_time_eq, sha256_hex};
use base64::Engine as _;
use nf_remote_proto::{
    CaptureReady, CaptureUpload, ErrorCode, MessageBody, SurveyJoin, SurveyRole,
};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;

impl RemoteServer {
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

        let was_joined = connection.joined.is_some();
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
        if !was_joined {
            self.inner.survey_connections.fetch_add(1, Ordering::SeqCst);
        }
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
        let result = self
            .inner
            .backend
            .capture_ready(&ready.survey_id, &ready.point_id);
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

        let key = (upload.survey_id.clone(), upload.point_id.clone());
        if upload.sequence > connection.next_sequence(&key) {
            connection.uploads.remove(&key);
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "Capture chunks must arrive in contiguous sequence order.",
                    false,
                    Some(json!({ "field": "sequence" })),
                )
                .await;
            return HandleOutcome::Continue;
        }
        if upload.sequence < connection.next_sequence(&key) {
            let duplicate_matches = connection
                .upload_hashes
                .get(&key)
                .and_then(|hashes| hashes.get(&upload.sequence))
                .is_some_and(|previous| {
                    constant_time_eq(previous.as_bytes(), upload.sha256.as_bytes())
                });
            if duplicate_matches {
                // Idempotent duplicate: no per-chunk ack, as §8.2 discourages.
                return HandleOutcome::Continue;
            }
            connection.uploads.remove(&key);
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "A duplicate capture chunk had a different SHA-256.",
                    false,
                    Some(json!({ "field": "sequence" })),
                )
                .await;
            return HandleOutcome::Continue;
        }

        let pending = connection.uploads.entry(key.clone()).or_default();
        pending.bytes.extend_from_slice(&decoded);
        pending.sample_count += u64::from(upload.sample_count);
        connection
            .upload_hashes
            .entry(key.clone())
            .or_default()
            .insert(upload.sequence, digest);
        connection
            .next_sequences
            .insert(key.clone(), upload.sequence + 1);

        if !upload.final_chunk {
            return HandleOutcome::Continue;
        }

        let pending = connection.uploads.remove(&key).unwrap_or_default();
        connection.upload_hashes.remove(&key);
        connection.next_sequences.remove(&key);
        if pending.bytes.len() != pending.sample_count as usize * 4 {
            let _ = self
                .send_error(
                    websocket,
                    Some(&id),
                    ErrorCode::InvalidArgument,
                    "The final capture length is inconsistent.",
                    false,
                    None,
                )
                .await;
            return HandleOutcome::Continue;
        }
        if duration_ms > 0 {
            let expected = u64::from(duration_ms) * 48;
            let tolerance = (expected / 100).max(1);
            if pending.sample_count.abs_diff(expected) > tolerance {
                let _ = self
                    .send_error(
                        websocket,
                        Some(&id),
                        ErrorCode::InvalidArgument,
                        "The final capture duration does not match capture_request.",
                        false,
                        Some(json!({ "field": "sampleCount" })),
                    )
                    .await;
                return HandleOutcome::Continue;
            }
        }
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
                    // The phone leaves the survey after `survey_ended`; the
                    // next state snapshot must not claim it is still joined.
                    connection.joined = None;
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
