use crate::advertise::AdvertiseError;
use crate::config::ConfigError;
use crate::store::StoreError;
use crate::tls::TlsError;
use nf_remote_proto::ErrorCode;
use std::io;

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
    /// The LAN bind needs a private IPv4 address and this machine has none.
    #[error(
        "No local network connection found. Connect to Wi-Fi or Ethernet, then turn Remote on."
    )]
    NoLocalNetwork,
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
            Self::NoLocalNetwork => write!(formatter, "NoLocalNetwork"),
            Self::PairingUnavailable => write!(formatter, "PairingUnavailable"),
            Self::Auth(code, message) => write!(formatter, "Auth({code:?}, {message})"),
            Self::MicStream(message) => write!(formatter, "MicStream({message})"),
            Self::RemoteView(message) => write!(formatter, "RemoteView({message})"),
            Self::Position(message) => write!(formatter, "Position({message})"),
            Self::Capture(message) => write!(formatter, "Capture({message})"),
        }
    }
}
