//! Shared helpers for the end-to-end NFRP tests.

pub mod backends;
pub mod phone;
#[allow(
    unused_imports,
    reason = "re-exported for the test binaries that use it"
)]
pub use backends::*;
pub use phone::*;

use futures_util::{SinkExt, StreamExt};
use nf_remote_proto::{
    CaptureRequest, CaptureResult, Guidance, GuidanceAction, MapPoint, MapSeat, MapSpeaker,
    Message, MessageBody, MicFrame, OutputInfo, PointStatus, PositionGuidance, ProfileKind,
    ProfileSummary, SampleEncoding, State, SurveyRole, SurveyStatus, Uncertainty,
    CAPTURE_SAMPLE_RATE_HZ,
};
use nf_remote_server::{
    output_not_available, pinned_client_config, BackendError, CaptureOutcome, CapturedPoint,
    MicStreamChunk, RemoteBackend, RemoteServer, RemoteServerConfig, SurveySession,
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

pub type Socket = WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>>;

pub fn temp_dir(label: &str) -> PathBuf {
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

pub struct TestBackend {
    pub(crate) state: Mutex<State>,
    calls: Mutex<Vec<String>>,
    pub(crate) captured: Mutex<Option<CapturedPoint>>,
    pub(crate) ready: Mutex<Vec<(String, String)>>,
    pub(crate) stream_events: Mutex<Vec<String>>,
    pub(crate) left: Mutex<Vec<String>>,
    /// The survey a phone that has not joined may join.
    pub(crate) open_survey: Mutex<Option<SurveyStatus>>,
    status_changes: Mutex<usize>,
    survey: bool,
}

impl TestBackend {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                seq: 0,
                volume: 50.0,
                mute: false,
                neutrafi_enabled: true,
                bypassed: false,
                correction_name: Some("Studio room".into()),
                eq_heard: false,
                processing: Some(true),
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
                effect_state: None,
                effect_message: None,
            }),
            calls: Mutex::new(Vec::new()),
            captured: Mutex::new(None),
            ready: Mutex::new(Vec::new()),
            stream_events: Mutex::new(Vec::new()),
            left: Mutex::new(Vec::new()),
            open_survey: Mutex::new(None),
            status_changes: Mutex::new(0),
            survey: true,
        })
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    pub(crate) fn status_changes(&self) -> usize {
        *self.status_changes.lock().unwrap()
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

    fn set_neutrafi(&self, enabled: bool) -> Result<(), BackendError> {
        self.state.lock().unwrap().neutrafi_enabled = enabled;
        self.calls
            .lock()
            .unwrap()
            .push(format!("set_neutrafi:{enabled}"));
        Ok(())
    }

    fn bypass_hold(&self) -> Result<bool, BackendError> {
        let mut state = self.state.lock().unwrap();
        let started = state.neutrafi_enabled && !state.bypassed;
        // Never clears neutrafi_enabled.
        state.bypassed = state.neutrafi_enabled;
        self.calls.lock().unwrap().push("bypass_hold".to_string());
        Ok(started)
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

    fn open_survey(&self, _device_id: &str) -> Option<SurveyStatus> {
        self.open_survey.lock().unwrap().clone()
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

    fn status_changed(&self) {
        *self.status_changes.lock().unwrap() += 1;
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

pub fn guidance(survey_id: &str, point_index: u32) -> PositionGuidance {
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

pub async fn start_server(label: &str) -> (Arc<RemoteServer>, Arc<TestBackend>, PathBuf) {
    start_server_with_keepalive(label, Duration::from_secs(10), Duration::from_secs(30)).await
}

pub async fn start_server_with_keepalive(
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

pub async fn connect(server: &RemoteServer, pin: &str) -> Result<Socket, String> {
    connect_to(server.local_addr(), pin).await
}

pub async fn connect_to(addr: SocketAddr, pin: &str) -> Result<Socket, String> {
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

pub async fn send(socket: &mut Socket, id: &str, body: MessageBody) {
    let message = Message::new(id, body);
    let text = message.to_json().expect("outgoing message validates");
    socket
        .send(WsMessage::Text(text.into()))
        .await
        .expect("send");
}

pub async fn receive(socket: &mut Socket) -> Message {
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

pub async fn receive_ack(socket: &mut Socket, request_type: &str) -> Message {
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

pub async fn receive_type(socket: &mut Socket, type_name: &str) -> Message {
    for _ in 0..12 {
        let message = receive(socket).await;
        if message.body.type_name() == type_name {
            return message;
        }
    }
    panic!("never received {type_name}");
}

/// Pair, authenticate with `capabilities` and join `srv_test`.
pub async fn joined_phone(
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
pub async fn stream_events(backend: &TestBackend, count: usize) -> Vec<String> {
    for _ in 0..400 {
        let events = backend.stream_events.lock().unwrap().clone();
        if events.len() >= count {
            return events;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("stream events: {:?}", backend.stream_events.lock().unwrap());
}

pub fn frame(stream_no: u32, first_sample: u64, len: usize, final_frame: bool) -> WsMessage {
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

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn float_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}
