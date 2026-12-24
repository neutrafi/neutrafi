//! Pairing with the typed code: both people compare a check number before the
//! phone gets a token (protocol §6.1).

use super::{close_frame, new_token, ConnectionState, HandleOutcome, RemoteServer, ServerError};
use crate::pairing::{check_number, pairing_commitment, PairingQuestion, VerifyResult};
use crate::store::{hex_32, hex_lower, normalize_label};
use nf_remote_proto::{Auth, ErrorCode, MessageBody, PairingCommitment, PairingReveal};
use std::net::SocketAddr;
use std::time::Instant;
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;

/// The one phone that sent a right code, until it is signed in or gone.
pub(crate) struct CodePairing {
    /// `ConnectionState::no` of the phone.
    connection: u64,
    /// Id of its `auth`, which an error that ends the pairing answers.
    auth_id: String,
    phone_name: String,
    desktop_nonce: [u8; 32],
    /// Open from the phone's nonce on.
    question: Option<Question>,
}

struct Question {
    number: String,
    until: Instant,
    /// The answer at the computer.
    allowed: Option<bool>,
    /// "Yes" at the phone.
    confirmed: bool,
}

enum End {
    Agreed,
    Refused,
    Expired,
}

impl CodePairing {
    fn end(&self) -> Option<End> {
        let question = self.question.as_ref()?;
        match question.allowed {
            Some(false) => Some(End::Refused),
            Some(true) if question.confirmed => Some(End::Agreed),
            _ => (Instant::now() >= question.until).then_some(End::Expired),
        }
    }
}

impl RemoteServer {
    /// The question that waits for an answer at the computer.
    pub fn pairing_question(&self) -> Option<PairingQuestion> {
        let slot = self.inner.code_pairing.lock().ok()?;
        let pairing = slot.as_ref()?;
        let question = pairing.question.as_ref()?;
        question.allowed.is_none().then(|| PairingQuestion {
            id: pairing.connection,
            phone_name: pairing.phone_name.clone(),
            number: question.number.clone(),
        })
    }

    /// Answer the question `id`. `false` when it is not open any more.
    pub fn answer_pairing(&self, id: u64, allow: bool) -> bool {
        let answered = self.with_question(id, |question| {
            let open = question.allowed.is_none() && Instant::now() < question.until;
            if open {
                question.allowed = Some(allow);
            }
            open
        });
        if answered {
            self.inner.backend.status_changed();
        }
        answered
    }

    /// Run `change` on the open question of connection `no`; `false` without one.
    fn with_question(&self, no: u64, change: impl FnOnce(&mut Question) -> bool) -> bool {
        let Ok(mut slot) = self.inner.code_pairing.lock() else {
            return false;
        };
        slot.as_mut()
            .filter(|pairing| pairing.connection == no)
            .and_then(|pairing| pairing.question.as_mut())
            .is_some_and(change)
    }

    /// Whether this connection sent a right code and is not signed in yet.
    pub(crate) fn is_code_pairing(&self, connection: &ConnectionState) -> bool {
        self.inner.code_pairing.lock().is_ok_and(|slot| {
            slot.as_ref()
                .is_some_and(|pairing| pairing.connection == connection.no)
        })
    }

    /// Whether people are asked about this connection. The question has its own
    /// limit instead of the one for signing in.
    pub(crate) fn has_question(&self, connection: &ConnectionState) -> bool {
        self.with_question(connection.no, |_| true)
    }

    /// Check the code of an `auth`. A right one is burned and gives the
    /// commitment to send, but no token.
    pub(crate) fn begin_code_pairing(
        &self,
        connection: &ConnectionState,
        id: &str,
        auth: &Auth,
    ) -> Result<String, ServerError> {
        let mut slot = self
            .inner
            .code_pairing
            .lock()
            .map_err(|_| ServerError::PairingUnavailable)?;
        // Before the code is looked at, so that this phone can use it later.
        if slot.is_some() {
            return Err(ServerError::Auth(
                ErrorCode::NotAvailable,
                "Another phone is waiting to be allowed on the desktop.",
            ));
        }
        let verdict = self
            .inner
            .pairing
            .verify_code(auth.code.as_deref().unwrap_or_default());
        let mut desktop_nonce = [0_u8; 32];
        let begun =
            verdict == VerifyResult::Accepted && getrandom::fill(&mut desktop_nonce).is_ok();
        if begun {
            *slot = Some(CodePairing {
                connection: connection.no,
                auth_id: id.to_string(),
                phone_name: normalize_label(auth.device_name.as_deref().unwrap_or_default()),
                desktop_nonce,
                question: None,
            });
        }
        // The desktop reads the question when it hears of a change.
        drop(slot);
        if !matches!(verdict, VerifyResult::Invalid | VerifyResult::Missing) {
            self.pairing_closed();
        }
        match verdict {
            VerifyResult::Accepted if begun => Ok(pairing_commitment(&desktop_nonce)),
            VerifyResult::Accepted => Err(ServerError::PairingUnavailable),
            VerifyResult::Expired | VerifyResult::Missing => Err(ServerError::Auth(
                ErrorCode::PairingExpired,
                "The pairing code expired. Regenerate it on the desktop.",
            )),
            VerifyResult::Burned | VerifyResult::Invalid => Err(ServerError::Auth(
                ErrorCode::PairingInvalid,
                "That pairing code is not valid. Regenerate it on the desktop.",
            )),
        }
    }

    pub(crate) async fn send_commitment(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        commitment: String,
    ) -> HandleOutcome {
        let body = MessageBody::PairingCommitment(PairingCommitment { commitment });
        match self.send_message(websocket, body).await {
            Ok(()) => HandleOutcome::Continue,
            Err(()) => HandleOutcome::Close,
        }
    }

    /// The phone's nonce came, so the desktop may reveal its own and ask.
    pub(crate) async fn handle_pairing_nonce(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &ConnectionState,
        id: &str,
        nonce: &str,
    ) -> HandleOutcome {
        let Some(desktop_nonce) = self.open_question(connection, nonce) else {
            return self.refuse_pairing_step(websocket, id).await;
        };
        let body = MessageBody::PairingReveal(PairingReveal {
            nonce: hex_lower(&desktop_nonce),
        });
        if self.send_message(websocket, body).await.is_err() {
            return HandleOutcome::Close;
        }
        self.inner.backend.status_changed();
        HandleOutcome::Continue
    }

    /// The desktop nonce to reveal. `None` without a right code, and for a
    /// second nonce: the phone must not choose again after it saw this one.
    fn open_question(&self, connection: &ConnectionState, nonce: &str) -> Option<[u8; 32]> {
        let phone_nonce = hex_32(nonce)?;
        let pin = hex_32(self.inner.identity.fingerprint_hex())?;
        let mut slot = self.inner.code_pairing.lock().ok()?;
        let pairing = slot
            .as_mut()
            .filter(|pairing| pairing.connection == connection.no && pairing.question.is_none())?;
        pairing.question = Some(Question {
            number: check_number(&pin, &phone_nonce, &pairing.desktop_nonce),
            until: Instant::now() + self.inner.config.question_timeout,
            allowed: None,
            confirmed: false,
        });
        Some(pairing.desktop_nonce)
    }

    /// The person at the phone saw the same number.
    pub(crate) async fn handle_pairing_confirm(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        peer: SocketAddr,
        id: &str,
    ) -> HandleOutcome {
        let first = self.with_question(connection.no, |question| {
            !std::mem::replace(&mut question.confirmed, true)
        });
        if !first {
            return self.refuse_pairing_step(websocket, id).await;
        }
        self.settle_code_pairing(websocket, connection, peer).await
    }

    async fn refuse_pairing_step(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        id: &str,
    ) -> HandleOutcome {
        let _ = self
            .send_error(
                websocket,
                Some(id),
                ErrorCode::InvalidArgument,
                "The desktop does not wait for this pairing step.",
                false,
                None,
            )
            .await;
        HandleOutcome::Continue
    }

    /// Sign the phone in when both people agreed, or end the pairing when the
    /// computer refused it or the time is over.
    pub(crate) async fn settle_code_pairing(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        peer: SocketAddr,
    ) -> HandleOutcome {
        let Some((pairing, end)) = self.take_ended_pairing(connection) else {
            return HandleOutcome::Continue;
        };
        let (code, message) = match end {
            End::Agreed => {
                return self
                    .finish_code_pairing(websocket, connection, peer, pairing)
                    .await;
            }
            End::Refused => (
                ErrorCode::PermissionDenied,
                "This phone was not allowed on the desktop.",
            ),
            End::Expired => (
                ErrorCode::PairingExpired,
                "Nobody confirmed the pairing in time. Get a new code on the desktop.",
            ),
        };
        self.inner.backend.status_changed();
        let _ = self
            .send_error(
                websocket,
                Some(&pairing.auth_id),
                code,
                message,
                false,
                None,
            )
            .await;
        self.close_socket(websocket, Some(close_frame(1000, "pairing ended")))
            .await;
        HandleOutcome::Close
    }

    fn take_ended_pairing(&self, connection: &ConnectionState) -> Option<(CodePairing, End)> {
        let mut slot = self.inner.code_pairing.lock().ok()?;
        let end = slot
            .as_ref()
            .filter(|pairing| pairing.connection == connection.no)?
            .end()?;
        slot.take().map(|pairing| (pairing, end))
    }

    async fn finish_code_pairing(
        &self,
        websocket: &mut WebSocketStream<TlsStream<TcpStream>>,
        connection: &mut ConnectionState,
        peer: SocketAddr,
        pairing: CodePairing,
    ) -> HandleOutcome {
        let id = pairing.auth_id;
        let Some(token) = new_token() else {
            return self.send_internal(websocket, Some(&id)).await;
        };
        let Ok(device) = self.inner.devices.add(&pairing.phone_name, &token) else {
            return self.send_pairing_failed(websocket, &id).await;
        };
        let outcome = self
            .sign_in(websocket, connection, peer, &id, &device.id, Some(token))
            .await;
        if outcome == HandleOutcome::Close {
            // The phone never got its token.
            let _ = self.revoke_device(&device.id);
        }
        outcome
    }

    /// The connection ended, so nobody waits for an answer any more.
    pub(crate) fn drop_code_pairing(&self, connection: &ConnectionState) {
        let dropped = self.inner.code_pairing.lock().is_ok_and(|mut slot| {
            slot.take_if(|pairing| pairing.connection == connection.no)
                .is_some()
        });
        if dropped {
            self.inner.backend.status_changed();
        }
    }
}
