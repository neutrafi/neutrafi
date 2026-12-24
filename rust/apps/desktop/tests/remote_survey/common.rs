use super::*;

pub(crate) fn temp_dir(label: &str) -> PathBuf {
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

pub(super) struct TestBackend {
    pub(super) surveys: Arc<SurveyHub>,
    pub(super) state: Mutex<State>,
}

impl TestBackend {
    pub(super) fn new(surveys: Arc<SurveyHub>) -> Self {
        Self {
            surveys,
            state: Mutex::new(State {
                seq: 0,
                volume: 50.0,
                mute: false,
                neutrafi_enabled: true,
                bypassed: false,
                plays: "Nothing to change".into(),
                processing: None,
                active_profile_id: None,
                profiles: vec![],
                output: None,
                outputs: None,
                headroom_db: 4.5,
                survey: None,
                updated_at: None,
                effect_state: None,
                effect_message: None,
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

    fn set_neutrafi(&self, enabled: bool) -> Result<(), BackendError> {
        self.state.lock().unwrap().neutrafi_enabled = enabled;
        Ok(())
    }

    fn bypass_hold(&self) -> Result<bool, BackendError> {
        let mut state = self.state.lock().unwrap();
        let started = state.neutrafi_enabled && !state.bypassed;
        state.bypassed = state.neutrafi_enabled;
        Ok(started)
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

pub(crate) async fn start_server(label: &str) -> (Arc<RemoteServer>, Arc<SurveyHub>, PathBuf) {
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

pub(crate) async fn connect(server: &RemoteServer) -> Socket {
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

pub(crate) async fn send(socket: &mut Socket, id: &str, body: MessageBody) {
    let message = Message::new(id, body);
    socket
        .send(WsMessage::Text(message.to_json().unwrap().into()))
        .await
        .unwrap();
}

pub(super) async fn receive(socket: &mut Socket) -> Message {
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

pub(super) async fn receive_type(socket: &mut Socket, type_name: &str) -> Message {
    for _ in 0..20 {
        let message = receive(socket).await;
        if message.body.type_name() == type_name {
            return message;
        }
    }
    panic!("never received {type_name}");
}

pub(super) async fn pair_and_authenticate(server: &RemoteServer, socket: &mut Socket) {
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

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn float_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

pub(super) fn survey_sweep() -> SweepSettings {
    SweepSettings {
        duration_s: 1.0,
        fade_s: 0.01,
        tail_ms: 500,
        ..SweepSettings::default()
    }
}

pub(super) fn recording_for(sweep: &SweepSettings) -> Vec<f32> {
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

pub(super) const DRAFT: &str = "draft-room";

/// What the survey screen asks for: one spot and channel.
pub(crate) fn ask(point_id: &str, channel: CaptureChannel) -> CaptureAsk {
    CaptureAsk {
        draft_id: DRAFT.to_string(),
        point_id: point_id.to_string(),
        channel,
        label: format!("Spot {point_id}"),
        output_uid: "survey-output".to_string(),
        output_route: vec![if channel == CaptureChannel::Right {
            1
        } else {
            0
        }],
        level_dbfs: -20.0,
        keep_live_processing: false,
    }
}

/// Ask the joined phone for one capture, as `remote_survey_capture` does.
pub(super) fn desktop_request(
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
pub(crate) async fn join(socket: &mut Socket, survey_id: &str) -> u32 {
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
pub(super) async fn assert_no_capture_request(socket: &mut Socket, window: Duration) {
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
pub(crate) async fn requested(socket: &mut Socket) -> CaptureRequest {
    match receive_type(socket, "capture_request").await.body {
        MessageBody::CaptureRequest(request) => request,
        other => panic!("expected capture_request, got {other:?}"),
    }
}

pub(super) async fn upload_recording(
    socket: &mut Socket,
    survey_id: &str,
    point_id: &str,
    recording: &[f32],
) {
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
pub(super) async fn record_requested(socket: &mut Socket, request: &CaptureRequest) {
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
pub(super) async fn record_next(socket: &mut Socket) {
    let request = requested(socket).await;
    record_requested(socket, &request).await;
}

/// A desktop server whose identity and paired devices live in `dir/server`, so
/// a second instance started on the same directory is the same desktop.
pub(super) async fn start_desktop(dir: &std::path::Path, hub: Arc<SurveyHub>) -> Arc<RemoteServer> {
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
pub(super) async fn pair_phone(server: &RemoteServer, socket: &mut Socket) -> AuthOk {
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
pub(super) async fn reauthenticate(socket: &mut Socket, pairing_token: &str) -> AuthOk {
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
pub(super) fn hub_storing_phone_captures(app_data: &std::path::Path) -> Arc<SurveyHub> {
    let hub = SurveyHub::new(app_data);
    let store = Arc::new(CaptureStore::with_root(app_data));
    let sink: PhoneCaptureSink = Arc::new(move |capture| store_phone_capture(&store, capture));
    hub.set_capture_sink(sink);
    hub
}

/// Stop the desktop and wait for its listener to close.
pub(crate) fn stop(server: &RemoteServer) {
    server.shutdown();
    std::thread::sleep(Duration::from_millis(50));
}

#[allow(dead_code)]
pub(super) fn assert_addr(_addr: SocketAddr) {}
