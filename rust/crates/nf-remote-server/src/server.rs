//! The NFRP v1 WebSocket-over-TLS server.
//!
//! One [`RemoteServer`] owns:
//! * the listener, TLS acceptor and mDNS advertisement;
//! * the pairing window and paired-device store;
//! * a broadcast channel that mirrors accepted state mutations to every
//!   authenticated phone.
//!
//! Connections are independent tasks. The server is authoritative: it applies
//! a command through [`RemoteBackend`], acknowledges it, then publishes one new
//! `state` snapshot.

use crate::advertise::{AdvertiseError, Advertisement, AdvertisementConfig};
use crate::backend::{BackendError, CapturedPoint, MicStreamChunk, RemoteBackend};
use crate::config::{self, ConfigError, RemoteServerConfig};
use crate::live::{LiveConnections, LiveGuard, LiveSnapshot};
use crate::pairing::{PairingManager, PairingTicket, VerifyResult};
use crate::rate::{SlidingWindow, TokenBucket};
use crate::store::{
    constant_time_eq, format_unix_ms, now_unix_ms, sha256_hex, DeviceStore, PairedDevice,
    StoreError,
};
use crate::tls::{self, TlsError, TlsIdentity};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use nf_remote_proto::{
    Ack, Auth, AuthMethod, AuthOk, BypassHold, BypassRelease, Capability, CaptureReady,
    CaptureRequest, CaptureUpload, DesktopInfo, ErrorCode, ErrorPayload, Hello, HelloAck, Message,
    MessageBody, MicFrame, MicStreamRequest, MicStreamStop, MotionState, PositionUpdate,
    RemoteAction, RemoteView, SampleEncoding, SetCorrection, SetMute, SetVolume, State,
    StreamPurpose, SurveyJoin, SurveyRole, SurveyStatus, SwitchOutput, SwitchProfile,
    PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch, Notify};
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message as WsMessage};
use tokio_tungstenite::{accept_hdr_async_with_config, WebSocketStream};

/// Maximum control text frame from protocol §11.1.
const MAX_TEXT_BYTES: usize = 256 * 1024;
/// Hard cap for one decoded capture chunk.
const MAX_CAPTURE_BYTES: usize = 128 * 1024;
/// Capture chunks accepted per second per connection.
const CAPTURE_CHUNKS_PER_SEC: f64 = 32.0;
/// Silence on an open mic stream before the desktop stops it (protocol v1.3 §5).
const MIC_STREAM_GAP_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the desktop waits for the phone to answer a `mic_stream_request`.
const MIC_STREAM_ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

struct Inner {
    config: RemoteServerConfig,
    backend: Arc<dyn RemoteBackend>,
    identity: TlsIdentity,
    acceptor: TlsAcceptor,
    devices: DeviceStore,
    pairing: PairingManager,
    advertisement: Mutex<Option<Advertisement>>,
    advertisement_error: Mutex<Option<String>>,
    advertised_host: String,
    state_tx: broadcast::Sender<State>,
    stream_tx: broadcast::Sender<PhoneCommand>,
    /// The latest remote view (protocol v1.3), if the desktop shows one.
    remote_view_tx: watch::Sender<Option<RemoteView>>,
    /// The latest live position (protocol v1.3), while tracking runs.
    position_tx: watch::Sender<Option<PositionUpdate>>,
    seq: AtomicU64,
    message_seq: AtomicU64,
    survey_connections: AtomicU64,
    next_stream_no: AtomicU32,
    shutdown: AtomicBool,
    shutdown_notify: Notify,
    auth_windows: Mutex<HashMap<IpAddr, SlidingWindow>>,
    hello_windows: Mutex<HashMap<IpAddr, SlidingWindow>>,
    sessions: Mutex<HashMap<String, SessionToken>>,
    live: Arc<LiveConnections>,
}

#[derive(Debug, Clone)]
struct SessionToken {
    device_id: String,
    expires_at: Instant,
}

/// A running remote server.
///
/// `start` binds, generates/loads the TLS identity, opens the device store and
/// (optionally) advertises over mDNS. It is always an explicit user action.
pub struct RemoteServer {
    inner: Arc<Inner>,
    local_addr: SocketAddr,
}

impl std::fmt::Debug for RemoteServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RemoteServer")
            .field("local_addr", &self.local_addr)
            .field("pin", &self.pin())
            .finish_non_exhaustive()
    }
}

impl RemoteServer {
    /// Start the server. The caller must stop it with [`RemoteServer::shutdown`]
    /// (or drop the process).
    pub async fn start(
        config: RemoteServerConfig,
        backend: Arc<dyn RemoteBackend>,
    ) -> Result<Arc<Self>, ServerError> {
        config.validate()?;
        tls::install_crypto_provider();

        let bind_ip = config.bind_addr.unwrap_or_else(|| match config.bind {
            config::BindMode::Loopback => IpAddr::from(std::net::Ipv4Addr::LOCALHOST),
            config::BindMode::Lan => config::first_private_ipv4()
                .map(IpAddr::from)
                .unwrap_or_else(|| IpAddr::from(std::net::Ipv4Addr::LOCALHOST)),
            config::BindMode::Any => IpAddr::from(std::net::Ipv4Addr::UNSPECIFIED),
        });
        let listener = TcpListener::bind(SocketAddr::new(bind_ip, config.port)).await?;
        let local_addr = listener.local_addr()?;

        let identity = TlsIdentity::load_or_generate(&config.data_dir, &config::local_ipv4s())?;
        let acceptor = TlsAcceptor::from(identity.server_config()?);
        let devices = DeviceStore::open(&config.data_dir)?;
        let advertised_host = config::advertised_host(&config, local_addr.ip());

        let advertisement = if config.advertise {
            Advertisement::start(AdvertisementConfig {
                desktop_name: config.desktop_name.clone(),
                app_version: config.app_version.clone(),
                port: local_addr.port(),
                path: config.path.clone(),
                fingerprint: format!("sha256:{}", identity.fingerprint_hex()),
            })
            .ok()
        } else {
            None
        };
        let advertisement_error = Mutex::new(None);
        if config.advertise && advertisement.is_none() {
            if let Ok(mut slot) = advertisement_error.lock() {
                *slot = Some("mDNS advertisement could not start".to_string());
            }
        }

        let (state_tx, _) = broadcast::channel(64);
        let inner = Arc::new(Inner {
            pairing: PairingManager::new(config.pairing_window),
            config,
            backend,
            identity,
            acceptor,
            devices,
            advertisement: Mutex::new(advertisement),
            advertisement_error,
            advertised_host,
            state_tx,
            stream_tx: broadcast::channel(16).0,
            remote_view_tx: watch::channel(None).0,
            position_tx: watch::channel(None).0,
            seq: AtomicU64::new(0),
            message_seq: AtomicU64::new(0),
            survey_connections: AtomicU64::new(0),
            next_stream_no: AtomicU32::new(0),
            shutdown: AtomicBool::new(false),
            shutdown_notify: Notify::new(),
            auth_windows: Mutex::new(HashMap::new()),
            hello_windows: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            live: Arc::new(LiveConnections::default()),
        });
        let server = Arc::new(Self { inner, local_addr });
        let accept_server = server.clone();
        tokio::spawn(async move {
            accept_server.accept_loop(listener).await;
        });
        Ok(server)
    }

    /// Bound listener address (port may be ephemeral when configured as 0).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// `sha256:<64 lowercase hex>` pin for the QR/TXT.
    pub fn pin(&self) -> String {
        self.inner.identity.pin()
    }

    /// WebSocket path, normally `/v1`.
    pub fn path(&self) -> &str {
        &self.inner.config.path
    }

    /// Name shown on the phone.
    pub fn desktop_name(&self) -> &str {
        &self.inner.config.desktop_name
    }

    /// Host a phone should use. This is the same value placed in the QR URI.
    pub fn advertised_host(&self) -> &str {
        &self.inner.advertised_host
    }

    /// Arm a new 120 s pairing window and return its code/token.
    ///
    /// Returns [`ServerError::PairingUnavailable`] after 10 sessions in an
    /// hour, or when the OS RNG fails closed.
    pub fn start_pairing(&self) -> Result<PairingTicket, ServerError> {
        let ticket = self
            .inner
            .pairing
            .arm()
            .ok_or(ServerError::PairingUnavailable)?;
        self.update_advertisement(true, self.survey_active());
        Ok(ticket)
    }

    /// Current pairing ticket while the window is open.
    pub fn pairing_status(&self) -> Option<PairingTicket> {
        let ticket = self.inner.pairing.current();
        if ticket.is_none() {
            self.update_advertisement(false, self.survey_active());
        }
        ticket
    }

    /// Whether a pairing window is currently armed.
    pub fn pairing_armed(&self) -> bool {
        self.inner.pairing.is_armed()
    }

    /// Absolute URI the QR encodes (`neutrafi://pair?...`).
    pub fn pairing_uri(&self, ticket: &PairingTicket) -> String {
        let mut uri = format!(
            "neutrafi://pair?v=1&host={}&port={}&fp={}&token={}",
            percent_encode(&self.inner.advertised_host),
            self.local_addr.port(),
            percent_encode(&self.pin()),
            percent_encode(&ticket.token),
        );
        let name = percent_encode(&self.inner.config.desktop_name);
        uri.push_str("&name=");
        uri.push_str(&name);
        uri
    }

    /// Paired devices, without their token hashes.
    pub fn devices(&self) -> Result<Vec<PairedDevice>, ServerError> {
        Ok(self.inner.devices.list()?)
    }

    /// Forget a device. `true` means a row was removed. Its session tokens are
    /// dropped and any open connection is closed on its next tick.
    pub fn revoke_device(&self, id: &str) -> Result<bool, ServerError> {
        let revoked = self.inner.devices.revoke(id)?;
        if let Ok(mut sessions) = self.inner.sessions.lock() {
            sessions.retain(|_, session| session.device_id != id);
        }
        Ok(revoked)
    }

    /// Authenticated phone connections right now. Sockets that have not
    /// completed `auth` are never counted.
    pub fn live_connections(&self) -> LiveSnapshot {
        self.inner.live.snapshot()
    }

    /// Whether mDNS is currently registered.
    pub fn advertised(&self) -> bool {
        self.inner
            .advertisement
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }

    /// Last mDNS failure, for diagnostics. Contains no secrets.
    pub fn advertisement_error(&self) -> Option<String> {
        self.inner
            .advertisement_error
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }

    /// Stop accepting new connections and close the mDNS registration.
    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.shutdown_notify.notify_waiters();
        if let Ok(mut advertisement) = self.inner.advertisement.lock() {
            *advertisement = None;
        }
    }

    async fn accept_loop(self: Arc<Self>, listener: TcpListener) {
        loop {
            tokio::select! {
                _ = self.inner.shutdown_notify.notified() => break,
                accepted = listener.accept() => {
                    let Ok((stream, peer)) = accepted else {
                        continue;
                    };
                    if self.inner.shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    if self.inner.config.lan_only && !config::is_lan_peer(peer.ip()) {
                        drop(stream);
                        continue;
                    }
                    let server = self.clone();
                    tokio::spawn(async move {
                        server.handle_connection(stream, peer).await;
                    });
                }
            }
        }
    }

    #[allow(clippy::result_large_err)] // tungstenite's handshake callback shape
    async fn handle_connection(self: Arc<Self>, stream: TcpStream, peer: SocketAddr) {
        let acceptor = self.inner.acceptor.clone();
        let Ok(Ok(tls)) =
            tokio::time::timeout(Duration::from_secs(10), acceptor.accept(stream)).await
        else {
            return;
        };

        let expected_path = self.inner.config.path.clone();
        let mut websocket_config = WebSocketConfig::default();
        websocket_config.max_message_size = Some(MAX_TEXT_BYTES);
        websocket_config.max_frame_size = Some(MAX_TEXT_BYTES);
        let websocket_config = Some(websocket_config);
        let callback = move |request: &Request, response: Response| {
            if request.headers().contains_key("origin") {
                return Err(rejection(403, "Origin headers are not allowed."));
            }
            if request.uri().path() != expected_path {
                return Err(rejection(404, "Unknown WebSocket path."));
            }
            Ok(response)
        };
        let Ok(websocket) = accept_hdr_async_with_config(tls, callback, websocket_config).await
        else {
            return;
        };
        self.connection_loop(websocket, peer).await;
    }

    async fn connection_loop(
        &self,
        mut websocket: WebSocketStream<TlsStream<TcpStream>>,
        peer: SocketAddr,
    ) {
        let mut state_rx = self.inner.state_tx.subscribe();
        let mut stream_rx = self.inner.stream_tx.subscribe();
        let mut view_rx = self.inner.remote_view_tx.subscribe();
        let mut view_open = true;
        let mut position_rx = self.inner.position_tx.subscribe();
        let mut position_open = true;
        let ping_interval = self.inner.config.ping_interval;
        let idle_timeout = self.inner.config.idle_timeout;
        let mut ping =
            tokio::time::interval_at(tokio::time::Instant::now() + ping_interval, ping_interval);
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut stream_check = tokio::time::interval(Duration::from_millis(250));
        stream_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Positions pace at 100 ms, so at most 10 live dots a second.
        let mut position_check = tokio::time::interval(Duration::from_millis(100));
        position_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut connection = ConnectionState::new();
        let mut last_heard = Instant::now();

        loop {
            if self.inner.shutdown.load(Ordering::SeqCst) {
                let _ = websocket.close(None).await;
                break;
            }
            tokio::select! {
                _ = self.inner.shutdown_notify.notified() => {
                    let _ = websocket.close(None).await;
                    break;
                }
                incoming = websocket.next() => {
                    let Some(incoming) = incoming else { break };
                    last_heard = Instant::now();
                    match incoming {
                        Ok(WsMessage::Text(text)) => {
                            match self.handle_text(&mut websocket, &mut connection, peer, text.as_str()).await {
                                HandleOutcome::Continue => {}
                                HandleOutcome::Close => break,
                            }
                        }
                        Ok(WsMessage::Ping(payload)) => {
                            if websocket.send(WsMessage::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Ok(WsMessage::Close(_)) => break,
                        Ok(WsMessage::Binary(bytes)) => {
                            if let Some(problem) = self.handle_binary(&mut connection, &bytes) {
                                let _ = self.send_error(&mut websocket, None, ErrorCode::InvalidArgument, problem, false, None).await;
                            }
                        }
                        Ok(_) => {}
                        Err(WsError::Capacity(_)) => {
                            let _ = self.send_error(
                                &mut websocket,
                                None,
                                ErrorCode::MessageTooLarge,
                                "That message is larger than the 256 KiB limit.",
                                false,
                                None,
                            ).await;
                            let _ = websocket.close(Some(close_frame(1009, "message too large"))).await;
                            break;
                        }
                        Err(_) => break,
                    }
                }
                changed = state_rx.recv() => {
                    if let Ok(mut state) = changed {
                        if connection.authenticated() {
                            state.survey = connection.joined_status();
                            if state.updated_at.is_none() {
                                state.updated_at = Some(format_unix_ms(now_unix_ms()));
                            }
                            if self.send_message(&mut websocket, MessageBody::State(state)).await.is_err() {
                                break;
                            }
                        }
                    }
                }
                command = stream_rx.recv() => {
                    if let Ok(command) = command {
                        if self.handle_phone_command(&mut websocket, &mut connection, &view_rx, command).await.is_err() {
                            break;
                        }
                    }
                }
                changed = view_rx.changed(), if view_open => {
                    if changed.is_ok() {
                        connection.view_pending = true;
                    } else {
                        view_open = false;
                    }
                }
                changed = position_rx.changed(), if position_open => {
                    if changed.is_ok() {
                        connection.position_pending = true;
                    } else {
                        position_open = false;
                    }
                }
                _ = stream_check.tick() => {
                    if last_heard.elapsed() >= idle_timeout {
                        // Nothing at all came from the phone: a cable pull or a
                        // sleeping radio leaves no close frame.
                        break;
                    }
                    if self.device_revoked(&connection) {
                        let _ = self
                            .send_error(
                                &mut websocket,
                                None,
                                ErrorCode::PairingInvalid,
                                "This phone was removed from the desktop. Pair it again.",
                                false,
                                None,
                            )
                            .await;
                        let _ = websocket
                            .close(Some(close_frame(1000, "device forgotten")))
                            .await;
                        break;
                    }
                    if self.check_stream_timeout(&mut websocket, &mut connection).await.is_err() {
                        break;
                    }
                    // The 250 ms tick also paces remote views to at most 4 per second.
                    if self.send_pending_view(&mut websocket, &mut connection, &view_rx).await.is_err() {
                        break;
                    }
                }
                _ = position_check.tick() => {
                    if self.send_pending_position(&mut websocket, &mut connection, &position_rx).await.is_err() {
                        break;
                    }
                }
                _ = ping.tick() => {
                    if last_heard.elapsed() >= idle_timeout {
                        break;
                    }
                    if websocket.send(WsMessage::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                }
            }
        }

        self.leave_joined_survey(&mut connection, "disconnected");
    }

    /// End what the connection held in the survey: its open mic stream, its
    /// joined count and the desktop's wait for a capture.
    fn leave_joined_survey(&self, connection: &mut ConnectionState, stream_reason: &str) {
        if let Some(stream) = connection.stream.take() {
            self.inner
                .backend
                .mic_stream_ended(&stream.survey_id, stream.stream_no, stream_reason);
        }
        if let Some(joined) = connection.joined.take() {
            let mut previous = self.inner.survey_connections.load(Ordering::SeqCst);
            loop {
                let next = previous.saturating_sub(1);
                match self.inner.survey_connections.compare_exchange(
                    previous,
                    next,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break,
                    Err(actual) => previous = actual,
                }
            }
            if previous <= 1 {
                self.update_advertisement(self.inner.pairing.is_armed(), false);
                // The last joined phone left: a capture it was asked for cannot arrive.
                self.inner.backend.phone_left(&joined.status.survey_id);
            }
        }
    }

    async fn handle_phone_command(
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
                connection.stream = Some(OpenStream {
                    survey_id: survey_id.clone(),
                    stream_no,
                    request_id: request_id.clone(),
                    accepted: false,
                    requested_at: Instant::now(),
                    next_sample: 0,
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
        }
    }

    async fn check_stream_timeout(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
    ) -> Result<(), ()> {
        let Some(stream) = connection.stream.as_ref() else {
            return Ok(());
        };
        if !stream.accepted {
            if stream.requested_at.elapsed() > MIC_STREAM_ANSWER_TIMEOUT {
                let stream = connection.stream.take().ok_or(())?;
                self.inner.backend.mic_stream_ended(
                    &stream.survey_id,
                    stream.stream_no,
                    "no_answer",
                );
            }
            return Ok(());
        }
        if stream.last_frame.elapsed() <= MIC_STREAM_GAP_TIMEOUT {
            return Ok(());
        }
        let stream = connection.stream.take().ok_or(())?;
        self.inner
            .backend
            .mic_stream_ended(&stream.survey_id, stream.stream_no, "timeout");
        self.send_message(
            websocket,
            MessageBody::MicStreamStop(MicStreamStop {
                survey_id: stream.survey_id,
                stream_no: stream.stream_no,
                reason: Some("timeout".to_string()),
            }),
        )
        .await
    }

    /// Send the latest remote view if one is waiting and this phone may see it.
    async fn send_pending_view(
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
    async fn send_pending_position(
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
    async fn handle_remote_action(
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
                Some(_) => self.inner.backend.remote_action(
                    &action.survey_id,
                    action.action,
                    action.value.as_ref(),
                ),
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

    async fn handle_text(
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

    /// The phone's `ack` or `error` reply to a pending `mic_stream_request`.
    fn handle_stream_answer(
        &self,
        connection: &mut ConnectionState,
        body: &MessageBody,
    ) -> Option<HandleOutcome> {
        let stream = connection.stream.as_mut()?;
        if stream.accepted {
            return None;
        }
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

    /// One binary frame from the phone. Returns a user-safe problem to report.
    fn handle_binary(
        &self,
        connection: &mut ConnectionState,
        bytes: &[u8],
    ) -> Option<&'static str> {
        let Some(stream) = connection.stream.as_mut().filter(|stream| stream.accepted) else {
            return Some("Binary frames need an open mic stream.");
        };
        let Ok(frame) = MicFrame::decode(bytes) else {
            return Some("Malformed mic stream frame.");
        };
        if frame.stream_no != stream.stream_no || frame.first_sample < stream.next_sample {
            // Late frames of a stopped stream, or a frame that goes back in time.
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
                let _ = websocket
                    .close(Some(close_frame(1002, "unsupported protocol version")))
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
                    VerifyResult::Expired | VerifyResult::Missing => Err(ServerError::Auth(
                        ErrorCode::PairingExpired,
                        "The pairing code expired. Regenerate it on the desktop.",
                    )),
                    VerifyResult::Invalid | VerifyResult::Burned => Err(ServerError::Auth(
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
                            VerifyResult::Expired => Err(ServerError::Auth(
                                ErrorCode::PairingExpired,
                                "The QR code expired. Generate a new one on the desktop.",
                            )),
                            VerifyResult::Invalid | VerifyResult::Burned => Err(ServerError::Auth(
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
        let mut state = self.inner.backend.state();
        state.seq = self.next_seq();
        state.survey = connection.joined_status();
        if state.updated_at.is_none() {
            state.updated_at = Some(format_unix_ms(now_unix_ms()));
        }
        let _ = self
            .send_message(websocket, MessageBody::State(state))
            .await;
        HandleOutcome::Continue
    }

    async fn handle_command(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        device_id: &str,
        id: String,
        body: MessageBody,
    ) -> HandleOutcome {
        let request_type = body.type_name().to_string();
        let now = Instant::now();
        if !connection.control.allow(now) {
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
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.bypass_hold(),
                )
                .await
            }
            MessageBody::BypassRelease(BypassRelease {}) => {
                self.apply(
                    websocket,
                    connection,
                    &id,
                    &request_type,
                    self.inner.backend.bypass_release(),
                )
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

    async fn apply(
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

    async fn handle_survey_join(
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

    async fn handle_capture_ready(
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

    async fn handle_capture_upload(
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

    /// Send a fresh `state` to every authenticated phone. The desktop calls
    /// this after a change that did not come from a phone command.
    pub fn publish_state(&self) {
        let mut state = self.inner.backend.state();
        state.seq = self.next_seq();
        if state.updated_at.is_none() {
            state.updated_at = Some(format_unix_ms(now_unix_ms()));
        }
        let _ = self.inner.state_tx.send(state);
    }

    /// Ask the phone measuring `survey_id` to stream its mic (protocol v1.3).
    /// Returns the stream number. The backend later hears `mic_stream_started`
    /// or `mic_stream_ended` (for example `unsupported` when the phone did not
    /// offer `mic_stream`, or `no_answer`).
    pub fn request_mic_stream(
        &self,
        survey_id: &str,
        purpose: StreamPurpose,
        frame_samples: u32,
        max_seconds: u32,
    ) -> Result<u32, ServerError> {
        if self.inner.survey_connections.load(Ordering::SeqCst) == 0 {
            return Err(ServerError::MicStream(
                "no phone has joined a survey".to_string(),
            ));
        }
        let mut current_stream_no = self.inner.next_stream_no.load(Ordering::SeqCst);
        let stream_no = loop {
            let next = current_stream_no % 65_535 + 1;
            match self.inner.next_stream_no.compare_exchange(
                current_stream_no,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break next,
                Err(actual) => current_stream_no = actual,
            }
        };
        let request = Message::new(
            "s-check",
            MessageBody::MicStreamRequest(MicStreamRequest {
                survey_id: survey_id.to_string(),
                stream_no,
                purpose,
                sample_rate_hz: nf_remote_proto::MIC_STREAM_SAMPLE_RATE_HZ,
                encoding: SampleEncoding::F32le,
                frame_samples,
                max_seconds,
            }),
        );
        request
            .validate()
            .map_err(|error| ServerError::MicStream(error.to_string()))?;
        let _ = self.inner.stream_tx.send(PhoneCommand::Start {
            survey_id: survey_id.to_string(),
            stream_no,
            purpose,
            frame_samples,
            max_seconds,
        });
        Ok(stream_no)
    }

    /// Stop a mic stream the desktop asked for. The backend hears
    /// `mic_stream_ended` with reason `stopped`.
    pub fn stop_mic_stream(&self, survey_id: &str, stream_no: u32) {
        let _ = self.inner.stream_tx.send(PhoneCommand::Stop {
            survey_id: survey_id.to_string(),
            stream_no,
        });
    }

    /// Phone connections joined to a survey right now.
    pub fn joined_phones(&self) -> u64 {
        self.inner.survey_connections.load(Ordering::SeqCst)
    }

    /// Ask the phone joined to `request.survey_id` to record one capture.
    ///
    /// The desktop leads the survey: a phone never gets a `capture_request`
    /// it did not ask for. Every phone, with or without `remote_actions`,
    /// receives it, so an older phone can still tap to record.
    pub fn request_capture(&self, request: CaptureRequest) -> Result<(), ServerError> {
        Message::new("s-check", MessageBody::CaptureRequest(request.clone()))
            .validate()
            .map_err(|error| ServerError::Capture(error.to_string()))?;
        if self.joined_phones() == 0 {
            return Err(ServerError::Capture(
                "no phone has joined the survey".to_string(),
            ));
        }
        self.inner
            .stream_tx
            .send(PhoneCommand::Capture(request))
            .map(|_| ())
            .map_err(|_| ServerError::Capture("no phone is connected".to_string()))
    }

    /// Tell the joined phone the desktop no longer wants `point_id`
    /// (`error` with `capture_rejected`, §7.2).
    pub fn cancel_capture(&self, survey_id: &str, point_id: &str) {
        let _ = self.inner.stream_tx.send(PhoneCommand::CancelCapture {
            survey_id: survey_id.to_string(),
            point_id: point_id.to_string(),
        });
    }

    /// Show `view` on the phone joined to its survey (protocol v1.3). Only
    /// phones that offered `remote_actions` see it, at most 4 views a second;
    /// a newer view replaces one not yet sent. For the same survey the
    /// revision must increase.
    pub fn publish_remote_view(&self, view: RemoteView) -> Result<(), ServerError> {
        Message::new("s-check", MessageBody::RemoteView(view.clone()))
            .validate()
            .map_err(|error| ServerError::RemoteView(error.to_string()))?;
        let stale = self
            .inner
            .remote_view_tx
            .borrow()
            .as_ref()
            .is_some_and(|current| {
                current.survey_id == view.survey_id && view.revision <= current.revision
            });
        if stale {
            return Err(ServerError::RemoteView(
                "revision must increase".to_string(),
            ));
        }
        self.inner.remote_view_tx.send_replace(Some(view));
        Ok(())
    }

    /// Stop showing a remote view, for example when the survey ends.
    pub fn clear_remote_view(&self) {
        self.inner.remote_view_tx.send_replace(None);
    }

    /// Send the live locating dot to the phone joined to its survey (protocol
    /// v1.3). Only phones that offered `mic_stream` see it, at most 10 a
    /// second; a newer position replaces one not yet sent. Positions guide
    /// the user only.
    pub fn publish_position(&self, update: PositionUpdate) -> Result<(), ServerError> {
        Message::new("s-check", MessageBody::PositionUpdate(update.clone()))
            .validate()
            .map_err(|error| ServerError::Position(error.to_string()))?;
        self.inner.position_tx.send_replace(Some(update));
        Ok(())
    }

    /// Stop sending live positions, for example when tracking stops. Nothing
    /// is sent to the phone for a clear.
    pub fn clear_position(&self) {
        self.inner.position_tx.send_replace(None);
    }

    fn next_seq(&self) -> u64 {
        self.inner.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn next_message_id(&self) -> String {
        format!(
            "s-{}",
            self.inner.message_seq.fetch_add(1, Ordering::SeqCst) + 1
        )
    }

    fn device_revoked(&self, connection: &ConnectionState) -> bool {
        connection
            .device_id()
            .is_some_and(|id| !self.inner.devices.contains(id).unwrap_or(true))
    }

    fn take_session(&self, token: &str) -> Option<String> {
        let mut sessions = self.inner.sessions.lock().ok()?;
        let now = Instant::now();
        sessions.retain(|_, session| session.expires_at > now);
        sessions
            .remove(token)
            .filter(|session| session.expires_at > now)
            .map(|session| session.device_id)
    }

    fn allow_auth(&self, ip: IpAddr) -> Option<u64> {
        let mut windows = self.inner.auth_windows.lock().ok()?;
        let window = windows
            .entry(ip)
            .or_insert_with(|| SlidingWindow::new(5, Duration::from_secs(60)));
        if window.allow(Instant::now()) {
            None
        } else {
            Some(window.retry_after_ms())
        }
    }

    fn allow_hello(&self, ip: IpAddr) -> Option<u64> {
        let mut windows = self.inner.hello_windows.lock().ok()?;
        let window = windows
            .entry(ip)
            .or_insert_with(|| SlidingWindow::new(3, Duration::from_secs(60)));
        if window.allow(Instant::now()) {
            None
        } else {
            Some(window.retry_after_ms())
        }
    }

    fn survey_active(&self) -> bool {
        self.inner.survey_connections.load(Ordering::SeqCst) > 0
    }

    fn update_advertisement(&self, pairing_armed: bool, survey_active: bool) {
        if let Ok(advertisement) = self.inner.advertisement.lock() {
            if let Some(advertisement) = advertisement.as_ref() {
                let _ = advertisement.update(pairing_armed, survey_active);
            }
        }
    }

    async fn send_ack(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        reply_to: &str,
        request_type: &str,
    ) -> Result<(), ()> {
        self.send_message(
            websocket,
            MessageBody::Ack(Ack {
                reply_to: reply_to.to_string(),
                request_type: request_type.to_string(),
                ok: true,
            }),
        )
        .await
    }

    async fn send_rate_limited(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        reply_to: Option<&str>,
        retry_after_ms: u64,
    ) -> Result<(), ()> {
        self.send_error(
            websocket,
            reply_to,
            ErrorCode::RateLimited,
            "Too many requests. Retry shortly.",
            true,
            Some(json!({ "retryAfterMs": retry_after_ms })),
        )
        .await
    }

    async fn send_internal(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        reply_to: Option<&str>,
    ) -> HandleOutcome {
        let _ = self
            .send_error(
                websocket,
                reply_to,
                ErrorCode::Internal,
                "The desktop could not complete that request.",
                true,
                None,
            )
            .await;
        HandleOutcome::Continue
    }

    async fn send_error(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        reply_to: Option<&str>,
        code: ErrorCode,
        message: &str,
        retryable: bool,
        details: Option<Value>,
    ) -> Result<(), ()> {
        self.send_message(
            websocket,
            MessageBody::Error(ErrorPayload {
                code,
                message: message.chars().take(300).collect(),
                retryable,
                reply_to: reply_to.map(str::to_string),
                details,
            }),
        )
        .await
    }

    async fn send_message_as(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        id: String,
        body: MessageBody,
    ) -> Result<(), ()> {
        let message = Message::new(id, body);
        let text = message.to_json().map_err(|_| ())?;
        websocket
            .send(WsMessage::Text(text.into()))
            .await
            .map_err(|_| ())
    }

    async fn send_message(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        body: MessageBody,
    ) -> Result<(), ()> {
        self.send_message_as(websocket, self.next_message_id(), body)
            .await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandleOutcome {
    Continue,
    Close,
}

/// Desktop-side commands for the phone, broadcast to every connection; only
/// the connection joined to the survey acts on them.
#[derive(Debug, Clone)]
enum PhoneCommand {
    /// Record one capture (`capture_request`).
    Capture(CaptureRequest),
    /// Stop a requested capture.
    CancelCapture {
        survey_id: String,
        point_id: String,
    },
    Start {
        survey_id: String,
        stream_no: u32,
        purpose: StreamPurpose,
        frame_samples: u32,
        max_seconds: u32,
    },
    Stop {
        survey_id: String,
        stream_no: u32,
    },
}

/// The one mic stream a connection may have open.
struct OpenStream {
    survey_id: String,
    stream_no: u32,
    /// Id of the `mic_stream_request` the phone must answer.
    request_id: String,
    accepted: bool,
    requested_at: Instant,
    next_sample: u64,
    last_frame: Instant,
}

struct JoinedSurvey {
    status: SurveyStatus,
    max_chunk_bytes: u32,
    duration_ms: u32,
}

#[derive(Default)]
struct PendingUpload {
    bytes: Vec<u8>,
    sample_count: u64,
}

struct ConnectionState {
    hello_seen: bool,
    device_id: Option<String>,
    /// Held from a successful `auth` until this connection state is dropped.
    live: Option<LiveGuard>,
    joined: Option<JoinedSurvey>,
    client_capabilities: Vec<Capability>,
    stream: Option<OpenStream>,
    /// A remote view is waiting for the next send slot.
    view_pending: bool,
    /// A live position is waiting for the next send slot.
    position_pending: bool,
    uploads: HashMap<(String, String), PendingUpload>,
    upload_hashes: HashMap<(String, String), HashMap<u64, String>>,
    next_sequences: HashMap<(String, String), u64>,
    control: TokenBucket,
    capture: TokenBucket,
    survey_join: SlidingWindow,
}

impl ConnectionState {
    fn new() -> Self {
        Self {
            hello_seen: false,
            device_id: None,
            live: None,
            joined: None,
            client_capabilities: Vec::new(),
            stream: None,
            view_pending: false,
            position_pending: false,
            uploads: HashMap::new(),
            upload_hashes: HashMap::new(),
            next_sequences: HashMap::new(),
            control: TokenBucket::new(20.0, 40.0),
            capture: TokenBucket::new(CAPTURE_CHUNKS_PER_SEC, CAPTURE_CHUNKS_PER_SEC),
            survey_join: SlidingWindow::new(3, Duration::from_secs(60)),
        }
    }

    fn authenticated(&self) -> bool {
        self.device_id.is_some()
    }

    fn device_id(&self) -> Option<&str> {
        self.device_id.as_deref()
    }

    fn authenticate(&mut self, device_id: &str, registry: &Arc<LiveConnections>) {
        self.device_id = Some(device_id.to_string());
        self.live = Some(LiveGuard::new(registry, device_id));
    }

    fn joined_status(&self) -> Option<SurveyStatus> {
        self.joined.as_ref().map(|joined| joined.status.clone())
    }

    fn next_sequence(&self, key: &(String, String)) -> u64 {
        self.next_sequences.get(key).copied().unwrap_or(0)
    }
}

fn is_client_body(body: &MessageBody) -> bool {
    matches!(
        body,
        MessageBody::Hello(_)
            | MessageBody::Auth(_)
            | MessageBody::SetVolume(_)
            | MessageBody::SetMute(_)
            | MessageBody::SetCorrection(_)
            | MessageBody::BypassHold(_)
            | MessageBody::BypassRelease(_)
            | MessageBody::ForgetDevice(_)
            | MessageBody::SwitchProfile(_)
            | MessageBody::SwitchOutput(_)
            | MessageBody::SurveyJoin(_)
            | MessageBody::SurveyLeave(_)
            | MessageBody::CaptureReady(_)
            | MessageBody::CaptureUpload(_)
            | MessageBody::MicStreamStop(_)
            | MessageBody::MotionState(_)
            | MessageBody::RemoteAction(_)
            | MessageBody::PhoneLog(_)
    )
}

/// Effective capabilities: control and survey_mic as before v1.3, plus each
/// v1.3 capability the phone offered in `hello`.
fn session_capabilities(client: &[Capability]) -> Vec<Capability> {
    let mut capabilities = vec![Capability::Control, Capability::SurveyMic];
    for optional in [
        Capability::RemoteActions,
        Capability::MicStream,
        Capability::Motion,
        Capability::SwitchOutput,
        Capability::PhoneLog,
    ] {
        if client.contains(&optional) {
            capabilities.push(optional);
        }
    }
    capabilities
}

fn is_known_type(value: &str) -> bool {
    matches!(
        value,
        "hello"
            | "hello_ack"
            | "auth"
            | "auth_ok"
            | "ack"
            | "error"
            | "state"
            | "set_volume"
            | "set_mute"
            | "set_correction"
            | "bypass_hold"
            | "bypass_release"
            | "forget_device"
            | "switch_profile"
            | "switch_output"
            | "survey_join"
            | "survey_leave"
            | "position_guidance"
            | "capture_request"
            | "capture_ready"
            | "capture_upload"
            | "capture_result"
            | "survey_ended"
            | "remote_view"
            | "remote_action"
            | "mic_stream_request"
            | "mic_stream_stop"
            | "position_update"
            | "motion_state"
            | "phone_log"
    )
}

fn valid_message_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

fn close_frame(code: u16, reason: &str) -> CloseFrame {
    CloseFrame {
        code: CloseCode::from(code),
        reason: reason.to_string().into(),
    }
}

fn rejection(status: u16, body: &str) -> ErrorResponse {
    let mut response = tokio_tungstenite::tungstenite::http::Response::builder()
        .status(status)
        .body(Some(body.to_string()))
        .unwrap_or_else(|_| {
            tokio_tungstenite::tungstenite::http::Response::new(Some(body.to_string()))
        });
    response.headers_mut().insert(
        "connection",
        tokio_tungstenite::tungstenite::http::HeaderValue::from_static("close"),
    );
    response
}

fn new_token() -> Option<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

fn percent_encode(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(byte as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(output, "%{byte:02X}");
            }
        }
    }
    output
}

/// Read-only identity details for the desktop status command.
#[derive(Debug, Clone)]
pub struct ServerInfo {
    /// Bound address.
    pub local_addr: SocketAddr,
    /// Certificate pin.
    pub pin: String,
    /// WebSocket path.
    pub path: String,
    /// Desktop display name.
    pub desktop_name: String,
    /// Host to put in the QR URI.
    pub advertised_host: String,
    /// Whether mDNS registered successfully.
    pub advertised: bool,
}

impl RemoteServer {
    /// Snapshot of identity fields for the desktop UI.
    pub fn info(&self) -> ServerInfo {
        ServerInfo {
            local_addr: self.local_addr,
            pin: self.pin(),
            path: self.path().to_string(),
            desktop_name: self.desktop_name().to_string(),
            advertised_host: self.advertised_host().to_string(),
            advertised: self.advertised(),
        }
    }
}

/// Server startup or administrative failure.
#[derive(thiserror::Error)]
pub enum ServerError {
    /// Invalid configuration.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Listener or filesystem failure.
    #[error("remote server I/O: {0}")]
    Io(#[from] io::Error),
    /// TLS identity failure.
    #[error(transparent)]
    Tls(#[from] TlsError),
    /// Paired-device persistence failure.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// mDNS failure that did not prevent the WebSocket server from starting.
    #[error(transparent)]
    Advertisement(#[from] AdvertiseError),
    /// Pairing could not be armed (rate limit or RNG failure).
    #[error("a new pairing session cannot be created right now")]
    PairingUnavailable,
    /// Internally mapped authentication error.
    #[error("{1}")]
    Auth(ErrorCode, &'static str),
    /// A mic stream request the server cannot send.
    #[error("mic stream: {0}")]
    MicStream(String),
    /// A remote view the server cannot send.
    #[error("remote view: {0}")]
    RemoteView(String),
    /// A live position the server cannot send.
    #[error("position: {0}")]
    Position(String),
    /// A capture request the server cannot send.
    #[error("capture: {0}")]
    Capture(String),
}

impl std::fmt::Debug for ServerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(error) => write!(formatter, "Config({error})"),
            Self::Io(error) => write!(formatter, "Io({error})"),
            Self::Tls(error) => write!(formatter, "Tls({error})"),
            Self::Store(error) => write!(formatter, "Store({error})"),
            Self::Advertisement(error) => write!(formatter, "Advertisement({error})"),
            Self::PairingUnavailable => write!(formatter, "PairingUnavailable"),
            Self::Auth(code, message) => write!(formatter, "Auth({code:?}, {message})"),
            Self::MicStream(message) => write!(formatter, "MicStream({message})"),
            Self::RemoteView(message) => write!(formatter, "RemoteView({message})"),
            Self::Position(message) => write!(formatter, "Position({message})"),
            Self::Capture(message) => write!(formatter, "Capture({message})"),
        }
    }
}
