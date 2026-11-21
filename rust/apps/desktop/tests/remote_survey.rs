//! End-to-end NFRP survey tests against the real pinned TLS/WebSocket server.
//!
//! The fake client below is the same shape as `nf-remote-server`'s integration
//! harness. It proves the desktop `SurveyHub` answers `survey_not_active`
//! without a survey, and that a full join → capture upload → deconvolved IR
//! round trip works over the wire.

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use neutrafi_desktop::capture_store::{store_phone_capture, CaptureStore};
use neutrafi_desktop::survey_link::{self, LinkError};
use neutrafi_desktop::survey_session::{
    PhoneCaptureSink, SurveyError, SurveyEvent, SurveyHub, SweepSettings,
};
use nf_remote_proto::{
    Auth, AuthMethod, AuthOk, Capability, CaptureReady, CaptureUpload, ErrorCode, Hello, Message,
    MessageBody, Platform, ProfileKind, SetVolume, State, SurveyJoin, SurveyResume, SurveyRole,
    CAPTURE_SAMPLE_RATE_HZ,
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
}

async fn start_server(label: &str) -> (Arc<RemoteServer>, Arc<SurveyHub>, PathBuf) {
    let dir = temp_dir(label);
    let hub = SurveyHub::new(dir.join("app-data"));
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
            recording[lead + index] = *sample as f32;
        }
    }
    recording
}

#[test]
fn survey_hub_writes_the_deconvolved_ir_where_room_analysis_reads_it() {
    let dir = temp_dir("hub-ir");
    let hub = SurveyHub::new(dir.join("app-data"));
    hub.start_with_sweep(Some("Hub room".to_string()), Some(3), survey_sweep())
        .unwrap();
    let recording = recording_for(&survey_sweep());
    let outcome = {
        let bytes = float_bytes(&recording);
        let capture = CapturedPoint {
            survey_id: hub.snapshot().unwrap().survey_id,
            point_id: "pt_001".to_string(),
            sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
            samples: recording,
            sha256: sha256_hex(&bytes),
        };
        hub.capture_complete(capture).unwrap()
    };
    assert!(outcome.result.accepted);
    assert!(outcome.capture_request.is_some());
    let snapshot = hub.snapshot().unwrap();
    assert!(snapshot.points[0].captured);
    let capture = snapshot.captures[0].clone();
    let ir_path = capture.ir_path.expect("IR sidecar path");
    let absolute = dir.join("app-data").join(&ir_path);
    assert!(absolute.exists(), "missing IR at {}", absolute.display());
    let imported = nf_room::import_wav_ir(&absolute).expect("room analysis can import the IR");
    assert_eq!(imported.sample_rate, 48_000);
    assert!(!imported.samples.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn phone_joins_uploads_and_the_capture_becomes_available() {
    let (server, hub, dir) = start_server("round-trip").await;
    let events = Arc::new(Mutex::new(Vec::<SurveyEvent>::new()));
    hub.set_event_sink({
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    });
    let analysis_sources = Arc::new(Mutex::new(Vec::<String>::new()));
    hub.set_analysis_sink({
        let analysis_sources = analysis_sources.clone();
        Arc::new(move |ir, sample_rate, source| {
            assert!(!ir.is_empty());
            assert_eq!(sample_rate, 48_000);
            analysis_sources.lock().unwrap().push(source);
            Ok("analysis-survey-test".to_string())
        })
    });
    let snapshot = hub
        .start_with_sweep(
            Some("Integration room".to_string()),
            Some(3),
            survey_sweep(),
        )
        .unwrap();
    let survey_id = snapshot.survey_id.clone();

    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;

    send(
        &mut socket,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some(survey_id.clone()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::Ack(_)
    ));
    let guidance = receive_type(&mut socket, "position_guidance").await;
    match guidance.body {
        MessageBody::PositionGuidance(guidance) => {
            assert_eq!(guidance.survey_id, survey_id);
            assert_eq!(guidance.point_index, 1);
            assert_eq!(guidance.point_count, 3);
        }
        other => panic!("expected guidance, got {other:?}"),
    }
    let request = receive_type(&mut socket, "capture_request").await;
    let request = match request.body {
        MessageBody::CaptureRequest(request) => request,
        other => panic!("expected capture_request, got {other:?}"),
    };
    assert_eq!(request.sample_rate_hz, 48_000);
    assert_eq!(request.duration_ms, 3_500);
    assert_eq!(request.max_chunk_bytes, 65_536);

    // The phone starts recording and reports ready; no output sink is installed
    // in this harness, so the hub advances to uploading immediately.
    send(
        &mut socket,
        "c-ready",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: survey_id.clone(),
            point_id: request.point_id.clone(),
            captured_at_ms: Some(1_790_000_000_123),
        }),
    )
    .await;
    let ready_ack = receive_type(&mut socket, "ack").await;
    assert!(matches!(ready_ack.body, MessageBody::Ack(_)));

    let recording = recording_for(&survey_sweep());
    let chunk_samples = 16_000;
    let chunk_count = recording.len().div_ceil(chunk_samples);
    for (sequence, chunk) in recording.chunks(chunk_samples).enumerate() {
        let bytes = float_bytes(chunk);
        send(
            &mut socket,
            &format!("c-up-{sequence}"),
            MessageBody::CaptureUpload(CaptureUpload {
                survey_id: survey_id.clone(),
                point_id: request.point_id.clone(),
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
    // One ack for the final chunk.
    let ack = receive_type(&mut socket, "ack").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    let result = receive_type(&mut socket, "capture_result").await;
    match result.body {
        MessageBody::CaptureResult(result) => {
            assert!(result.accepted);
            assert_eq!(result.point_id, "pt_001");
            assert!(result.metrics.snr_db >= 0.0);
        }
        other => panic!("expected capture_result, got {other:?}"),
    }
    let next = receive_type(&mut socket, "capture_request").await;
    match next.body {
        MessageBody::CaptureRequest(next) => assert_eq!(next.point_id, "pt_002"),
        other => panic!("expected next capture_request, got {other:?}"),
    }

    let snapshot = hub.snapshot().expect("survey still active");
    assert_eq!(
        snapshot.points[0].status,
        neutrafi_desktop::survey_session::SurveyPointStatus::Captured
    );
    let capture = snapshot.captures.first().expect("capture stored").clone();
    assert_eq!(capture.analysis_id.as_deref(), Some("analysis-survey-test"));
    assert_eq!(capture.sha256, sha256_hex(&float_bytes(&recording)));
    let ir_path = capture.ir_path.clone().expect("IR sidecar");
    let absolute = dir.join("app-data").join(&ir_path);
    assert!(absolute.exists());
    let imported = nf_room::import_wav_ir(&absolute).unwrap();
    assert_eq!(imported.sample_rate, 48_000);
    assert!(!imported.samples.is_empty());
    assert_eq!(analysis_sources.lock().unwrap().len(), 1);
    {
        let events = events.lock().unwrap();
        assert!(events
            .iter()
            .any(|event| matches!(event, SurveyEvent::PhoneJoined { .. })));
        assert!(events
            .iter()
            .any(|event| matches!(event, SurveyEvent::CaptureReceived { .. })));
    }

    let _ = receive_type(&mut socket, "state").await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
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

#[tokio::test]
async fn completing_every_point_emits_survey_ended_and_clears_the_joined_state() {
    let (server, hub, dir) = start_server("complete").await;
    let snapshot = hub
        .start_with_sweep(Some("Completion room".to_string()), Some(3), survey_sweep())
        .unwrap();
    let survey_id = snapshot.survey_id.clone();
    let mut socket = connect(&server).await;
    pair_and_authenticate(&server, &mut socket).await;

    send(
        &mut socket,
        "c-join",
        MessageBody::SurveyJoin(SurveyJoin {
            survey_id: Some(survey_id.clone()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::Ack(_)
    ));
    let _ = receive_type(&mut socket, "position_guidance").await;
    let first = receive_type(&mut socket, "capture_request").await;
    let mut request = match first.body {
        MessageBody::CaptureRequest(request) => request,
        other => panic!("expected capture_request, got {other:?}"),
    };
    let recording = recording_for(&survey_sweep());
    for point in 0..3 {
        upload_recording(&mut socket, &survey_id, &request.point_id, &recording).await;
        assert!(matches!(
            receive_type(&mut socket, "ack").await.body,
            MessageBody::Ack(_)
        ));
        let result = receive_type(&mut socket, "capture_result").await;
        match result.body {
            MessageBody::CaptureResult(result) => {
                assert!(result.accepted);
                assert_eq!(result.point_id, request.point_id);
            }
            other => panic!("expected capture_result, got {other:?}"),
        }
        let guidance = receive_type(&mut socket, "position_guidance").await;
        if point < 2 {
            let next = receive_type(&mut socket, "capture_request").await;
            request = match next.body {
                MessageBody::CaptureRequest(next) => next,
                other => panic!("expected capture_request, got {other:?}"),
            };
        } else {
            match guidance.body {
                MessageBody::PositionGuidance(guidance) => {
                    assert_eq!(
                        guidance.guidance.action,
                        nf_remote_proto::GuidanceAction::Done
                    );
                }
                other => panic!("expected final guidance, got {other:?}"),
            }
            let ended = receive_type(&mut socket, "survey_ended").await;
            match ended.body {
                MessageBody::SurveyEnded(ended) => {
                    assert_eq!(ended.reason, nf_remote_proto::SurveyEndReason::Completed);
                }
                other => panic!("expected survey_ended, got {other:?}"),
            }
        }
    }
    let final_state = receive_type(&mut socket, "state").await;
    match final_state.body {
        MessageBody::State(state) => assert!(state.survey.is_none()),
        other => panic!("expected state, got {other:?}"),
    }
    let snapshot = hub.snapshot().unwrap();
    assert!(snapshot.completed);
    assert_eq!(snapshot.captures.len(), 3);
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

/// Join the survey as the phone on `socket`, and return the position it is asked to record.
async fn join_and_request(socket: &mut Socket, survey_id: &str) -> (u32, String) {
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
    let request = match receive_type(socket, "capture_request").await.body {
        MessageBody::CaptureRequest(request) => request,
        other => panic!("expected capture_request, got {other:?}"),
    };
    (guidance.point_index, request.point_id)
}

/// Record and upload one position as the phone, and wait for the accepted result.
async fn record_position(socket: &mut Socket, survey_id: &str, point_id: &str) {
    send(
        socket,
        "c-ready",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: survey_id.to_string(),
            point_id: point_id.to_string(),
            captured_at_ms: Some(1_790_000_000_123),
        }),
    )
    .await;
    assert!(matches!(
        receive_type(socket, "ack").await.body,
        MessageBody::Ack(_)
    ));
    upload_recording(socket, survey_id, point_id, &recording_for(&survey_sweep())).await;
    assert!(matches!(
        receive_type(socket, "ack").await.body,
        MessageBody::Ack(_)
    ));
    match receive_type(socket, "capture_result").await.body {
        MessageBody::CaptureResult(result) => {
            assert!(result.accepted, "{:?}", result.reason);
            assert_eq!(result.point_id, point_id);
        }
        other => panic!("expected capture_result, got {other:?}"),
    }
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
async fn a_paired_phone_resumes_at_the_next_position_after_a_desktop_restart() {
    let dir = temp_dir("restart");
    let app_data = dir.join("app-data");
    let draft_id = "draft-restart";

    // First run: a linked survey, and the paired phone records position 1.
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
    let (index, point) = join_and_request(&mut phone, &survey_id).await;
    assert_eq!((index, point.as_str()), (1, "pt_001"));
    record_position(&mut phone, &survey_id, &point).await;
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
    assert_eq!(hint.point_index, 2);
    assert_eq!(hint.point_count, 3);
    assert_eq!(hint.captured_point_ids, vec!["pt_001".to_string()]);
    assert!(
        !hint.active,
        "the survey is not loaded until the wizard resumes it"
    );

    // The wizard resumes the survey the way the desktop command does: link, then
    // the stored recordings, then re-arming the survey under its original id.
    let link = survey_link::find_for_draft(&app_data, draft_id).expect("saved link");
    let restored = CaptureStore::with_root(&app_data)
        .load_survey(&survey_id)
        .unwrap();
    assert_eq!(restored.restored.len(), 1);
    assert_eq!(
        restored.restored[0].upload_sha256.as_deref().map(str::len),
        Some(64)
    );
    assert!(restored.restored[0].captured_at_ms.is_some());
    hub.resume(link, &restored.restored, &pin).unwrap();

    // The phone continues at position 2. Position 1 is never asked again.
    let (index, point) = join_and_request(&mut phone, &survey_id).await;
    assert_eq!((index, point.as_str()), (2, "pt_002"));

    // A reconnect now reports the survey as live.
    drop(phone);
    let mut again = connect(&server).await;
    let live = reauthenticate(&mut again, &token)
        .await
        .resume
        .expect("hint");
    assert!(live.active);
    assert_eq!(live.point_index, 2);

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
    let (_, point) = join_and_request(&mut phone, &survey_id).await;
    record_position(&mut phone, &survey_id, &point).await;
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
