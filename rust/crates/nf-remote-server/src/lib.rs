//! # Neutrafi Remote Protocol v1 — desktop server
//!
//! Tokio server for the local-network protocol specified in
//! [`docs/protocol/LOCAL_PROTOCOL.md`](../../../../../docs/protocol/LOCAL_PROTOCOL.md).
//!
//! It provides:
//!
//! * mDNS/DNS-SD advertisement of `_neutrafi._tcp` with the v1 TXT records;
//! * a self-signed ECDSA P-256 TLS identity, persisted per install, with a
//!   SHA-256 leaf pin;
//! * WebSocket-over-TLS control and survey capture;
//! * a 120 s pairing window with a six-digit code and a one-time QR token, and
//!   a check number on both screens for the code;
//! * a JSON paired-device store with revoke;
//! * message routing through the [`RemoteBackend`] seam, so this crate never
//!   owns the desktop's audio or profile state.
//!
//! ## Starting
//!
//! ```no_run
//! use nf_remote_server::{RemoteBackend, RemoteServer, RemoteServerConfig};
//! use std::path::PathBuf;
//! use std::sync::Arc;
//!
//! # async fn run(backend: Arc<dyn RemoteBackend>) -> Result<(), Box<dyn std::error::Error>> {
//! let mut config = RemoteServerConfig::new(PathBuf::from("/tmp/neutrafi"));
//! config.desktop_name = "Studio Mac".to_string();
//! let server = RemoteServer::start(config, backend).await?;
//! let ticket = server.start_pairing()?;
//! println!("{} {}", ticket.code, server.pairing_uri(&ticket));
//! server.shutdown();
//! # Ok(())
//! # }
//! ```
//!
//! The server is **off by default**: constructing it is an explicit user action
//! from the desktop UI.
//!
//! ## Licence
//!
//! AGPL-3.0-only. The wire types live in `nf-remote-proto` under
//! `MIT OR Apache-2.0` so the mobile companion can share the contract without
//! linking this crate.

pub mod backend;
pub mod config;
pub mod pairing;
pub mod rate;
pub mod store;
pub mod tls;

mod advertise;
mod live;
mod server;

pub use backend::{
    output_not_available, profile_not_available, BackendError, CaptureOutcome, CapturedPoint,
    MicStreamChunk, RemoteBackend, SurveySession,
};
pub use config::{
    BindMode, ConfigError, RemoteServerConfig, DEFAULT_IDLE_TIMEOUT, DEFAULT_PAIRING_WINDOW,
    DEFAULT_PATH, DEFAULT_PING_INTERVAL, DEFAULT_PORT, DEFAULT_SESSION_LIFETIME,
};
pub use live::LiveSnapshot;
pub use pairing::{
    check_number, pairing_commitment, PairingManager, PairingQuestion, PairingTicket, VerifyResult,
};
pub use server::{RemoteServer, ServerError, ServerInfo};
pub use store::{PairedDevice, StoreError};
pub use tls::{fingerprint_of, parse_pin, pinned_client_config, TlsError, TlsIdentity};

/// Re-export the wire types so backends and tests need one dependency.
pub use nf_remote_proto;
