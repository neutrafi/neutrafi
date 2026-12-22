//! Local-only control endpoint between the `neutrafi` CLI and the running
//! desktop app. It uses its own socket path and protocol name, separate from
//! the plugin endpoint. Wire format: JSON Lines with a versioned `hello`,
//! request ids and `{ code, message }` errors. See `docs/protocol/CONTROL_IPC.md`.

use crate::control_actions::{Action, Query};
use crate::local_ipc::{self, ReadLine};
use crate::CommandError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const PROTOCOL_NAME: &str = "neutrafi.control-ipc";
pub const PROTOCOL_VERSION: u32 = 1;
pub const SOCKET_FILE: &str = "control-ipc.sock";
pub const SOCKET_ENV: &str = "NEUTRAFI_CONTROL_IPC";
const MAX_MESSAGE_BYTES: usize = local_ipc::MAX_MESSAGE_BYTES;
/// Replies come from the trusted desktop and grow with the Profile list.
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
#[cfg(any(unix, windows))]
const POLL_INTERVAL: Duration = Duration::from_millis(250);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlError {
    pub code: String,
    pub message: String,
}

impl ControlError {
    #[allow(dead_code)]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl From<CommandError> for ControlError {
    fn from(error: CommandError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello { version: u32 },
    Query { id: String, query: Query },
    Action { id: String, action: Action },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Hello {
        version: u32,
        protocol: String,
    },
    Result {
        id: String,
        ok: bool,
        #[serde(default)]
        data: Value,
    },
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        code: String,
        message: String,
    },
}

/// Executes decoded queries and actions for the control server.
pub trait ControlHandler: Send + Sync + 'static {
    fn query(&self, query: Query) -> Result<Value, ControlError>;
    fn action(&self, action: Action) -> Result<Value, ControlError>;
}

/// Running control endpoint. Dropping it stops the accept loop and removes
/// the Unix socket.
pub struct ControlIpcServer {
    _server: local_ipc::LocalServer,
}

impl ControlIpcServer {
    pub fn start(app_data_dir: &Path, handler: Arc<dyn ControlHandler>) -> io::Result<Self> {
        Self::start_at(socket_path(app_data_dir), handler)
    }

    pub fn start_at(path: PathBuf, handler: Arc<dyn ControlHandler>) -> io::Result<Self> {
        let server = local_ipc::serve_at(
            path,
            "nf-control-ipc",
            Arc::new(move |stream, shutdown| {
                handle_client(stream, Arc::clone(&handler), shutdown);
            }),
        )?;
        Ok(Self { _server: server })
    }
}

mod paths;
pub use paths::*;

#[cfg(any(unix, windows))]
fn handle_client(
    stream: local_ipc::Connection,
    handler: Arc<dyn ControlHandler>,
    shutdown: Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(POLL_INTERVAL));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    handle_protocol(stream, writer, handler, shutdown);
}

#[cfg(any(unix, windows))]
fn handle_protocol(
    stream: local_ipc::Connection,
    mut writer: local_ipc::Connection,
    handler: Arc<dyn ControlHandler>,
    shutdown: Arc<AtomicBool>,
) {
    let mut reader = BufReader::new(stream);
    let mut partial = Vec::new();
    let mut hello_done = false;

    while !shutdown.load(Ordering::Acquire) {
        match local_ipc::read_message_line(&mut reader, &mut partial, MAX_MESSAGE_BYTES) {
            Ok(ReadLine::Eof) => return,
            Ok(ReadLine::TooLarge(read)) => {
                let _ = send(
                    &mut writer,
                    &error_message(None, "message_too_large", message_too_large(read)),
                );
                return;
            }
            Ok(ReadLine::Line(line)) => {
                let message: ClientMessage = match serde_json::from_str(line.trim()) {
                    Ok(message) => message,
                    Err(error) => {
                        let _ = send(
                            &mut writer,
                            &error_message(None, "invalid_message", error.to_string()),
                        );
                        continue;
                    }
                };
                match message {
                    ClientMessage::Hello { version } if version == PROTOCOL_VERSION => {
                        hello_done = true;
                        if send(
                            &mut writer,
                            &ServerMessage::Hello {
                                version: PROTOCOL_VERSION,
                                protocol: PROTOCOL_NAME.to_string(),
                            },
                        )
                        .is_err()
                        {
                            return;
                        }
                    }
                    ClientMessage::Hello { version } => {
                        let _ = send(
                            &mut writer,
                            &error_message(
                                None,
                                "version_unsupported",
                                format!(
                                    "desktop speaks control IPC v{PROTOCOL_VERSION}; client sent v{version}"
                                ),
                            ),
                        );
                        return;
                    }
                    _ if !hello_done => {
                        let _ = send(
                            &mut writer,
                            &error_message(
                                None,
                                "hello_required",
                                "send hello before any other message".to_string(),
                            ),
                        );
                        return;
                    }
                    ClientMessage::Query { id, query } => {
                        if let Err(message) = validate_request_id(&id) {
                            let _ = send(
                                &mut writer,
                                &error_message(Some(id), "invalid_message", message),
                            );
                            continue;
                        }
                        let reply = match handler.query(query) {
                            Ok(data) => ServerMessage::Result {
                                id: id.clone(),
                                ok: true,
                                data,
                            },
                            Err(error) => error_message(Some(id), &error.code, error.message),
                        };
                        if send(&mut writer, &reply).is_err() {
                            return;
                        }
                    }
                    ClientMessage::Action { id, action } => {
                        if let Err(message) = validate_request_id(&id) {
                            let _ = send(
                                &mut writer,
                                &error_message(Some(id), "invalid_message", message),
                            );
                            continue;
                        }
                        if let Err(message) = action.validate() {
                            let _ = send(
                                &mut writer,
                                &error_message(Some(id), "invalid_params", message),
                            );
                            continue;
                        }
                        let reply = match handler.action(action) {
                            Ok(data) => ServerMessage::Result {
                                id: id.clone(),
                                ok: true,
                                data,
                            },
                            Err(error) => error_message(Some(id), &error.code, error.message),
                        };
                        if send(&mut writer, &reply).is_err() {
                            return;
                        }
                    }
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut => {}
            Err(_) => return,
        }
    }
}

#[cfg(any(unix, windows))]
fn error_message(id: Option<String>, code: &str, message: String) -> ServerMessage {
    ServerMessage::Error {
        id,
        code: code.to_string(),
        message,
    }
}

#[cfg(any(unix, windows))]
fn message_too_large(read: usize) -> String {
    format!("message is {read} bytes, above {MAX_MESSAGE_BYTES}")
}

fn validate_request_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("request id must be 1 to 128 bytes".to_string());
    }
    if id.chars().any(char::is_control) {
        return Err("request id contains a control character".to_string());
    }
    Ok(())
}

#[cfg(any(unix, windows))]
fn send(writer: &mut impl Write, message: &ServerMessage) -> io::Result<()> {
    let text = serde_json::to_string(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    writer.write_all(text.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

mod client;
pub use client::*;

#[cfg(all(test, unix))]
mod tests;
