//! End-to-end NFRP v1 tests against a real loopback TLS/WebSocket listener.
//!
//! Every received frame is parsed and validated by `nf-remote-proto`, so the
//! server cannot accidentally emit a shape the phone would reject.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use nf_remote_proto::{
    CaptureReady, CaptureRequest, CaptureResult, CaptureUpload, ErrorCode, Guidance,
    GuidanceAction, MapPoint, MapSeat, MapSpeaker, Message, MessageBody, MicFrame, OutputInfo,
    PointStatus, PositionGuidance, ProfileKind, ProfileSummary, SampleEncoding, SetVolume, State,
    StreamPurpose, SurveyEndReason, SurveyRole, SurveyStatus, SwitchOutput, Uncertainty,
    CAPTURE_SAMPLE_RATE_HZ, PROTOCOL_VERSION,
};
use nf_remote_server::{
    output_not_available, pinned_client_config, BackendError, CaptureOutcome, CapturedPoint,
    MicStreamChunk, RemoteBackend, RemoteServer, RemoteServerConfig, ServerError, SurveySession,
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
        "nf-remote-server-{label}-{}-{now}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

struct TestBackend {
    state: Mutex<State>,
    calls: Mutex<Vec<String>>,
    captured: Mutex<Option<CapturedPoint>>,
    ready: Mutex<Vec<(String, String)>>,
    stream_events: Mutex<Vec<String>>,
    left: Mutex<Vec<String>>,
    survey: bool,
}

impl TestBackend {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                seq: 0,
                volume: 50.0,
                mute: false,
                correction_enabled: true,
                bypassed: false,
                active_profile_id: Some("prf_studio".to_string()),
                profiles: vec![
                    ProfileSummary {
                        id: "prf_studio".to_string(),
                        name: "Studio room".to_string(),
                        kind: ProfileKind::Speaker,
                        correction_enabled: true,
                    },
                    ProfileSummary {
                        id: "prf_hd600".to_string(),
                        name: "HD 600".to_string(),
                        kind: ProfileKind::Headphone,
                        correction_enabled: false,
                    },
                ],
                output: None,
                outputs: Some(vec![
                    OutputInfo {
                        device_id: "dev-a".to_string(),
                        name: "Main Output".to_string(),
                        sample_rate_hz: 48_000,
                        channels: 2,
                    },
                    OutputInfo {
                        device_id: "dev-b".to_string(),
                        name: "Headphones".to_string(),
                        sample_rate_hz: 44_100,
                        channels: 2,
                    },
                ]),
                headroom_db: 4.5,
                survey: None,
                updated_at: None,
            }),
            calls: Mutex::new(Vec::new()),
            captured: Mutex::new(None),
            ready: Mutex::new(Vec::new()),
            stream_events: Mutex::new(Vec::new()),
            left: Mutex::new(Vec::new()),
            survey: true,
        })
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl RemoteBackend for TestBackend {
    fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    fn set_volume(&self, volume: f64) -> Result<(), BackendError> {
        self.state.lock().unwrap().volume = volume;
        self.calls
            .lock()
            .unwrap()
            .push(format!("set_volume:{volume}"));
        Ok(())
    }

    fn set_mute(&self, mute: bool) -> Result<(), BackendError> {
        self.state.lock().unwrap().mute = mute;
        self.calls.lock().unwrap().push(format!("set_mute:{mute}"));
        Ok(())
    }

    fn set_correction(&self, enabled: bool) -> Result<(), BackendError> {
        self.state.lock().unwrap().correction_enabled = enabled;
        self.calls
            .lock()
            .unwrap()
            .push(format!("set_correction:{enabled}"));
        Ok(())
    }

    fn bypass_hold(&self) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        // Never clears correction_enabled.
        state.bypassed = state.correction_enabled;
        self.calls.lock().unwrap().push("bypass_hold".to_string());
        Ok(())
    }

    fn bypass_release(&self) -> Result<(), BackendError> {
        self.state.lock().unwrap().bypassed = false;
        self.calls
            .lock()
            .unwrap()
            .push("bypass_release".to_string());
        Ok(())
    }

    fn switch_profile(&self, profile_id: &str) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        let profile = state
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .cloned()
            .ok_or_else(|| nf_remote_server::profile_not_available(profile_id))?;
        state.active_profile_id = Some(profile.id.clone());
        state.correction_enabled = profile.correction_enabled;
        self.calls
            .lock()
            .unwrap()
            .push(format!("switch_profile:{profile_id}"));
        Ok(())
    }

    fn switch_output(&self, device_id: &str) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        let output = state
            .outputs
            .as_ref()
            .and_then(|outputs| outputs.iter().find(|output| output.device_id == device_id))
            .cloned()
            .ok_or_else(|| output_not_available(device_id))?;
        state.output = Some(output);
        self.calls
            .lock()
            .unwrap()
            .push(format!("switch_output:{device_id}"));
        Ok(())
    }

    fn accept_phone_log(&self, text: &str) -> Result<(), BackendError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("phone_log:{}", text.len()));
        Ok(())
    }

    fn join_survey(
        &self,
        _device_id: &str,
        survey_id: Option<&str>,
        _role: SurveyRole,
    ) -> Result<SurveySession, BackendError> {
        if !self.survey {
            return Err(BackendError::survey_not_active());
        }
        let survey_id = survey_id.unwrap_or("srv_test");
        if survey_id != "srv_test" {
            return Err(BackendError::survey_not_active());
        }
        let status = SurveyStatus {
            survey_id: survey_id.to_string(),
            point_index: 1,
            point_count: 3,
            role: SurveyRole::PhoneMic,
        };
        Ok(SurveySession {
            status,
            guidance: guidance(survey_id, 1),
            capture_request: Some(CaptureRequest {
                survey_id: survey_id.to_string(),
                point_id: "pt_001".to_string(),
                duration_ms: 1000,
                sample_rate_hz: CAPTURE_SAMPLE_RATE_HZ,
                channels: 1,
                encoding: SampleEncoding::F32le,
                max_chunk_bytes: 65_536,
                output_route: None,
            }),
        })
    }

    fn capture_ready(&self, survey_id: &str, point_id: &str) -> Result<(), BackendError> {
        if !self.survey {
            return Err(BackendError::survey_not_active());
        }
        if survey_id != "srv_test" || point_id != "pt_001" {
            return Err(BackendError::capture_rejected(
                "That point is not the current capture request.",
            ));
        }
        self.ready
            .lock()
            .unwrap()
            .push((survey_id.to_string(), point_id.to_string()));
        Ok(())
    }

    fn capture_complete(&self, capture: CapturedPoint) -> Result<CaptureOutcome, BackendError> {
        *self.captured.lock().unwrap() = Some(capture.clone());
        Ok(CaptureOutcome {
            result: CaptureResult {
                survey_id: capture.survey_id.clone(),
                point_id: capture.point_id.clone(),
                accepted: true,
                reason: None,
                warning: None,
                metrics: nf_remote_proto::CaptureMetrics {
                    snr_db: 42.0,
                    drift_ms: 0.0,
                    drift_ppm: None,
                    position_uncertainty_m: 0.1,
                },
                uncertainty: nf_remote_proto::UncertaintyDelta {
                    before_radius_m: 0.4,
                    after_radius_m: 0.1,
                    improved_pct: 75.0,
                },
                response_preview: None,
            },
            guidance: None,
            capture_request: None,
            ended: None,
        })
    }

    fn mic_stream_started(&self, survey_id: &str, stream_no: u32) {
        self.stream_events
            .lock()
            .unwrap()
            .push(format!("started:{survey_id}:{stream_no}"));
    }

    fn mic_stream_chunk(&self, chunk: MicStreamChunk) {
        self.stream_events.lock().unwrap().push(format!(
            "chunk:{}:{}:{}:{}:{}",
            chunk.stream_no,
            chunk.first_sample,
            chunk.gap_samples,
            chunk.samples.len(),
            chunk.final_frame
        ));
    }

    fn mic_stream_ended(&self, survey_id: &str, stream_no: u32, reason: &str) {
        self.stream_events
            .lock()
            .unwrap()
            .push(format!("ended:{survey_id}:{stream_no}:{reason}"));
    }

    fn phone_left(&self, survey_id: &str) {
        self.left.lock().unwrap().push(survey_id.to_string());
    }

    fn motion_state(&self, survey_id: &str, still: bool) {
        self.stream_events
            .lock()
            .unwrap()
            .push(format!("motion:{survey_id}:{still}"));
    }

    fn remote_action(
        &self,
        survey_id: &str,
        action: nf_remote_proto::RemoteActionId,
        value: Option<&serde_json::Value>,
    ) -> Result<(), BackendError> {
        self.stream_events.lock().unwrap().push(format!(
            "action:{survey_id}:{action:?}:{}",
            value.map(|value| value.to_string()).unwrap_or_default()
        ));
        Ok(())
    }
}

fn guidance(survey_id: &str, point_index: u32) -> PositionGuidance {
    PositionGuidance {
        survey_id: survey_id.to_string(),
        point_index,
        point_count: 3,
        next_point: MapPoint {
            id: "pt_001".to_string(),
            label: "1".to_string(),
            x_m: 1.5,
            y_m: 1.0,
            status: PointStatus::Current,
            uncertainty_radius_m: Some(0.4),
        },
        map: nf_remote_proto::SurveyMap {
            width_m: 5.0,
            height_m: 4.0,
            speakers: vec![
                MapSpeaker {
                    id: "spk_l".to_string(),
                    label: "L".to_string(),
                    x_m: 1.0,
                    y_m: 0.8,
                },
                MapSpeaker {
                    id: "spk_r".to_string(),
                    label: "R".to_string(),
                    x_m: 4.0,
                    y_m: 0.8,
                },
            ],
            seat: MapSeat { x_m: 2.5, y_m: 3.0 },
            points: vec![MapPoint {
                id: "pt_001".to_string(),
                label: "1".to_string(),
                x_m: 1.5,
                y_m: 1.0,
                status: PointStatus::Current,
                uncertainty_radius_m: Some(0.4),
            }],
        },
        uncertainty: Uncertainty {
            radius_m: 0.4,
            improved_pct: None,
        },
        guidance: Guidance {
            action: GuidanceAction::Move,
            direction_deg: Some(90.0),
            distance_m: Some(0.3),
            text: "Move 30 cm right".to_string(),
        },
        level: None,
    }
}

async fn start_server(label: &str) -> (Arc<RemoteServer>, Arc<TestBackend>, PathBuf) {
    start_server_with_keepalive(label, Duration::from_secs(10), Duration::from_secs(30)).await
}

async fn start_server_with_keepalive(
    label: &str,
    ping_interval: Duration,
    idle_timeout: Duration,
) -> (Arc<RemoteServer>, Arc<TestBackend>, PathBuf) {
    let dir = temp_dir(label);
    let mut config = RemoteServerConfig::loopback_for_tests(&dir);
    config.desktop_name = "Studio Mac".to_string();
    config.app_version = "0.1.0".to_string();
    config.advertised_host = Some("127.0.0.1".to_string());
    config.ping_interval = ping_interval;
    config.idle_timeout = idle_timeout;
    let backend = TestBackend::new();
    let server = RemoteServer::start(config, backend.clone()).await.unwrap();
    (server, backend, dir)
}

async fn connect(server: &RemoteServer, pin: &str) -> Result<Socket, String> {
    connect_to(server.local_addr(), pin).await
}

async fn connect_to(addr: SocketAddr, pin: &str) -> Result<Socket, String> {
    let tcp = TcpStream::connect(addr)
        .await
        .map_err(|error| error.to_string())?;
    let config = pinned_client_config(pin).map_err(|error| error.to_string())?;
    let connector = TlsConnector::from(Arc::new(config));
    let name =
        rustls::pki_types::ServerName::try_from("127.0.0.1").map_err(|error| error.to_string())?;
    let tls = connector
        .connect(name, tcp)
        .await
        .map_err(|error| format!("TLS: {error}"))?;
    let request = format!("wss://127.0.0.1:{}/v1", addr.port())
        .into_client_request()
        .map_err(|error| error.to_string())?;
    let (socket, _) = client_async(request, tls)
        .await
        .map_err(|error| format!("WebSocket: {error}"))?;
    Ok(socket)
}

async fn send(socket: &mut Socket, id: &str, body: MessageBody) {
    let message = Message::new(id, body);
    let text = message.to_json().expect("outgoing message validates");
    socket
        .send(WsMessage::Text(text.into()))
        .await
        .expect("send");
}

async fn receive(socket: &mut Socket) -> Message {
    loop {
        let next = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("receive timeout")
            .expect("socket closed")
            .expect("frame");
        match next {
            WsMessage::Text(text) => {
                return Message::parse_json(text.as_str()).expect("server message validates");
            }
            // Keepalive frames can arrive between messages on a busy machine.
            WsMessage::Ping(_) | WsMessage::Pong(_) => {}
            other => panic!("expected a text frame, got {other:?}"),
        }
    }
}

async fn receive_ack(socket: &mut Socket, request_type: &str) -> Message {
    for _ in 0..12 {
        let message = receive(socket).await;
        if let MessageBody::Ack(ack) = &message.body {
            if ack.request_type == request_type {
                return message;
            }
        }
    }
    panic!("never received ack for {request_type}");
}

async fn receive_type(socket: &mut Socket, type_name: &str) -> Message {
    for _ in 0..12 {
        let message = receive(socket).await;
        if message.body.type_name() == type_name {
            return message;
        }
    }
    panic!("never received {type_name}");
}

/// Pair, authenticate with `capabilities` and join `srv_test`.
async fn joined_phone(
    server: &RemoteServer,
    capabilities: Vec<nf_remote_proto::Capability>,
) -> (Socket, Vec<nf_remote_proto::Capability>) {
    let ticket = server.start_pairing().expect("pairing armed");
    let mut socket = connect(server, &server.pin())
        .await
        .expect("pinned TLS connect");
    let mut hello = test_hello();
    hello.capabilities = capabilities;
    send(&mut socket, "c-1", MessageBody::Hello(hello)).await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut socket,
        "c-2",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(ticket.token),
            code: None,
            device_name: None,
        }),
    )
    .await;
    let session = match receive(&mut socket).await.body {
        MessageBody::AuthOk(ok) => ok.capabilities,
        other => panic!("expected auth_ok, got {other:?}"),
    };
    send(
        &mut socket,
        "c-3",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    receive_ack(&mut socket, "survey_join").await;
    (socket, session)
}

/// Wait until the backend has `count` stream events and return them.
async fn stream_events(backend: &TestBackend, count: usize) -> Vec<String> {
    for _ in 0..400 {
        let events = backend.stream_events.lock().unwrap().clone();
        if events.len() >= count {
            return events;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("stream events: {:?}", backend.stream_events.lock().unwrap());
}

fn frame(stream_no: u32, first_sample: u64, len: usize, final_frame: bool) -> WsMessage {
    let bytes = MicFrame {
        stream_no,
        final_frame,
        first_sample,
        captured_at_unix_ms: 0,
        samples: vec![0.25; len],
    }
    .encode();
    WsMessage::Binary(bytes.into())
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

#[tokio::test]
async fn pair_control_and_three_chunk_capture_round_trip() {
    let (server, backend, dir) = start_server("round-trip").await;
    let ticket = server.start_pairing().expect("pairing armed");
    assert_eq!(ticket.code.len(), 6);
    assert!(ticket.code.bytes().all(|byte| byte.is_ascii_digit()));
    assert!(ticket.token.len() >= 43);
    let uri = server.pairing_uri(&ticket);
    assert!(uri.starts_with("neutrafi://pair?v=1&host=127.0.0.1&port="));
    assert!(uri.contains("fp=sha256%3A"));

    let mut socket = connect(&server, &server.pin())
        .await
        .expect("pinned TLS connect");

    send(
        &mut socket,
        "c-1",
        MessageBody::Hello(nf_remote_proto::Hello {
            client_name: "Test Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: nf_remote_proto::Platform::Other,
            capabilities: vec![
                nf_remote_proto::Capability::Control,
                nf_remote_proto::Capability::SurveyMic,
            ],
        }),
    )
    .await;
    let hello_ack = receive(&mut socket).await;
    match hello_ack.body {
        MessageBody::HelloAck(ack) => {
            assert_eq!(ack.protocol_version, PROTOCOL_VERSION);
            assert_eq!(ack.desktop_name, "Studio Mac");
            assert!(ack
                .auth_methods
                .contains(&nf_remote_proto::AuthMethod::PairingToken));
            assert!(ack
                .capabilities
                .contains(&nf_remote_proto::Capability::SwitchOutput));
        }
        other => panic!("expected hello_ack, got {other:?}"),
    }

    send(
        &mut socket,
        "c-2",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(ticket.token.clone()),
            code: None,
            device_name: Some("Test Phone".to_string()),
        }),
    )
    .await;
    let auth_ok = receive(&mut socket).await;
    match auth_ok.body {
        MessageBody::AuthOk(ack) => {
            assert!(
                ack.pairing_token.is_some(),
                "first pairing returns a long-lived token"
            );
            assert!(ack.expires_in_sec >= 60);
        }
        other => panic!("expected auth_ok, got {other:?}"),
    }
    let initial = receive(&mut socket).await;
    match initial.body {
        MessageBody::State(state) => {
            assert_eq!(state.volume, 50.0);
            assert!(state.seq >= 1);
        }
        other => panic!("expected state, got {other:?}"),
    }
    assert_eq!(server.devices().unwrap().len(), 1);

    send(
        &mut socket,
        "c-3",
        MessageBody::SetVolume(SetVolume { volume: 68.0 }),
    )
    .await;
    let ack = receive(&mut socket).await;
    match ack.body {
        MessageBody::Ack(ack) => {
            assert_eq!(ack.reply_to, "c-3");
            assert_eq!(ack.request_type, "set_volume");
            assert!(ack.ok);
        }
        other => panic!("expected ack, got {other:?}"),
    }
    let state = receive(&mut socket).await;
    match state.body {
        MessageBody::State(state) => assert_eq!(state.volume, 68.0),
        other => panic!("expected state, got {other:?}"),
    }
    assert!(backend.calls().contains(&"set_volume:68".to_string()));

    send(
        &mut socket,
        "c-4",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    let join_ack = receive(&mut socket).await;
    assert!(matches!(join_ack.body, MessageBody::Ack(_)));
    let guidance = receive_type(&mut socket, "position_guidance").await;
    match guidance.body {
        MessageBody::PositionGuidance(guidance) => {
            assert_eq!(guidance.point_index, 1);
            assert_eq!(guidance.guidance.text, "Move 30 cm right");
        }
        other => panic!("expected guidance, got {other:?}"),
    }
    let request = receive_type(&mut socket, "capture_request").await;
    let request = match request.body {
        MessageBody::CaptureRequest(request) => request,
        other => panic!("expected capture_request, got {other:?}"),
    };
    assert_eq!(request.sample_rate_hz, 48_000);

    // Three contiguous chunks, each with a sine and a per-chunk SHA-256.
    let chunks: Vec<Vec<f32>> = (0..3)
        .map(|chunk| {
            (0..16_000)
                .map(|index| {
                    let t = (chunk * 16_000 + index) as f32 / 48_000.0;
                    (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.2
                })
                .collect()
        })
        .collect();
    let mut all_bytes = Vec::new();
    for (sequence, chunk) in chunks.iter().enumerate() {
        let bytes = float_bytes(chunk);
        all_bytes.extend_from_slice(&bytes);
        send(
            &mut socket,
            &format!("c-up-{sequence}"),
            MessageBody::CaptureUpload(CaptureUpload {
                survey_id: "srv_test".to_string(),
                point_id: "pt_001".to_string(),
                sequence: sequence as u64,
                sample_count: chunk.len() as u32,
                pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                sha256: sha256_hex(&bytes),
                final_chunk: sequence == 2,
                captured_at_ms: None,
            }),
        )
        .await;
    }
    let upload_ack = receive_ack(&mut socket, "capture_upload").await;
    assert!(matches!(upload_ack.body, MessageBody::Ack(_)));
    let result = receive_type(&mut socket, "capture_result").await;
    match result.body {
        MessageBody::CaptureResult(result) => {
            assert!(result.accepted);
            assert_eq!(result.survey_id, "srv_test");
        }
        other => panic!("expected capture_result, got {other:?}"),
    }
    let captured = backend
        .captured
        .lock()
        .unwrap()
        .clone()
        .expect("capture reached backend");
    assert_eq!(captured.samples.len(), 48_000);
    assert_eq!(captured.sha256, sha256_hex(&all_bytes));
    assert_eq!(
        sha256_hex(&float_bytes(&captured.samples)),
        sha256_hex(&all_bytes),
        "reassembled f32 samples are byte-identical"
    );

    let _ = receive_type(&mut socket, "state").await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn five_wrong_codes_invalidate_the_pairing_session() {
    let (server, _backend, dir) = start_server("wrong-code").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let wrong = if ticket.code == "000000" {
        "111111"
    } else {
        "000000"
    };
    let mut socket = connect(&server, &server.pin())
        .await
        .expect("pinned TLS connect");
    send(
        &mut socket,
        "c-1",
        MessageBody::Hello(nf_remote_proto::Hello {
            client_name: "Guess Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: nf_remote_proto::Platform::Other,
            capabilities: vec![],
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));

    for attempt in 0..5 {
        send(
            &mut socket,
            &format!("c-auth-{attempt}"),
            MessageBody::Auth(nf_remote_proto::Auth {
                method: nf_remote_proto::AuthMethod::PairingCode,
                token: None,
                code: Some(wrong.to_string()),
                device_name: None,
            }),
        )
        .await;
        let error = receive(&mut socket).await;
        match error.body {
            MessageBody::Error(error) => {
                assert_eq!(error.code, ErrorCode::PairingInvalid);
                assert!(!error.retryable);
                assert!(error.message.len() < 300);
            }
            other => panic!("expected pairing_invalid, got {other:?}"),
        }
    }
    assert!(
        server.pairing_status().is_none(),
        "session burned after five failures"
    );
    assert!(server.devices().unwrap().is_empty());

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn leaving_the_survey_from_the_phone_ends_the_stream_and_stops_waiting() {
    use nf_remote_proto::Capability;
    let (server, backend, _dir) = start_server("survey-leave").await;
    let (mut socket, _session) = joined_phone(
        &server,
        vec![
            Capability::Control,
            Capability::SurveyMic,
            Capability::MicStream,
        ],
    )
    .await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request stream");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    send(
        &mut socket,
        "s-1",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("started:srv_test:{stream_no}")
    );

    send(
        &mut socket,
        "l-1",
        MessageBody::SurveyLeave(nf_remote_proto::SurveyLeave {}),
    )
    .await;
    receive_ack(&mut socket, "survey_leave").await;
    assert_eq!(server.joined_phones(), 0);
    assert_eq!(
        stream_events(&backend, 2).await[1],
        format!("ended:srv_test:{stream_no}:disconnected")
    );
    assert_eq!(backend.left.lock().unwrap().as_slice(), ["srv_test"]);

    // The socket stays open for control commands.
    send(
        &mut socket,
        "c-1",
        MessageBody::SetVolume(SetVolume { volume: 42.0 }),
    )
    .await;
    let ack = receive_ack(&mut socket, "set_volume").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    assert!(backend.calls().contains(&"set_volume:42".to_string()));
}

#[tokio::test]
async fn a_wrong_or_missing_pin_is_rejected_before_any_message() {
    let (server, _backend, dir) = start_server("pin").await;
    let wrong_pin = format!("sha256:{}", "0".repeat(64));
    let result = connect(&server, &wrong_pin).await;
    assert!(
        result.is_err(),
        "a non-matching leaf pin must fail the TLS handshake"
    );
    let exposes = format!("{:?}", result.err().unwrap());
    assert!(exposes.contains("TLS"), "unexpected error: {exposes}");

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn capture_ready_starts_playback_and_the_upload_still_completes() {
    let (server, backend, dir) = start_server("capture-ready").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut socket = connect(&server, &server.pin())
        .await
        .expect("pinned TLS connect");
    send(
        &mut socket,
        "c-1",
        MessageBody::Hello(nf_remote_proto::Hello {
            client_name: "Test Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: nf_remote_proto::Platform::Other,
            capabilities: vec![
                nf_remote_proto::Capability::Control,
                nf_remote_proto::Capability::SurveyMic,
            ],
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut socket,
        "c-2",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(ticket.token),
            code: None,
            device_name: None,
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::AuthOk(_)
    ));
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::State(_)
    ));
    send(
        &mut socket,
        "c-3",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::Ack(_)
    ));
    assert!(matches!(
        receive_type(&mut socket, "position_guidance").await.body,
        MessageBody::PositionGuidance(_)
    ));
    assert!(matches!(
        receive_type(&mut socket, "capture_request").await.body,
        MessageBody::CaptureRequest(_)
    ));

    // The phone starts recording and tells the desktop it may play the sweep.
    send(
        &mut socket,
        "c-4",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: "srv_test".to_string(),
            point_id: "pt_001".to_string(),
            captured_at_ms: Some(1_790_000_000_123),
        }),
    )
    .await;
    let ready_ack = receive_ack(&mut socket, "capture_ready").await;
    assert!(matches!(ready_ack.body, MessageBody::Ack(_)));
    assert_eq!(
        backend.ready.lock().unwrap().as_slice(),
        &[("srv_test".to_string(), "pt_001".to_string())]
    );

    // A wrong point is refused rather than starting a second sweep.
    send(
        &mut socket,
        "c-5",
        MessageBody::CaptureReady(CaptureReady {
            survey_id: "srv_test".to_string(),
            point_id: "pt_002".to_string(),
            captured_at_ms: None,
        }),
    )
    .await;
    let rejected = receive(&mut socket).await;
    match rejected.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::CaptureRejected),
        other => panic!("expected capture_rejected, got {other:?}"),
    }

    let samples = vec![0.0_f32; 48_000];
    let all_bytes = float_bytes(&samples);
    let chunk_samples = 16_000;
    for (sequence, chunk) in samples.chunks(chunk_samples).enumerate() {
        let bytes = float_bytes(chunk);
        send(
            &mut socket,
            &format!("c-up-{sequence}"),
            MessageBody::CaptureUpload(CaptureUpload {
                survey_id: "srv_test".to_string(),
                point_id: "pt_001".to_string(),
                sequence: sequence as u64,
                sample_count: chunk.len() as u32,
                pcm_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                sha256: sha256_hex(&bytes),
                final_chunk: sequence == 2,
                captured_at_ms: None,
            }),
        )
        .await;
    }
    let upload_ack = receive_ack(&mut socket, "capture_upload").await;
    assert!(matches!(upload_ack.body, MessageBody::Ack(_)));
    let result = receive_type(&mut socket, "capture_result").await;
    assert!(matches!(
        result.body,
        MessageBody::CaptureResult(CaptureResult { accepted: true, .. })
    ));
    let captured = backend
        .captured
        .lock()
        .unwrap()
        .clone()
        .expect("capture reached the backend");
    assert_eq!(captured.samples.len(), 48_000);
    assert_eq!(captured.sha256, sha256_hex(&all_bytes));

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn survey_ended_is_a_valid_server_event() {
    // Keeps the `SurveyEndReason` import exercised by a validation check; the
    // server only emits survey_ended when a backend asks for it in a future
    // iteration.
    let message = Message::new(
        "s-1",
        MessageBody::SurveyEnded(nf_remote_proto::SurveyEnded {
            survey_id: "srv_test".to_string(),
            reason: SurveyEndReason::Completed,
        }),
    );
    assert!(message.to_json().is_ok());
}

fn test_hello() -> nf_remote_proto::Hello {
    nf_remote_proto::Hello {
        client_name: "Test Phone".to_string(),
        client_version: "1.0.0".to_string(),
        platform: nf_remote_proto::Platform::Other,
        capabilities: vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::SurveyMic,
        ],
    }
}

/// Poll the live registry; the server updates it on its own task.
async fn wait_for_live(server: &RemoteServer, expected: usize) {
    for _ in 0..300 {
        if server.live_connections().connections == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "live connections never reached {expected}: {:?}",
        server.live_connections()
    );
}

/// Authenticate a socket with a pairing token and return the auth_ok token.
async fn authenticate(socket: &mut Socket, token: &str) -> Option<String> {
    send(socket, "h-1", MessageBody::Hello(test_hello())).await;
    receive(socket).await;
    send(
        socket,
        "a-1",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(token.to_string()),
            code: None,
            device_name: Some("Test Phone".to_string()),
        }),
    )
    .await;
    match receive(socket).await.body {
        MessageBody::AuthOk(ack) => ack.pairing_token,
        other => panic!("expected auth_ok, got {other:?}"),
    }
}

/// Pair a phone with `name`, consume `hello_ack`, `auth_ok` and the initial
/// `state`, and return the socket, device id and session token.
async fn pair_phone(
    server: &RemoteServer,
    ticket: &nf_remote_server::PairingTicket,
    name: &str,
    capabilities: Vec<nf_remote_proto::Capability>,
) -> (Socket, String, String, String) {
    let mut socket = connect(server, &server.pin()).await.expect("connect");
    let mut hello = test_hello();
    hello.capabilities = capabilities;
    send(&mut socket, "h-1", MessageBody::Hello(hello)).await;
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut socket,
        "a-1",
        MessageBody::Auth(nf_remote_proto::Auth {
            method: nf_remote_proto::AuthMethod::PairingToken,
            token: Some(ticket.token.clone()),
            code: None,
            device_name: Some(name.to_string()),
        }),
    )
    .await;
    let (session_token, pairing_token) = match receive(&mut socket).await.body {
        MessageBody::AuthOk(ack) => (
            ack.session_token,
            ack.pairing_token.expect("first pairing returns a token"),
        ),
        other => panic!("expected auth_ok, got {other:?}"),
    };
    assert!(matches!(
        receive(&mut socket).await.body,
        MessageBody::State(_)
    ));
    let device_id = server
        .devices()
        .unwrap()
        .into_iter()
        .find(|device| device.label == name)
        .expect("paired device row")
        .id;
    (socket, device_id, session_token, pairing_token)
}

/// Wait up to `limit` until the server closes `socket`.
async fn wait_for_close(socket: &mut Socket, limit: Duration) {
    let closed = tokio::time::timeout(limit, async {
        loop {
            match socket.next().await {
                None | Some(Err(_)) => break,
                Some(Ok(WsMessage::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await
    .is_ok();
    assert!(closed, "socket stayed open past {limit:?}");
}

#[tokio::test]
async fn server_pings_a_quiet_connection_at_the_configured_interval() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server_with_keepalive(
        "keepalive-ping",
        Duration::from_millis(60),
        Duration::from_secs(5),
    )
    .await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _device_id, _session, _pairing) =
        pair_phone(&server, &ticket, "Quiet Phone", vec![Capability::Control]).await;
    let ping = tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            match socket.next().await {
                Some(Ok(WsMessage::Ping(payload))) => break payload,
                Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => {
                    panic!("connection closed before a ping arrived")
                }
                Some(Ok(_)) => {}
            }
        }
    })
    .await
    .expect("server ping arrived");
    assert!(ping.is_empty());
    server.shutdown();
}

#[tokio::test]
async fn a_silent_connection_is_closed_after_the_idle_timeout() {
    use nf_remote_proto::Capability;
    let (server, backend, _dir) = start_server_with_keepalive(
        "keepalive-timeout",
        Duration::from_millis(100),
        Duration::from_secs(1),
    )
    .await;
    let (mut socket, _session) =
        joined_phone(&server, vec![Capability::Control, Capability::SurveyMic]).await;
    assert_eq!(server.joined_phones(), 1);
    // The test client deliberately stops reading, so tungstenite never sends
    // a pong and nothing at all arrives from the phone.
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if server.joined_phones() == 0
                && backend
                    .left
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|survey| survey == "srv_test")
            {
                break true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or(false);
    assert!(closed, "idle connection was not cleaned up");
    assert_eq!(server.joined_phones(), 0);
    wait_for_live(&server, 0).await;
    wait_for_close(&mut socket, Duration::from_secs(1)).await;
    server.shutdown();
}

#[tokio::test]
async fn revoking_a_connected_phone_closes_it_and_stops_commands_and_streams() {
    use nf_remote_proto::Capability;
    let (server, backend, dir) = start_server("revoke-connected").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, device_id, _session_token, _pairing_token) = pair_phone(
        &server,
        &ticket,
        "Phone A",
        vec![
            Capability::Control,
            Capability::SurveyMic,
            Capability::MicStream,
        ],
    )
    .await;
    send(
        &mut phone,
        "j-1",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    receive_ack(&mut phone, "survey_join").await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request stream");
    let request = receive_type(&mut phone, "mic_stream_request").await;
    send(
        &mut phone,
        "s-1",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("started:srv_test:{stream_no}")
    );
    assert_eq!(server.joined_phones(), 1);

    assert!(server.revoke_device(&device_id).unwrap());
    // Sent while revoking: it must never reach the backend.
    let volume = Message::new(
        "c-after-revoke",
        MessageBody::SetVolume(SetVolume { volume: 91.0 }),
    )
    .to_json()
    .unwrap();
    let _ = phone.send(WsMessage::Text(volume.into())).await;
    wait_for_close(&mut phone, Duration::from_secs(1)).await;

    assert!(
        !backend
            .calls()
            .iter()
            .any(|call| call.starts_with("set_volume:")),
        "a revoked phone must not reach the backend: {:?}",
        backend.calls()
    );
    assert_eq!(
        stream_events(&backend, 2).await[1],
        format!("ended:srv_test:{stream_no}:disconnected")
    );
    assert_eq!(server.joined_phones(), 0);
    wait_for_live(&server, 0).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn revoking_an_away_phone_refuses_its_session_token() {
    use nf_remote_proto::{Auth, AuthMethod, Capability};
    let (server, _backend, dir) = start_server("revoke-away").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, device_id, session_token, _pairing_token) =
        pair_phone(&server, &ticket, "Phone Away", vec![Capability::Control]).await;
    phone.close(None).await.expect("close");
    wait_for_live(&server, 0).await;
    assert!(server.revoke_device(&device_id).unwrap());

    let mut again = connect(&server, &server.pin()).await.expect("connect");
    send(&mut again, "h-1", MessageBody::Hello(test_hello())).await;
    assert!(matches!(
        receive(&mut again).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut again,
        "a-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::SessionToken,
            token: Some(session_token),
            code: None,
            device_name: None,
        }),
    )
    .await;
    match receive(&mut again).await.body {
        MessageBody::Error(error) => {
            assert!(matches!(
                error.code,
                ErrorCode::NotAuthenticated | ErrorCode::PairingInvalid
            ));
            assert!(!error.retryable);
        }
        other => panic!("expected a refused session token, got {other:?}"),
    }
    assert_eq!(server.live_connections().connections, 0);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn revoking_one_phone_leaves_another_paired_phone_connected() {
    use nf_remote_proto::Capability;
    let (server, backend, dir) = start_server("revoke-other").await;
    let first = server.start_pairing().expect("first pairing");
    let (mut phone_a, device_a, _, _) =
        pair_phone(&server, &first, "Phone A", vec![Capability::Control]).await;
    let second = server.start_pairing().expect("second pairing");
    let (mut phone_b, device_b, _, _) =
        pair_phone(&server, &second, "Phone B", vec![Capability::Control]).await;
    wait_for_live(&server, 2).await;

    assert!(server.revoke_device(&device_a).unwrap());
    wait_for_close(&mut phone_a, Duration::from_secs(1)).await;
    wait_for_live(&server, 1).await;
    let live = server.live_connections();
    assert!(!live.is_connected(&device_a));
    assert!(live.is_connected(&device_b));

    send(
        &mut phone_b,
        "c-1",
        MessageBody::SetVolume(SetVolume { volume: 37.0 }),
    )
    .await;
    let ack = receive_ack(&mut phone_b, "set_volume").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    assert!(backend.calls().contains(&"set_volume:37".to_string()));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn forgetting_from_the_phone_removes_the_device_and_closes_the_socket() {
    use nf_remote_proto::Capability;
    let (server, _backend, dir) = start_server("forget-from-phone").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, _device_id, _session, _pairing) =
        pair_phone(&server, &ticket, "Phone Gone", vec![Capability::Control]).await;
    send(
        &mut phone,
        "f-1",
        MessageBody::ForgetDevice(nf_remote_proto::ForgetDevice {}),
    )
    .await;
    receive_ack(&mut phone, "forget_device").await;
    wait_for_close(&mut phone, Duration::from_secs(2)).await;
    assert!(server.devices().unwrap().is_empty());
    wait_for_live(&server, 0).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_forgotten_pairing_token_is_refused_at_the_next_sign_in() {
    use nf_remote_proto::{Auth, AuthMethod, Capability};
    let (server, _backend, dir) = start_server("forgotten-token").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, device_id, _session, pairing_token) =
        pair_phone(&server, &ticket, "Phone Old", vec![Capability::Control]).await;
    phone.close(None).await.expect("close");
    wait_for_live(&server, 0).await;
    assert!(server.revoke_device(&device_id).unwrap());

    let mut again = connect(&server, &server.pin()).await.expect("connect");
    send(&mut again, "h-1", MessageBody::Hello(test_hello())).await;
    assert!(matches!(
        receive(&mut again).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut again,
        "a-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some(pairing_token),
            code: None,
            device_name: None,
        }),
    )
    .await;
    match receive(&mut again).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::PairingInvalid);
            assert!(!error.retryable);
        }
        other => panic!("expected pairing_invalid, got {other:?}"),
    }
    assert!(server.devices().unwrap().is_empty());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn live_count_follows_authenticated_sockets_only() {
    let (server, _backend, dir) = start_server("live").await;
    assert_eq!(server.live_connections().connections, 0);
    let ticket = server.start_pairing().expect("pairing armed");

    // A socket that never authenticates is never counted.
    let mut unauthenticated = connect(&server, &server.pin()).await.expect("connect");
    send(
        &mut unauthenticated,
        "h-0",
        MessageBody::Hello(test_hello()),
    )
    .await;
    receive(&mut unauthenticated).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(server.live_connections().connections, 0);

    // First pairing authenticates and counts as one live connection.
    let mut phone = connect(&server, &server.pin()).await.expect("connect");
    let pairing_token = authenticate(&mut phone, &ticket.token)
        .await
        .expect("first pairing returns a long-lived token");
    wait_for_live(&server, 1).await;
    let device_id = server.devices().unwrap()[0].id.clone();
    let snapshot = server.live_connections();
    assert!(snapshot.is_connected(&device_id));
    assert_eq!(snapshot.device_ids, vec![device_id.clone()]);

    // A clean close (close frame) releases it.
    phone.close(None).await.expect("close frame");
    wait_for_live(&server, 0).await;
    assert!(!server.live_connections().is_connected(&device_id));

    // A dropped socket with no close frame releases it too.
    let mut reconnect = connect(&server, &server.pin()).await.expect("connect");
    authenticate(&mut reconnect, &pairing_token).await;
    wait_for_live(&server, 1).await;
    drop(reconnect);
    wait_for_live(&server, 0).await;

    // The unauthenticated socket is still open and still uncounted.
    assert_eq!(server.live_connections().connections, 0);
    drop(unauthenticated);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn switch_output_switches_and_reports_list_changes() {
    use nf_remote_proto::{Auth, AuthMethod, Capability, Hello, Platform};
    let (server, backend, dir) = start_server("switch-output").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut phone = connect(&server, &server.pin()).await.expect("connect");
    send(
        &mut phone,
        "h-1",
        MessageBody::Hello(Hello {
            client_name: "Output Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: Platform::Other,
            capabilities: vec![Capability::Control, Capability::SwitchOutput],
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::HelloAck(ack) => {
            assert!(ack.capabilities.contains(&Capability::SwitchOutput));
        }
        other => panic!("expected hello_ack, got {other:?}"),
    }
    send(
        &mut phone,
        "a-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some(ticket.token),
            code: None,
            device_name: Some("Output Phone".to_string()),
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::AuthOk(ack) => {
            assert!(ack.capabilities.contains(&Capability::SwitchOutput));
        }
        other => panic!("expected auth_ok, got {other:?}"),
    }
    match receive(&mut phone).await.body {
        MessageBody::State(state) => {
            assert_eq!(state.outputs.as_ref().map(|outputs| outputs.len()), Some(2));
        }
        other => panic!("expected state, got {other:?}"),
    }

    // Success: ack, then a state with the new output and the same list.
    send(
        &mut phone,
        "s-1",
        MessageBody::SwitchOutput(SwitchOutput {
            device_id: "dev-b".to_string(),
        }),
    )
    .await;
    let ack = receive_ack(&mut phone, "switch_output").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    match receive_type(&mut phone, "state").await.body {
        MessageBody::State(state) => {
            let output = state.output.expect("switched output");
            assert_eq!(output.device_id, "dev-b");
            assert_eq!(
                state
                    .outputs
                    .unwrap()
                    .iter()
                    .map(|output| output.device_id.as_str())
                    .collect::<Vec<_>>(),
                ["dev-a", "dev-b"]
            );
        }
        other => panic!("expected state, got {other:?}"),
    }
    assert!(backend.calls().contains(&"switch_output:dev-b".to_string()));

    // Unknown device: error, no change, no backend call.
    send(
        &mut phone,
        "s-2",
        MessageBody::SwitchOutput(SwitchOutput {
            device_id: "dev-gone".to_string(),
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::NotAvailable);
            assert!(error.retryable);
            assert_eq!(error.reply_to.as_deref(), Some("s-2"));
            assert_eq!(
                error
                    .details
                    .as_ref()
                    .and_then(|details| details.get("deviceId"))
                    .and_then(|value| value.as_str()),
                Some("dev-gone")
            );
        }
        other => panic!("expected error, got {other:?}"),
    }
    assert_eq!(
        backend
            .state
            .lock()
            .unwrap()
            .output
            .as_ref()
            .map(|output| output.device_id.as_str()),
        Some("dev-b")
    );
    assert!(!backend
        .calls()
        .contains(&"switch_output:dev-gone".to_string()));

    // A list change on the desktop reaches the phone as a fresh state.
    backend.state.lock().unwrap().outputs = Some(vec![
        OutputInfo {
            device_id: "dev-b".to_string(),
            name: "Headphones".to_string(),
            sample_rate_hz: 44_100,
            channels: 2,
        },
        OutputInfo {
            device_id: "dev-c".to_string(),
            name: "Desk Speakers".to_string(),
            sample_rate_hz: 48_000,
            channels: 2,
        },
    ]);
    server.publish_state();
    match receive_type(&mut phone, "state").await.body {
        MessageBody::State(state) => {
            let outputs = state.outputs.expect("outputs list");
            assert_eq!(
                outputs
                    .iter()
                    .map(|output| output.name.as_str())
                    .collect::<Vec<_>>(),
                ["Headphones", "Desk Speakers"]
            );
        }
        other => panic!("expected state, got {other:?}"),
    }

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_desktop_side_change_reaches_an_authenticated_phone() {
    let (server, backend, dir) = start_server("desktop-publish").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut phone = connect(&server, &server.pin()).await.expect("connect");
    authenticate(&mut phone, &ticket.token).await;
    let initial = receive_type(&mut phone, "state").await;

    // A volume key on the Mac changes the backend without a phone command.
    {
        let mut state = backend.state.lock().unwrap();
        state.volume = 31.25;
        state.mute = true;
    }
    server.publish_state();
    let pushed = receive_type(&mut phone, "state").await;
    match (initial.body, pushed.body) {
        (MessageBody::State(before), MessageBody::State(after)) => {
            assert_eq!(after.volume, 31.25);
            assert!(after.mute);
            assert!(after.seq > before.seq);
        }
        other => panic!("expected two states, got {other:?}"),
    }
    assert!(backend.calls().is_empty(), "no phone command was applied");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn mic_stream_frames_reach_the_backend_with_gaps_marked() {
    let (server, backend, _dir) = start_server("mic-stream").await;
    let (mut socket, session) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::SurveyMic,
            nf_remote_proto::Capability::MicStream,
            nf_remote_proto::Capability::Motion,
        ],
    )
    .await;
    assert!(session.contains(&nf_remote_proto::Capability::MicStream));
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    match &request.body {
        MessageBody::MicStreamRequest(body) => {
            assert_eq!(body.stream_no, stream_no);
            assert_eq!(body.frame_samples, 480);
        }
        other => panic!("expected mic_stream_request, got {other:?}"),
    }
    send(
        &mut socket,
        "c-10",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("started:srv_test:{stream_no}")
    );
    socket
        .send(frame(stream_no, 0, 480, false))
        .await
        .expect("send");
    socket
        .send(frame(stream_no, 960, 480, false))
        .await
        .expect("send");
    socket
        .send(frame(stream_no, 1_440, 100, true))
        .await
        .expect("send");
    let events = stream_events(&backend, 5).await;
    assert_eq!(
        events[1..5],
        [
            format!("chunk:{stream_no}:0:0:480:false"),
            format!("chunk:{stream_no}:960:480:480:false"),
            format!("chunk:{stream_no}:1440:0:100:true"),
            format!("ended:srv_test:{stream_no}:final"),
        ]
    );
}

#[tokio::test]
async fn a_silent_mic_stream_times_out() {
    let (server, backend, _dir) = start_server("mic-timeout").await;
    let (mut socket, _) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::MicStream,
        ],
    )
    .await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Level, 960, 30)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    send(
        &mut socket,
        "c-10",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    let stop = receive_type(&mut socket, "mic_stream_stop").await;
    match stop.body {
        MessageBody::MicStreamStop(body) => {
            assert_eq!(body.stream_no, stream_no);
            assert_eq!(body.reason.as_deref(), Some("timeout"));
        }
        other => panic!("expected mic_stream_stop, got {other:?}"),
    }
    assert_eq!(
        stream_events(&backend, 2).await[1],
        format!("ended:srv_test:{stream_no}:timeout")
    );
}

#[tokio::test]
async fn permission_denied_ends_the_mic_stream() {
    let (server, backend, _dir) = start_server("mic-denied").await;
    let (mut socket, _) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::MicStream,
        ],
    )
    .await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    send(
        &mut socket,
        "c-10",
        MessageBody::Error(nf_remote_proto::ErrorPayload {
            code: ErrorCode::PermissionDenied,
            message: "Microphone access is off.".to_string(),
            retryable: false,
            reply_to: Some(request.id.clone()),
            details: None,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("ended:srv_test:{stream_no}:permission_denied")
    );
}

#[tokio::test]
async fn a_phone_without_mic_stream_is_never_asked() {
    let (server, backend, _dir) = start_server("mic-unsupported").await;
    let (_socket, session) =
        joined_phone(&server, vec![nf_remote_proto::Capability::Control]).await;
    assert!(!session.contains(&nf_remote_proto::Capability::MicStream));
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("ended:srv_test:{stream_no}:unsupported")
    );
}

#[tokio::test]
async fn motion_state_reaches_the_backend_and_stray_frames_are_refused() {
    let (server, backend, _dir) = start_server("motion").await;
    let (mut socket, _) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::Motion,
        ],
    )
    .await;
    send(
        &mut socket,
        "c-20",
        MessageBody::MotionState(nf_remote_proto::MotionState {
            survey_id: "srv_test".to_string(),
            still: true,
        }),
    )
    .await;
    assert_eq!(stream_events(&backend, 1).await[0], "motion:srv_test:true");
    socket.send(frame(1, 0, 480, false)).await.expect("send");
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::InvalidArgument),
        other => panic!("expected error, got {other:?}"),
    }
}

#[tokio::test]
async fn request_mic_stream_needs_a_joined_phone() {
    let (server, _backend, _dir) = start_server("mic-nobody").await;
    assert!(server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .is_err());
}

fn remote_view(
    revision: u64,
    view: nf_remote_proto::RemoteViewId,
    actions: Vec<nf_remote_proto::RemoteActionId>,
) -> nf_remote_proto::RemoteView {
    nf_remote_proto::RemoteView {
        survey_id: "srv_test".to_string(),
        revision,
        view,
        actions,
        data: serde_json::json!({}),
    }
}

fn remote_action(revision: u64, action: nf_remote_proto::RemoteActionId) -> MessageBody {
    MessageBody::RemoteAction(nf_remote_proto::RemoteAction {
        survey_id: "srv_test".to_string(),
        revision,
        action,
        value: None,
    })
}

#[tokio::test]
async fn remote_views_reach_the_phone_and_actions_reach_the_backend() {
    use nf_remote_proto::{Capability, RemoteActionId, RemoteViewId};
    let (server, backend, _dir) = start_server("remote-actions").await;
    let (mut socket, session) = joined_phone(
        &server,
        vec![Capability::Control, Capability::RemoteActions],
    )
    .await;
    assert!(session.contains(&Capability::RemoteActions));

    server
        .publish_remote_view(remote_view(
            1,
            RemoteViewId::Measure,
            vec![RemoteActionId::Retry, RemoteActionId::Skip],
        ))
        .expect("view 1");
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => {
            assert_eq!(view.revision, 1);
            assert_eq!(view.view, RemoteViewId::Measure);
        }
        other => panic!("expected remote_view, got {other:?}"),
    }

    send(&mut socket, "c-30", remote_action(1, RemoteActionId::Skip)).await;
    receive_ack(&mut socket, "remote_action").await;
    assert_eq!(stream_events(&backend, 1).await[0], "action:srv_test:Skip:");

    send(&mut socket, "c-31", remote_action(1, RemoteActionId::Apply)).await;
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::NotAvailable),
        other => panic!("expected error, got {other:?}"),
    }

    server
        .publish_remote_view(remote_view(
            2,
            RemoteViewId::Results,
            vec![RemoteActionId::Apply],
        ))
        .expect("view 2");
    assert!(server
        .publish_remote_view(remote_view(2, RemoteViewId::Results, vec![]))
        .is_err());
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => assert_eq!(view.revision, 2),
        other => panic!("expected remote_view, got {other:?}"),
    }
    send(&mut socket, "c-32", remote_action(1, RemoteActionId::Skip)).await;
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::StaleView);
            assert!(error.retryable);
        }
        other => panic!("expected error, got {other:?}"),
    }
    // A stale action redraws the phone from the current view.
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => assert_eq!(view.revision, 2),
        other => panic!("expected remote_view, got {other:?}"),
    }
    assert_eq!(backend.stream_events.lock().unwrap().len(), 1);
}

fn position(survey_id: &str, x_m: f64) -> nf_remote_proto::PositionUpdate {
    nf_remote_proto::PositionUpdate {
        survey_id: survey_id.to_string(),
        x_m,
        y_m: 1.5,
        uncertainty_m: 0.2,
        tracking: nf_remote_proto::Tracking::Ok,
        still: false,
        band: Some(nf_remote_proto::LocateBand::B),
    }
}

/// Read whatever the server sends for `window`, panicking on `type_name`.
async fn assert_no_type(socket: &mut Socket, type_name: &str, window: Duration) {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        match tokio::time::timeout_at(deadline, socket.next()).await {
            Ok(Some(Ok(WsMessage::Text(text)))) => {
                let message = Message::parse_json(text.as_str()).expect("server message validates");
                assert_ne!(
                    message.body.type_name(),
                    type_name,
                    "unexpected {type_name}: {message:?}"
                );
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(_))) | Ok(None) => return,
            Err(_) => return,
        }
    }
}

#[tokio::test]
async fn positions_reach_a_mic_stream_phone() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server("position").await;
    let (mut socket, session) =
        joined_phone(&server, vec![Capability::Control, Capability::MicStream]).await;
    assert!(session.contains(&Capability::MicStream));

    server
        .publish_position(position("srv_test", 1.25))
        .expect("position");
    match receive_type(&mut socket, "position_update").await.body {
        MessageBody::PositionUpdate(update) => {
            assert_eq!(update.survey_id, "srv_test");
            assert_eq!(update.x_m, 1.25);
            assert_eq!(update.y_m, 1.5);
            assert_eq!(update.uncertainty_m, 0.2);
            assert_eq!(update.tracking, nf_remote_proto::Tracking::Ok);
            assert!(!update.still);
            assert_eq!(update.band, Some(nf_remote_proto::LocateBand::B));
        }
        other => panic!("expected position_update, got {other:?}"),
    }
}

#[tokio::test]
async fn a_position_burst_delivers_few_and_the_newest_wins() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server("position-burst").await;
    let (mut socket, _session) =
        joined_phone(&server, vec![Capability::Control, Capability::MicStream]).await;

    let newest = 29.0_f64 * 0.1;
    for index in 0..30 {
        server
            .publish_position(position("srv_test", index as f64 * 0.1))
            .expect("position");
    }
    let deadline = tokio::time::Instant::now() + Duration::from_millis(300);
    let mut received = Vec::new();
    while let Ok(frame) = tokio::time::timeout_at(deadline, socket.next()).await {
        match frame {
            Some(Ok(WsMessage::Text(text))) => {
                let message = Message::parse_json(text.as_str()).expect("server message validates");
                if let MessageBody::PositionUpdate(update) = message.body {
                    received.push(update);
                }
            }
            Some(Ok(_)) => {}
            Some(Err(_)) | None => break,
        }
    }
    assert!(
        (1..=3).contains(&received.len()),
        "expected at most 2 to 3 position_update messages, got {received:?}"
    );
    assert_eq!(received.last().unwrap().x_m, newest);
}

#[tokio::test]
async fn positions_skip_phones_without_mic_stream_or_on_another_survey() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server("position-skip").await;
    let (mut plain, _session) = joined_phone(&server, vec![Capability::Control]).await;
    server
        .publish_position(position("srv_test", 1.0))
        .expect("position");
    assert_no_type(&mut plain, "position_update", Duration::from_millis(400)).await;

    let (mut other, _session) =
        joined_phone(&server, vec![Capability::Control, Capability::MicStream]).await;
    server
        .publish_position(position("srv_other", 2.0))
        .expect("position");
    assert_no_type(&mut other, "position_update", Duration::from_millis(400)).await;
}

#[tokio::test]
async fn an_invalid_position_is_rejected() {
    let (server, _backend, _dir) = start_server("position-invalid").await;
    let mut nan = position("srv_test", 1.0);
    nan.x_m = f64::NAN;
    assert!(matches!(
        server.publish_position(nan),
        Err(ServerError::Position(_))
    ));
    assert!(matches!(
        server.publish_position(position("srv_test", -1.0)),
        Err(ServerError::Position(_))
    ));
    server.clear_position();
}

#[tokio::test]
async fn every_phone_remote_action_parses_and_reaches_the_backend() {
    use nf_remote_proto::{Capability, RemoteAction, RemoteActionId, RemoteViewId};
    let (server, backend, _dir) = start_server("all-actions").await;
    let (mut socket, _session) = joined_phone(
        &server,
        vec![
            Capability::Control,
            Capability::SurveyMic,
            Capability::RemoteActions,
        ],
    )
    .await;
    let actions = vec![
        RemoteActionId::ConfirmSetup,
        RemoteActionId::ChooseArea,
        RemoteActionId::StartCapture,
        RemoteActionId::Retry,
        RemoteActionId::Skip,
        RemoteActionId::StopHere,
        RemoteActionId::Continue,
        RemoteActionId::RemoveSpot,
        RemoteActionId::PickTarget,
        RemoteActionId::FineTune,
        RemoteActionId::SetAddon,
        RemoteActionId::SetStrength,
        RemoteActionId::AbSelect,
        RemoteActionId::BlindAnswer,
        RemoteActionId::KeepPrevious,
        RemoteActionId::Apply,
    ];
    server
        .publish_remote_view(remote_view(1, RemoteViewId::Measure, actions.clone()))
        .expect("view");
    match receive_type(&mut socket, "remote_view").await.body {
        MessageBody::RemoteView(view) => assert_eq!(view.actions, actions),
        other => panic!("expected remote_view, got {other:?}"),
    }

    let cases: Vec<(RemoteActionId, Option<serde_json::Value>)> = vec![
        (RemoteActionId::ConfirmSetup, None),
        (
            RemoteActionId::ChooseArea,
            Some(serde_json::json!({ "area": "sofa" })),
        ),
        (RemoteActionId::StartCapture, None),
        (RemoteActionId::Retry, None),
        (RemoteActionId::Skip, None),
        (RemoteActionId::StopHere, None),
        (RemoteActionId::Continue, None),
        (
            RemoteActionId::RemoveSpot,
            Some(serde_json::json!({ "pointId": "pt_001" })),
        ),
        (
            RemoteActionId::PickTarget,
            Some(serde_json::json!({ "targetId": "saved:0" })),
        ),
        (
            RemoteActionId::FineTune,
            Some(serde_json::json!({ "bassDb": 1.5, "trebleDb": -0.5 })),
        ),
        (
            RemoteActionId::SetAddon,
            Some(serde_json::json!({ "addon": "night", "enabled": true })),
        ),
        (
            RemoteActionId::SetStrength,
            Some(serde_json::json!({ "strength": "normal" })),
        ),
        (
            RemoteActionId::AbSelect,
            Some(serde_json::json!({ "side": "b" })),
        ),
        (
            RemoteActionId::BlindAnswer,
            Some(serde_json::json!({ "trialId": "trial_1", "answer": "y" })),
        ),
        (RemoteActionId::KeepPrevious, None),
        (RemoteActionId::Apply, None),
    ];
    assert_eq!(cases.len(), actions.len());
    for (index, (action, value)) in cases.into_iter().enumerate() {
        let message = Message::new(
            format!("c-action-{index}"),
            MessageBody::RemoteAction(RemoteAction {
                survey_id: "srv_test".to_string(),
                revision: 1,
                action,
                value: value.clone(),
            }),
        );
        let text = message.to_json().expect("remote_action json");
        let parsed = Message::parse_json(&text).expect("Rust parser accepts the action");
        assert_eq!(parsed.body.type_name(), "remote_action");
        socket
            .send(WsMessage::Text(text.into()))
            .await
            .expect("send");
        receive_ack(&mut socket, "remote_action").await;
        let expected = format!(
            "action:srv_test:{action:?}:{}",
            value.map(|value| value.to_string()).unwrap_or_default()
        );
        let events = stream_events(&backend, index + 1).await;
        assert_eq!(
            events.last().map(String::as_str),
            Some(expected.as_str()),
            "action {action:?} reached the backend"
        );
    }
    assert_eq!(backend.stream_events.lock().unwrap().len(), 16);
}

#[tokio::test]
async fn a_phone_without_remote_actions_sees_no_views() {
    use nf_remote_proto::{Capability, RemoteActionId, RemoteViewId};
    let (server, backend, _dir) = start_server("remote-none").await;
    let (mut socket, session) = joined_phone(&server, vec![Capability::Control]).await;
    assert!(!session.contains(&Capability::RemoteActions));
    server
        .publish_remote_view(remote_view(
            1,
            RemoteViewId::Measure,
            vec![RemoteActionId::Skip],
        ))
        .expect("view");
    tokio::time::sleep(Duration::from_millis(600)).await;
    send(&mut socket, "c-40", remote_action(1, RemoteActionId::Skip)).await;
    for _ in 0..12 {
        let message = receive(&mut socket).await;
        assert_ne!(message.body.type_name(), "remote_view");
        if let MessageBody::Error(error) = message.body {
            assert_eq!(error.code, ErrorCode::NotAvailable);
            assert!(backend.stream_events.lock().unwrap().is_empty());
            return;
        }
    }
    panic!("never received the not_available error");
}

#[tokio::test]
async fn phone_log_reaches_the_backend_only_from_a_paired_phone() {
    use nf_remote_proto::Capability;
    let (server, backend, _dir) = start_server("phone-log").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, _, _, _) = pair_phone(
        &server,
        &ticket,
        "Log Phone",
        vec![Capability::Control, Capability::PhoneLog],
    )
    .await;
    let text = "2026-12-19T10:00:00.000Z info pair.started\n".to_string();
    let length = text.len();
    send(
        &mut phone,
        "l-1",
        MessageBody::PhoneLog(nf_remote_proto::PhoneLog { text }),
    )
    .await;
    let ack = receive_ack(&mut phone, "phone_log").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    assert!(backend.calls().contains(&format!("phone_log:{length}")));
}

#[tokio::test]
async fn phone_log_is_refused_before_pairing_and_when_oversize() {
    let (server, backend, _dir) = start_server("phone-log-refuse").await;
    let mut anonymous = connect(&server, &server.pin()).await.expect("connect");
    send(
        &mut anonymous,
        "l-2",
        MessageBody::PhoneLog(nf_remote_proto::PhoneLog {
            text: "info pair.started".to_string(),
        }),
    )
    .await;
    match receive(&mut anonymous).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::NotAuthenticated);
            assert_eq!(error.reply_to.as_deref(), Some("l-2"));
        }
        other => panic!("expected error, got {other:?}"),
    }

    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, _, _, _) = pair_phone(
        &server,
        &ticket,
        "Big Log Phone",
        vec![nf_remote_proto::Capability::PhoneLog],
    )
    .await;
    // Valid frame size, but over the phone_log text limit: refused by validation.
    let oversize = format!(
        r#"{{"protocol":"neutrafi.remote","version":1,"id":"l-3","type":"phone_log","payload":{{"text":"{}"}}}}"#,
        "x".repeat(nf_remote_proto::MAX_PHONE_LOG_TEXT_BYTES + 1)
    );
    phone
        .send(WsMessage::Text(oversize.into()))
        .await
        .expect("send");
    match receive(&mut phone).await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::InvalidArgument),
        other => panic!("expected error, got {other:?}"),
    }
    assert!(!backend
        .calls()
        .iter()
        .any(|call| call.starts_with("phone_log:")));
}
