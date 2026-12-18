//! End-to-end NFRP survey tests against the real pinned TLS/WebSocket server.
//!
//! The fake client below is the same shape as `nf-remote-server`'s integration
//! harness and plays the phone. It proves the desktop `SurveyHub` answers
//! `survey_not_active` without a survey, that joining never starts a capture,
//! and that a desktop request → capture upload → stored IR round trip works
//! over the wire, one request at a time.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use neutrafi_desktop::capture_store::{store_phone_capture, CaptureChannel, CaptureStore};
use neutrafi_desktop::survey_link::{self, LinkError};
use neutrafi_desktop::survey_session::{
    CaptureAsk, CaptureReply, PhoneCaptureSink, SurveyError, SurveyEvent, SurveyHub, SweepSettings,
};
use nf_remote_proto::{
    Auth, AuthMethod, AuthOk, Capability, CaptureReady, CaptureRequest, CaptureUpload, ErrorCode,
    Hello, Message, MessageBody, Platform, ProfileKind, SetVolume, State, SurveyJoin, SurveyResume,
    SurveyRole,
};
use nf_remote_server::{
    pinned_client_config, BackendError, CaptureOutcome, CapturedPoint, RemoteBackend, RemoteServer,
    RemoteServerConfig, SurveySession,
};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{client_async, WebSocketStream};

type Socket = WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>>;

fn temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "nf-desktop-survey-{label}-{}-{now}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

struct TestBackend {
    surveys: Arc<SurveyHub>,
    state: Mutex<State>,
}

impl TestBackend {
    fn new(surveys: Arc<SurveyHub>) -> Self {
        Self {
            surveys,
            state: Mutex::new(State {
                seq: 0,
                volume: 50.0,
                mute: false,
                correction_enabled: true,
                bypassed: false,
                active_profile_id: None,
                profiles: vec![],
                output: None,
                outputs: None,
                headroom_db: 4.5,
                survey: None,
                updated_at: None,
            }),
        }
    }
}

impl RemoteBackend for TestBackend {
    fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    fn set_volume(&self, volume: f64) -> Result<(), BackendError> {
        self.state.lock().unwrap().volume = volume;
        Ok(())
    }

    fn set_mute(&self, mute: bool) -> Result<(), BackendError> {
        self.state.lock().unwrap().mute = mute;
        Ok(())
    }

    fn set_correction(&self, enabled: bool) -> Result<(), BackendError> {
        self.state.lock().unwrap().correction_enabled = enabled;
        Ok(())
    }

    fn bypass_hold(&self) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        state.bypassed = state.correction_enabled;
        Ok(())
    }

    fn bypass_release(&self) -> Result<(), BackendError> {
        self.state.lock().unwrap().bypassed = false;
        Ok(())
    }

    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError> {
        let _ = ProfileKind::None;
        Err(nf_remote_server::profile_not_available(profile_id))
    }

    fn join_survey(
        &self,
        device_id: &str,
        survey_id: Option<&str>,
        role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        self.surveys.join(device_id, survey_id, role)
    }

    fn capture_ready(&self, survey_id: &str, point_id: &str) -> Result<(), BackendError> {
        self.surveys.capture_ready(survey_id, point_id)
    }

    fn capture_complete(&self, capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        self.surveys.capture_complete(capture)
    }

    fn resume_hint(&self, device_id: &str) -> Option<SurveyResume> {
        self.surveys.resume_hint(device_id)
    }

    fn phone_left(&self, survey_id: &str) {
        self.surveys.phone_left(survey_id);
    }
}

async fn start_server(label: &str) -> (Arc<RemoteServer>, Arc<SurveyHub>, PathBuf) {
    let dir = temp_dir(label);
    let hub = hub_storing_phone_captures(&dir.join("app-data"));
    let backend = Arc::new(TestBackend::new(hub.clone()));
    let mut config = RemoteServerConfig::loopback_for_tests(&dir);
    config.desktop_name = "Studio Mac".to_string();
    config.app_version = "0.1.0".to_string();
    config.advertised_host = Some("127.0.0.1".to_string());
    let server = RemoteServer::start(config, backend).await.unwrap();
    (server, hub, dir)
}

async fn connect(server: &RemoteServer) -> Socket {
    let addr = server.local_addr();
    let tcp = TcpStream::connect(addr).await.unwrap();
    let config = pinned_client_config(&server.pin()).unwrap();
    let connector = TlsConnector::from(Arc::new(config));
    let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
    let tls = connector.connect(name, tcp).await.unwrap();
    let request = format!("wss://127.0.0.1:{}/v1", addr.port())
        .into_client_request()
        .unwrap();
    let (socket, _) = client_async(request, tls).await.unwrap();
    socket
}

async fn send(socket: &mut Socket, id: &str, body: MessageBody) {
    let message = Message::new(id, body);
    socket
        .send(WsMessage::Text(message.to_json().unwrap().into()))
        .await
        .unwrap();
}

async fn receive(socket: &mut Socket) -> Message {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let next = socket.next().await.expect("socket closed").expect("frame");
            match next {
                WsMessage::Text(text) => {
                    break Message::parse_json(text.as_str()).expect("valid server message")
                }
                WsMessage::Ping(payload) => {
                    socket.send(WsMessage::Pong(payload)).await.expect("pong")
                }
                WsMessage::Pong(_) => {}
                other => panic!("expected text frame, got {other:?}"),
            }
        }
    })
    .await
    .expect("receive timeout")
}

async fn receive_type(socket: &mut Socket, type_name: &str) -> Message {
    for _ in 0..20 {
        let message = receive(socket).await;
        if message.body.type_name() == type_name {
            return message;
        }
    }
    panic!("never received {type_name}");
}

async fn pair_and_authenticate(server: &RemoteServer, socket: &mut Socket) {
    let ticket = server.start_pairing().unwrap();
    send(
        socket,
        "c-hello",
        MessageBody::Hello(Hello {
            client_name: "Test Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: Platform::Other,
            capabilities: vec![Capability::Control, Capability::SurveyMic],
        }),
    )
    .await;
    assert!(matches!(
        receive(socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        socket,
        "c-auth",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: AuthMethod::PairingToken,
            token: Some(ticket.token),
            code: None,
            device_name: Some("Test Phone".to_string()),
        }),
    )
    .await;
    assert!(matches!(receive(socket).await.body, MessageBody::AuthOk(_)));
    assert!(matches!(receive(socket).await.body, MessageBody::State(_)));
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn float_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

fn survey_sweep() -> SweepSettings {
    SweepSettings {
        duration_s: 1.0,
        fade_s: 0.01,
        tail_ms: 500,
        ..SweepSettings::default()
    }
}

fn recording_for(sweep: &SweepSettings) -> Vec<f32> {
    let spec = nf_room::SweepSpec {
        start_hz: sweep.start_hz,
        end_hz: sweep.end_hz,
        duration_s: sweep.duration_s,
        sample_rate: sweep.sample_rate_hz,
        fade_s: sweep.fade_s,
    };
    let generated = nf_room::sweep::generate(&spec).unwrap();
    let capture_samples = (sweep.capture_duration_ms() as usize) * 48;
    let lead = 12_000.min(capture_samples / 4);
    let mut recording = vec![0.0_f32; capture_samples];
    for (index, sample) in generated.iter().enumerate() {
        if lead + index < recording.len() {
            // Half scale, like a phone that does not clip.
            recording[lead + index] = 0.5 * *sample as f32;
        }
    }
    recording
}

const DRAFT: &str = "draft-room";

/// What the survey screen asks for: one spot and channel.
fn ask(point_id: &str, channel: CaptureChannel) -> CaptureAsk {
    CaptureAsk {
        draft_id: DRAFT.to_string(),
        point_id: point_id.to_string(),
        channel,
        label: format!("Spot {point_id}"),
        output_route: vec![if channel == CaptureChannel::Right {
            1
        } else {
            0
        }],
        keep_live_processing: false,
    }
}

/// Ask the joined phone for one capture, as `remote_survey_capture` does.
fn desktop_request(
    hub: &SurveyHub,
    server: &RemoteServer,
    point_id: &str,
    channel: CaptureChannel,
) -> (CaptureRequest, CaptureReply) {
    let (request, reply) = hub.request_capture(ask(point_id, channel)).unwrap();
    server.request_capture(request.clone()).unwrap();
    (request, reply)
}

/// Join `survey_id` as the phone: an ack and guidance, never a capture request.
async fn join(socket: &mut Socket, survey_id: &str) -> u32 {
    send(
        socket,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some(survey_id.to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    assert!(matches!(receive(socket).await.body, MessageBody::Ack(_)));
    let guidance = match receive_type(socket, "position_guidance").await.body {
        MessageBody::PositionGuidance(guidance) => guidance,
        other => panic!("expected guidance, got {other:?}"),
    };
    assert_no_capture_request(socket, Duration::from_millis(300)).await;
    guidance.point_index
}

/// Fail if a `capture_request` arrives within `window`.
async fn assert_no_capture_request(socket: &mut Socket, window: Duration) {
    let deadline = tokio::time::Instant::now() + window;
    while let Ok(next) = tokio::time::timeout_at(deadline, socket.next()).await {
        match next.expect("socket closed").expect("frame") {
            WsMessage::Text(text) => {
                let message = Message::parse_json(text.as_str()).expect("valid server message");
                assert_ne!(
                    message.body.type_name(),
                    "capture_request",
                    "the phone must not be asked to record on its own"
                );
            }
            WsMessage::Ping(payload) => socket.send(WsMessage::Pong(payload)).await.unwrap(),
            _ => {}
        }
    }
}

/// The phone's `capture_request`, as the server pushed it.
async fn requested(socket: &mut Socket) -> CaptureRequest {
    match receive_type(socket, "capture_request").await.body {
        MessageBody::CaptureRequest(request) => request,
        other => panic!("expected capture_request, got {other:?}"),
    }
}

async fn upload_recording(socket: &mut Socket, survey_id: &str, point_id: &str, recording: &[f32]) {
    let chunk_samples = 16_000;
    let chunk_count = recording.len().div_ceil(chunk_samples);
    for (sequence, chunk) in recording.chunks(chunk_samples).enumerate() {
        let bytes = float_bytes(chunk);
        send(
            socket,
            &format!("c-up-{point_id}-{sequence}"),
            MessageBody::CaptureUpload(CaptureUpload {
                survey_id: survey_id.to_string(),
                point_id: point_id.to_string(),
                sequence: sequence as u64,
                sample_count: chunk.len() as u32,
                pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                sha256: sha256_hex(&bytes),
                final_chunk: sequence + 1 == chunk_count,
                captured_at_ms: None,
            }),
        )
        .await;
    }
}

/// Record and upload the requested capture as the phone, and wait for the accepted result.
async fn record_requested(socket: &mut Socket, request: &CaptureRequest) {
    send(
        socket,
        "c-ready",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: request.survey_id.clone(),
            point_id: request.point_id.clone(),
            captured_at_ms: Some(1_790_000_000_123),
        }),
    )
    .await;
    // No output sink in this harness: the hub moves straight to uploading.
    assert!(matches!(
        receive_type(socket, "ack").await.body,
        MessageBody::Ack(_)
    ));
    let recording = recording_for(&survey_sweep());
    upload_recording(socket, &request.survey_id, &request.point_id, &recording).await;
    assert!(matches!(
        receive_type(socket, "ack").await.body,
        MessageBody::Ack(_)
    ));
    match receive_type(socket, "capture_result").await.body {
        MessageBody::CaptureResult(result) => {
            assert!(result.accepted, "{:?}", result.reason);
            assert_eq!(result.point_id, request.point_id);
            assert!(result.metrics.snr_db >= 0.0);
        }
        other => panic!("expected capture_result, got {other:?}"),
    }
}

/// Wait for the next `capture_request` and record it.
async fn record_next(socket: &mut Socket) {
    let request = requested(socket).await;
    record_requested(socket, &request).await;
}

#[tokio::test]
async fn the_desktop_asks_for_each_capture_and_the_upload_resolves_it() {
    let (server, hub, dir) = start_server("round-trip").await;
    let events = Arc::new(Mutex::new(Vec::<SurveyEvent>::new()));
    hub.set_event_sink({
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    });
    let survey_id = hub
        .start_linked(
            Some("Integration room".to_string()),
            Some(3),
            survey_sweep(),
            Some(DRAFT.to_string()),
            None,
        )
        .unwrap()
        .survey_id;

    // A phone with no `remote_actions` (an older app) still joins and records.
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    assert_eq!(join(&mut socket, &survey_id).await, 1);
    assert_eq!(server.joined_phones(), 1);

    // The desktop asks for exactly one capture.
    let (request, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Left);
    let pushed = requested(&mut socket).await;
    assert_eq!(pushed, request);
    assert_eq!(pushed.sample_rate_hz, 48_000);
    assert_eq!(pushed.duration_ms, 6_020);
    assert_eq!(pushed.max_chunk_bytes, 65_536);
    assert_eq!(pushed.output_route, Some(vec![0]));
    assert!(matches!(
        hub.request_capture(ask("p1", CaptureChannel::Left)),
        Err(SurveyError::CaptureBusy)
    ));

    record_requested(&mut socket, &pushed).await;
    let done = reply
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .expect("stored capture");
    assert_eq!(done.summary.handle, "draft-room/p0/left");
    assert_eq!(done.summary.channel, CaptureChannel::Left);
    assert_eq!(
        done.summary.upload_sha256.as_deref(),
        Some(sha256_hex(&float_bytes(&recording_for(&survey_sweep()))).as_str())
    );
    assert!(done.summary.snr_db.is_some());
    assert!(!done.clipped);
    assert!(!done.too_quiet);
    assert!(done.band_snr.is_some());
    // Nothing follows on its own.
    assert_no_capture_request(&mut socket, Duration::from_millis(300)).await;

    // The same spot again replaces its recording; a spot added later works too.
    let (again, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Left);
    assert_ne!(
        again.point_id, request.point_id,
        "every request has its own id"
    );
    record_next(&mut socket).await;
    assert_eq!(
        reply
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .summary
            .handle,
        "draft-room/p0/left"
    );
    let (_, reply) = desktop_request(&hub, &server, "p14", CaptureChannel::Right);
    let right = requested(&mut socket).await;
    assert_eq!(right.output_route, Some(vec![1]));
    record_requested(&mut socket, &right).await;
    assert_eq!(
        reply
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .summary
            .handle,
        "draft-room/p14/right"
    );

    let stored = CaptureStore::with_root(dir.join("app-data"))
        .load_survey(DRAFT)
        .unwrap();
    let mut handles: Vec<String> = stored.restored.iter().map(|c| c.handle.clone()).collect();
    handles.sort();
    assert_eq!(handles, ["draft-room/p0/left", "draft-room/p14/right"]);
    assert!(
        !hub.snapshot().unwrap().completed,
        "only the desktop ends the survey"
    );
    {
        let events = events.lock().unwrap();
        assert!(events
            .iter()
            .any(|event| matches!(event, SurveyEvent::PhoneJoined { .. })));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, SurveyEvent::CaptureReceived { .. }))
                .count(),
            3
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, SurveyEvent::SweepStarted { .. }))
                .count(),
            3
        );
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_phone_that_leaves_fails_the_waiting_capture() {
    let (server, hub, dir) = start_server("leave").await;
    let survey_id = hub
        .start_with_sweep(Some("Leave room".to_string()), Some(3), survey_sweep())
        .unwrap()
        .survey_id;
    assert!(
        server
            .request_capture(
                hub.request_capture(ask("p0", CaptureChannel::Both))
                    .unwrap()
                    .0
            )
            .is_err(),
        "no phone has joined yet"
    );
    hub.cancel_capture(SurveyError::PhoneLeft);

    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    join(&mut socket, &survey_id).await;
    let (_, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Both);
    let _ = requested(&mut socket).await;
    drop(socket);
    let outcome = tokio::task::spawn_blocking(move || reply.recv_timeout(Duration::from_secs(5)))
        .await
        .unwrap()
        .expect("an answer, not a hang");
    assert!(
        matches!(outcome, Err(SurveyError::PhoneLeft)),
        "{outcome:?}"
    );
    // The phone can come back and measure the spot again.
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    join(&mut socket, &survey_id).await;
    let (_, reply) = desktop_request(&hub, &server, "p0", CaptureChannel::Both);
    record_next(&mut socket).await;
    assert!(reply.recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_capture_that_never_arrives_times_out_and_the_phone_is_told() {
    let (server, hub, dir) = start_server("timeout").await;
    let survey_id = hub
        .start_with_sweep(Some("Quiet room".to_string()), Some(3), survey_sweep())
        .unwrap()
        .survey_id;
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    join(&mut socket, &survey_id).await;
    let (request, reply) = desktop_request(&hub, &server, "p2", CaptureChannel::Right);
    let pushed = requested(&mut socket).await;

    // `remote_survey_capture` gives up the same way after its timeout.
    assert!(reply.recv_timeout(Duration::from_millis(200)).is_err());
    let cancelled = hub.cancel_capture(SurveyError::CaptureTimeout);
    assert_eq!(
        cancelled,
        Some((survey_id.clone(), request.point_id.clone()))
    );
    server.cancel_capture(&survey_id, &request.point_id);
    assert!(matches!(
        reply.recv().unwrap(),
        Err(SurveyError::CaptureTimeout)
    ));
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::CaptureRejected);
            assert_eq!(
                error.details.as_ref().and_then(|d| d["pointId"].as_str()),
                Some(request.point_id.as_str())
            );
        }
        other => panic!("expected capture_rejected, got {other:?}"),
    }
    // A late upload for the abandoned request is refused.
    upload_recording(
        &mut socket,
        &survey_id,
        &pushed.point_id,
        &recording_for(&survey_sweep()),
    )
    .await;
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::CaptureRejected),
        other => panic!("expected capture_rejected, got {other:?}"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn survey_join_is_survey_not_active_without_an_active_survey() {
    let (server, _hub, dir) = start_server("not-active").await;
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;

    send(
        &mut socket,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: None,
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    let error = receive(&mut socket).await;
    match error.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::SurveyNotActive);
            assert!(error.retryable);
        }
        other => panic!("expected survey_not_active, got {other:?}"),
    }

    // Control commands still work after a refused survey join.
    send(
        &mut socket,
        "c-volume",
        MessageBody::SetVolume(SetVolume { volume: 61.0 }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::Ack(_)
    ));
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::State(_)
    ));

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn capture_upload_before_join_is_survey_not_active() {
    let (server, _hub, dir) = start_server("capture-before-join").await;
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;

    let bytes = float_bytes(&[0.0, 0.1, -0.1, 0.0]);
    send(
        &mut socket,
        "c-up",
        MessageBody::CaptureUpload(CaptureUpload {
            survey_id: "srv_none".to_string(),
            point_id: "pt_001".to_string(),
            sequence: 0,
            sample_count: 4,
            pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
            sha256: sha256_hex(&bytes),
            final_chunk: true,
            captured_at_ms: None,
        }),
    )
    .await;
    let error = receive(&mut socket).await;
    match error.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::SurveyNotActive),
        other => panic!("expected survey_not_active, got {other:?}"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_mismatched_survey_id_is_refused() {
    let (server, hub, dir) = start_server("wrong-survey").await;
    hub.start_with_sweep(Some("Room".to_string()), Some(3), survey_sweep())
        .unwrap();
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;
    send(
        &mut socket,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some("srv_other".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    let error = receive(&mut socket).await;
    match error.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::SurveyNotActive),
        other => panic!("expected survey_not_active, got {other:?}"),
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

/// A desktop server whose identity and paired devices live in `dir/server`, so
/// a second instance started on the same directory is the same desktop.
async fn start_desktop(dir: &std::path::Path, hub: Arc<SurveyHub>) -> Arc<RemoteServer> {
    let mut config = RemoteServerConfig::loopback_for_tests(dir.join("server"));
    config.desktop_name = "Studio Mac".to_string();
    config.app_version = "0.1.0".to_string();
    config.advertised_host = Some("127.0.0.1".to_string());
    RemoteServer::start(config, Arc::new(TestBackend::new(hub)))
        .await
        .unwrap()
}

/// Pair a new phone with a QR token and return the `auth_ok` that carries its
/// long-lived pairing token.
async fn pair_phone(server: &RemoteServer, socket: &mut Socket) -> AuthOk {
    let ticket = server.start_pairing().unwrap();
    send(
        socket,
        "c-hello",
        MessageBody::Hello(Hello {
            client_name: "Test Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: Platform::Other,
            capabilities: vec![Capability::Control, Capability::SurveyMic],
        }),
    )
    .await;
    assert!(matches!(
        receive(socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        socket,
        "c-auth",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some(ticket.token),
            code: None,
            device_name: Some("Test Phone".to_string()),
        }),
    )
    .await;
    let auth_ok = match receive(socket).await.body {
        MessageBody::AuthOk(auth_ok) => auth_ok,
        other => panic!("expected auth_ok, got {other:?}"),
    };
    assert!(matches!(receive(socket).await.body, MessageBody::State(_)));
    auth_ok
}

/// Reconnect a paired phone with its long-lived pairing token, as after a
/// desktop restart. Returns the `auth_ok`.
async fn reauthenticate(socket: &mut Socket, pairing_token: &str) -> AuthOk {
    send(
        socket,
        "c-hello",
        MessageBody::Hello(Hello {
            client_name: "Test Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: Platform::Other,
            capabilities: vec![Capability::Control, Capability::SurveyMic],
        }),
    )
    .await;
    assert!(matches!(
        receive(socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        socket,
        "c-auth",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some(pairing_token.to_string()),
            code: None,
            device_name: Some("Test Phone".to_string()),
        }),
    )
    .await;
    let auth_ok = match receive(socket).await.body {
        MessageBody::AuthOk(auth_ok) => auth_ok,
        other => panic!("expected auth_ok, got {other:?}"),
    };
    assert!(
        auth_ok.pairing_token.is_none(),
        "reconnects do not mint tokens"
    );
    assert!(matches!(receive(socket).await.body, MessageBody::State(_)));
    auth_ok
}

/// A hub whose phone recordings are written to `captures` under `app_data`.
fn hub_storing_phone_captures(app_data: &std::path::Path) -> Arc<SurveyHub> {
    let hub = SurveyHub::new(app_data);
    let store = Arc::new(CaptureStore::with_root(app_data));
    let sink: PhoneCaptureSink = Arc::new(move |capture| store_phone_capture(&store, capture));
    hub.set_capture_sink(sink);
    hub
}

/// Stop the desktop and wait for its listener to close.
fn stop(server: &RemoteServer) {
    server.shutdown();
    std::thread::sleep(Duration::from_millis(50));
}

#[tokio::test]
async fn a_paired_phone_rejoins_a_resumed_survey_without_a_new_code() {
    let dir = temp_dir("restart");
    let app_data = dir.join("app-data");
    let draft_id = "draft-restart";

    // First run: a linked survey, and the paired phone records one spot.
    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    let pin = server.pin();
    let survey_id = hub
        .start_linked(
            Some("Restart room".to_string()),
            Some(3),
            survey_sweep(),
            Some(draft_id.to_string()),
            Some(pin.clone()),
        )
        .unwrap()
        .survey_id;
    let mut phone = connect(&server).await;
    let paired = pair_phone(&server, &mut phone).await;
    let token = paired.pairing_token.clone().expect("first pairing token");
    join(&mut phone, &survey_id).await;
    let (request, reply) = hub
        .request_capture(CaptureAsk {
            draft_id: draft_id.to_string(),
            ..ask("p0", CaptureChannel::Left)
        })
        .unwrap();
    server.request_capture(request).unwrap();
    record_next(&mut phone).await;
    assert!(reply.recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
    drop(phone);
    stop(&server);
    drop(server);
    drop(hub);

    // Second run: the desktop starts from the same directories.
    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    assert_eq!(server.pin(), pin, "the desktop identity survives a restart");

    // The paired phone reconnects and is told where to continue. Nothing is live yet.
    let mut phone = connect(&server).await;
    let auth_ok = reauthenticate(&mut phone, &token).await;
    let hint = auth_ok
        .resume
        .clone()
        .expect("auth_ok carries the resume hint");
    assert_eq!(hint.survey_id, survey_id);
    assert_eq!(hint.point_count, 3);
    assert!(
        hint.captured_point_ids.is_empty(),
        "the desktop, not the phone, knows which spots are measured"
    );
    assert!(
        !hint.active,
        "the survey is not loaded until the wizard resumes it"
    );

    // The draft keeps the phone recording under its spot and real channel.
    let restored = CaptureStore::with_root(&app_data)
        .restore_draft(draft_id)
        .unwrap();
    assert_eq!(restored.restored.len(), 1);
    assert_eq!(restored.restored[0].handle, "draft-restart/p0/left");
    assert_eq!(
        restored.restored[0].upload_sha256.as_deref().map(str::len),
        Some(64)
    );
    assert!(restored.restored[0].captured_at_ms.is_some());

    // The wizard re-arms the survey under its original id, as the desktop command does.
    let link = survey_link::find_for_draft(&app_data, draft_id).expect("saved link");
    let legacy = CaptureStore::with_root(&app_data)
        .load_survey(&survey_id)
        .unwrap();
    hub.resume(link, &legacy.restored, &pin).unwrap();

    // The phone rejoins with its pairing token and waits for the desktop.
    join(&mut phone, &survey_id).await;
    let (request, reply) = hub
        .request_capture(CaptureAsk {
            draft_id: draft_id.to_string(),
            ..ask("p1", CaptureChannel::Right)
        })
        .unwrap();
    server.request_capture(request).unwrap();
    record_next(&mut phone).await;
    assert_eq!(
        reply
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .summary
            .handle,
        "draft-restart/p1/right"
    );

    // A reconnect now reports the survey as live.
    drop(phone);
    let mut again = connect(&server).await;
    let live = reauthenticate(&mut again, &token)
        .await
        .resume
        .expect("hint");
    assert!(live.active);

    // A phone that never joined this survey is refused, with the reason.
    let mut stranger = connect(&server).await;
    let stranger_auth = pair_phone(&server, &mut stranger).await;
    assert!(
        stranger_auth.resume.is_none(),
        "no hint for an unpaired phone"
    );
    send(
        &mut stranger,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some(survey_id.clone()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    match receive(&mut stranger).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::PermissionDenied);
            assert!(!error.retryable);
            assert!(error.message.contains("not paired"), "{}", error.message);
        }
        other => panic!("expected permission_denied, got {other:?}"),
    }

    stop(&server);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_expired_link_is_not_offered_and_cannot_be_resumed() {
    let dir = temp_dir("expired");
    let app_data = dir.join("app-data");
    let draft_id = "draft-expired";

    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    let pin = server.pin();
    let survey_id = hub
        .start_linked(
            Some("Old room".to_string()),
            Some(3),
            survey_sweep(),
            Some(draft_id.to_string()),
            Some(pin.clone()),
        )
        .unwrap()
        .survey_id;
    let mut phone = connect(&server).await;
    let token = pair_phone(&server, &mut phone)
        .await
        .pairing_token
        .expect("first pairing token");
    join(&mut phone, &survey_id).await;
    drop(phone);
    stop(&server);
    drop(server);
    drop(hub);

    // The link has not changed for thirty days and a little more.
    let path = survey_link::link_path(&app_data, &survey_id);
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let stale = survey_link::now_ms() - survey_link::LINK_TTL_MS - 60_000;
    value["updatedAtMs"] = serde_json::json!(stale);
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();

    let hub = hub_storing_phone_captures(&app_data);
    let server = start_desktop(&dir, hub.clone()).await;
    let mut phone = connect(&server).await;
    let auth_ok = reauthenticate(&mut phone, &token).await;
    assert!(auth_ok.resume.is_none(), "an expired link is not offered");

    let link = survey_link::find_for_draft(&app_data, draft_id).expect("the file is still there");
    assert_eq!(
        link.check_resumable(survey_link::now_ms(), &server.pin()),
        Err(LinkError::Expired)
    );
    let restored = CaptureStore::with_root(&app_data)
        .load_survey(&survey_id)
        .unwrap();
    match hub.resume(link, &restored.restored, &server.pin()) {
        Err(SurveyError::Link(LinkError::Expired)) => {}
        Err(other) => panic!("expected an expired link, got {other}"),
        Ok(_) => panic!("an expired link must not resume"),
    }

    // Nothing is live, so the phone's join is refused.
    send(
        &mut phone,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some(survey_id.clone()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::SurveyNotActive),
        other => panic!("expected survey_not_active, got {other:?}"),
    }

    stop(&server);
    let _ = std::fs::remove_dir_all(dir);
}

#[allow(dead_code)]
fn assert_addr(_addr: SocketAddr) {}
