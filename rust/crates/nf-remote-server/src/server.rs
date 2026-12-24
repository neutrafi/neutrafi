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
use crate::advertise::Advertisement;
use crate::backend::RemoteBackend;
use crate::config::RemoteServerConfig;
use crate::live::{LiveConnections, OpenSockets};
use crate::pairing::PairingManager;
use crate::rate::SlidingWindow;
use crate::store::DeviceStore;
use crate::tls::TlsIdentity;
use nf_remote_proto::{PositionUpdate, RemoteAction, RemoteView, State};

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, watch, Notify};
use tokio_rustls::TlsAcceptor;

/// Maximum control text frame from protocol §11.1.
pub(crate) const MAX_TEXT_BYTES: usize = 256 * 1024;
/// Hard cap for one decoded capture chunk.
pub(crate) const MAX_CAPTURE_BYTES: usize = 128 * 1024;
/// Capture chunks accepted per second per connection.
pub(crate) const CAPTURE_CHUNKS_PER_SEC: f64 = 32.0;
/// Silence on an open mic stream before the desktop stops it (protocol v1.3 §5).
pub(crate) const MIC_STREAM_GAP_TIMEOUT: Duration = Duration::from_secs(2);
/// How far a mic stream's audio may be ahead of the time since its request:
/// room for a phone clock that runs fast (§8.6).
pub(crate) const MIC_STREAM_LEAD: Duration = Duration::from_secs(2);
/// How long the desktop waits for the phone to answer a `mic_stream_request`.
pub(crate) const MIC_STREAM_ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct Inner {
    config: RemoteServerConfig,
    backend: Arc<dyn RemoteBackend>,
    identity: TlsIdentity,
    acceptor: TlsAcceptor,
    devices: DeviceStore,
    pairing: PairingManager,
    code_pairing: Mutex<Option<CodePairing>>,
    advertisement: Mutex<Option<Advertisement>>,
    advertisement_error: Mutex<Option<String>>,
    advertised_host: String,
    state_tx: broadcast::Sender<State>,
    /// Each command with the one connection it is for, or `None` for all.
    stream_tx: broadcast::Sender<(Option<u64>, PhoneCommand)>,
    /// The latest remote view (protocol v1.3), if the desktop shows one.
    remote_view_tx: watch::Sender<Option<RemoteView>>,
    /// The latest live position (protocol v1.3), while tracking runs.
    position_tx: watch::Sender<Option<PositionUpdate>>,
    seq: AtomicU64,
    message_seq: AtomicU64,
    connection_seq: AtomicU64,
    phones: Mutex<JoinedPhones>,
    bypass_holder: Mutex<BypassHolder>,
    /// The last remote action that ran, and when.
    last_action: Mutex<Option<(RemoteAction, Instant)>>,
    next_stream_no: AtomicU32,
    shutdown: AtomicBool,
    shutdown_notify: Notify,
    /// Its sender is gone once the listeners are closed.
    accepting: watch::Receiver<()>,
    auth_windows: Mutex<HashMap<IpAddr, SlidingWindow>>,
    hello_windows: Mutex<HashMap<IpAddr, SlidingWindow>>,
    sessions: Mutex<HashMap<String, SessionToken>>,
    live: Arc<LiveConnections>,
    sockets: Arc<OpenSockets>,
}

#[derive(Debug, Clone)]
pub(crate) struct SessionToken {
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
    /// The addresses of this start, the main one first. Another list from
    /// `config::lan_ipv4s` means that the network changed.
    bind_ips: Vec<IpAddr>,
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

mod api;
mod code_pairing;
mod commands;
mod connection;
mod error;
mod inbound;
mod joined;
mod lifecycle;
mod phone;
mod send;
mod session;
mod state;
mod survey;
mod util;
use code_pairing::CodePairing;
use joined::{BypassHolder, JoinedPhones};
use session::{ConnectionState, HandleOutcome, JoinedSurvey, OpenStream, PhoneCommand};

use util::{
    close_frame, is_client_body, is_known_type, new_token, percent_encode, rejection,
    session_capabilities, valid_message_id,
};

pub use error::ServerError;
pub use lifecycle::ServerInfo;
