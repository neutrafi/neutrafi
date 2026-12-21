//! End-to-end NFRP survey tests against the real pinned TLS/WebSocket server.
//!
//! The fake client below is the same shape as `nf-remote-server`'s integration
//! harness and plays the phone. It proves the desktop `SurveyHub` answers
//! `survey_not_active` without a survey, that joining never starts a capture,
//! and that a desktop request → capture upload → stored IR round trip works
//! over the wire, one request at a time.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use neutrafi_desktop::capture_store::{store_phone_capture, CaptureChannel, CaptureStore};
use neutrafi_desktop::survey_link::{self, LinkError};
use neutrafi_desktop::survey_session::{
    CaptureAsk, CaptureReply, PhoneCaptureSink, SurveyError, SurveyEvent, SurveyHub, SweepSettings,
};
use nf_remote_proto::{
    Auth, AuthMethod, AuthOk, Capability, CaptureReady, CaptureRequest, CaptureUpload, ErrorCode,
    Hello, Message, MessageBody, Platform, ProfileKind, SetVolume, State, SurveyJoin, SurveyResume,
    SurveyRole,
};
use nf_remote_server::{
    pinned_client_config, BackendError, CaptureOutcome, CapturedPoint, RemoteBackend, RemoteServer,
    RemoteServerConfig, SurveySession,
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

mod common;
pub(crate) use common::*;

mod capture_flow;

mod join_rules;

mod rejoin;

mod end_survey;
