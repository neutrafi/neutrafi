use super::{HandleOutcome, RemoteServer};
use futures_util::SinkExt;
use nf_remote_proto::{Ack, ErrorCode, ErrorPayload, Message, MessageBody};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::WebSocketStream;

impl RemoteServer {
    pub(crate) async fn send_ack(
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

    pub(crate) async fn send_rate_limited(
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

    pub(crate) async fn send_internal(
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

    pub(crate) async fn send_error(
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

    pub(crate) async fn send_message_as(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        id: String,
        body: MessageBody,
    ) -> Result<(), ()> {
        let message = Message::new(id, body);
        let text = match message.to_json() {
            Ok(text) => text,
            Err(error) => {
                // Closing instead would close every reconnect as well: the
                // desktop sends the same state again after each sign-in.
                self.inner.backend.warn(&format!(
                    "did not send {} to the phone: {error}",
                    message.body.type_name()
                ));
                return Ok(());
            }
        };
        self.send_frame(websocket, WsMessage::Text(text.into()))
            .await
    }

    /// Send one frame. A phone that stopped reading fills the socket, so a
    /// send that waits for the idle timeout counts as a lost phone.
    pub(crate) async fn send_frame(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        frame: WsMessage,
    ) -> Result<(), ()> {
        match tokio::time::timeout(self.inner.config.idle_timeout, websocket.send(frame)).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(()),
        }
    }

    /// Say goodbye with a close frame, within the same limit.
    pub(crate) async fn close_socket(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        frame: Option<CloseFrame>,
    ) {
        let _ = tokio::time::timeout(self.inner.config.idle_timeout, websocket.close(frame)).await;
    }

    pub(crate) async fn send_message(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        body: MessageBody,
    ) -> Result<(), ()> {
        self.send_message_as(websocket, self.next_message_id(), body)
            .await
    }
}
