use super::{close_frame, rejection, ConnectionState, HandleOutcome, RemoteServer, MAX_TEXT_BYTES};
use crate::config;
use crate::store::{format_unix_ms, now_unix_ms};
use futures_util::StreamExt;
use nf_remote_proto::{ErrorCode, MessageBody};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message as WsMessage};
use tokio_tungstenite::{accept_hdr_async_with_config, WebSocketStream};

/// The next connection on any of the listeners.
pub(super) async fn accept_any(
    listeners: &[TcpListener],
) -> std::io::Result<(TcpStream, SocketAddr)> {
    let waiting = listeners.iter().map(|listener| Box::pin(listener.accept()));
    futures_util::future::select_all(waiting).await.0
}

impl RemoteServer {
    pub(crate) async fn accept_loop(self: Arc<Self>, listeners: Vec<TcpListener>) {
        // Nobody may be looking at the pairing window when it runs out.
        let mut pairing_check = tokio::time::interval(Duration::from_secs(1));
        pairing_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = self.inner.shutdown_notify.notified() => break,
                _ = pairing_check.tick() => {
                    self.pairing_status();
                }
                accepted = accept_any(&listeners) => {
                    let Ok((stream, peer)) = accepted else {
                        // Out of file handles, for example: the error repeats
                        // at once until a connection closes.
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    };
                    if self.inner.shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    if self.inner.config.lan_only && !config::is_lan_peer(peer.ip()) {
                        drop(stream);
                        continue;
                    }
                    let Some(socket) = self.inner.sockets.open(peer.ip()) else {
                        drop(stream);
                        continue;
                    };
                    let server = self.clone();
                    tokio::spawn(async move {
                        server.handle_connection(stream, peer).await;
                        drop(socket);
                    });
                }
            }
        }
    }

    #[allow(clippy::result_large_err)] // tungstenite's handshake callback shape
    async fn handle_connection(self: Arc<Self>, stream: TcpStream, peer: SocketAddr) {
        let acceptor = self.inner.acceptor.clone();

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
        let setup = async {
            let tls = acceptor.accept(stream).await.ok()?;
            accept_hdr_async_with_config(tls, callback, websocket_config)
                .await
                .ok()
        };
        let Ok(Some(websocket)) =
            tokio::time::timeout(self.inner.config.setup_timeout, setup).await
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
        let opened = Instant::now();
        let mut last_heard = Instant::now();

        loop {
            if self.inner.shutdown.load(Ordering::SeqCst) {
                self.close_socket(&mut websocket, None).await;
                break;
            }
            tokio::select! {
                _ = self.inner.shutdown_notify.notified() => {
                    self.close_socket(&mut websocket, None).await;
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
                            if self.send_frame(&mut websocket, WsMessage::Pong(payload)).await.is_err() {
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
                            self.close_socket(&mut websocket, Some(close_frame(1009, "message too large"))).await;
                            break;
                        }
                        Err(_) => break,
                    }
                }
                changed = state_rx.recv() => {
                    if let Ok(mut state) = changed {
                        if connection.authenticated() {
                            state.survey = self.survey_for(&connection);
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
                    if !connection.authenticated()
                        && opened.elapsed() >= self.inner.config.setup_timeout
                    {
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
                        self.close_socket(&mut websocket, Some(close_frame(1000, "device forgotten")))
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
                    if self.send_frame(&mut websocket, WsMessage::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                }
            }
        }

        self.leave_joined_survey(&mut connection, "disconnected");
        // However the phone went (closed, forgotten, lost), its hold ends with it.
        if connection.bypass_held {
            let _ = self.inner.backend.bypass_release();
        }
    }

    /// End what the connection held in the survey: its open mic stream, its
    /// joined count and the desktop's wait for a capture.
    pub(crate) fn leave_joined_survey(
        &self,
        connection: &mut ConnectionState,
        stream_reason: &str,
    ) {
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
            self.inner.backend.status_changed();
        }
    }
}
