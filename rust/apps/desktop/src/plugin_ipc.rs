//! Local-only control endpoint between the desktop app and the Neutrafi
//! Monitor Correction plugin.
//!
//! The endpoint is a Unix domain socket in the app data directory's `run`
//! folder (`plugin-ipc.sock`) with `0600` permissions on macOS and Linux (on
//! Linux in `$XDG_RUNTIME_DIR/com.neutrafi.eq` when that is set). It is
//! never a network socket and never listens on a TCP port. On Windows it uses
//! a local named pipe restricted to the current user.
//!
//! Wire format: JSON Lines, one object per line, versioned with a `hello`
//! handshake. The normative description and examples live in
//! `docs/protocol/PLUGIN_IPC.md`.
//!
//! ```text
//! client -> hello {version:1}
//! server -> hello {version:1, protocol:"neutrafi.plugin-ipc"}
//! client -> status
//! server -> status {systemwideCorrectionActive, activeProfileId}
//! client -> subscribe
//! server -> status ... (again whenever it changes)
//! client -> disable_systemwide_correction
//! server -> disable_systemwide_correction {ok, systemwideCorrectionActive, activeProfileId}
//! ```
//!
//! Disabling is the same state change as turning the desktop Correction switch
//! off: the stage is disabled without discarding its bands, A/B bypass is
//! released, and `correction://changed` is emitted so the UI refreshes. The
//! endpoint never edits the plugin's state and never enables anything.

use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::correction_commands::CorrectionControl;
use crate::local_ipc;
use crate::profile_store::ProfileStore;

/// Protocol name used in the hello handshake.
pub const PROTOCOL_NAME: &str = "neutrafi.plugin-ipc";
/// Protocol version. A breaking change bumps this and the client refuses it.
pub const PROTOCOL_VERSION: u32 = 1;
/// Socket file name inside the app data `run` directory.
pub const SOCKET_FILE: &str = "plugin-ipc.sock";
/// Environment override for tests and development builds.
pub const SOCKET_ENV: &str = "NEUTRAFI_PLUGIN_IPC";

const MAX_MESSAGE_BYTES: usize = 8 * 1024;
#[cfg(any(unix, windows))]
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Status reported to the plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcStatus {
    /// The desktop plays a correction now: system audio runs, the Correction
    /// switch is on, no A/B hold is active, and the selected profile has a
    /// correction to play.
    pub systemwide_correction_active: bool,
    /// Active profile id, when the store has one.
    pub active_profile_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    Hello { version: u32 },
    Status,
    Subscribe,
    DisableSystemwideCorrection,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMessage {
    Hello {
        version: u32,
        protocol: &'static str,
    },
    Status {
        #[serde(flatten)]
        status: IpcStatus,
    },
    DisableSystemwideCorrection {
        ok: bool,
        #[serde(flatten)]
        status: IpcStatus,
    },
    Error {
        code: &'static str,
        message: String,
    },
}

/// Shared state behind the endpoint. Pure Rust, so handler tests do not need a
/// Tauri application or a GUI.
pub struct IpcCore {
    correction: Arc<Mutex<CorrectionControl>>,
    store: ProfileStore,
    audio_runs: Arc<dyn Fn() -> bool + Send + Sync>,
    event_sink: Option<Arc<dyn Fn(IpcStatus) + Send + Sync>>,
}

impl IpcCore {
    /// Build the core around the live correction control and profile store.
    /// `audio_runs` says whether the live system audio path plays now.
    pub fn new(
        correction: Arc<Mutex<CorrectionControl>>,
        store: ProfileStore,
        audio_runs: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            correction,
            store,
            audio_runs,
            event_sink: None,
        }
    }

    /// Add a UI notification sink (the Tauri event emitter in production).
    pub fn with_event_sink(mut self, sink: Arc<dyn Fn(IpcStatus) + Send + Sync>) -> Self {
        self.event_sink = Some(sink);
        self
    }

    /// Current status, read from the live audio path, the correction stage and
    /// the profile store.
    pub fn status(&self) -> IpcStatus {
        // Asked before the correction lock: it takes the lock of the audio path.
        let audio_runs = (self.audio_runs)();
        let corrects = match self.correction.lock() {
            Ok(control) => control.corrects(),
            Err(poisoned) => poisoned.into_inner().corrects(),
        };
        let active_profile_id = self.store.active_id().ok().flatten();
        IpcStatus {
            systemwide_correction_active: audio_runs && corrects && active_profile_id.is_some(),
            active_profile_id,
        }
    }

    /// Perform the same action as switching the UI Correction switch off.
    ///
    /// Returns an error only when the correction stage rejects the settings;
    /// the stage keeps its previous state in that case. Never bypasses the
    /// plugin and never writes plugin state.
    pub fn disable_systemwide_correction(&self) -> Result<IpcStatus, String> {
        match self.correction.lock() {
            Ok(mut control) => control.set_enabled(false)?,
            Err(poisoned) => poisoned.into_inner().set_enabled(false)?,
        };
        let status = self.status();
        self.publish(status.clone());
        Ok(status)
    }

    fn publish(&self, status: IpcStatus) {
        if let Some(sink) = &self.event_sink {
            sink(status);
        }
    }
}

/// Socket path inside the desktop app's data directory, or on Linux inside
/// `$XDG_RUNTIME_DIR/com.neutrafi.eq` when set. Must match the plugin's
/// `nf_plugin::ipc::default_socket_path`.
pub fn socket_path(app_data_dir: &Path) -> PathBuf {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return PathBuf::from(path);
    }
    #[cfg(target_os = "linux")]
    if let Some(path) = runtime_socket_path(std::env::var_os("XDG_RUNTIME_DIR")) {
        return path;
    }
    #[cfg(windows)]
    {
        let _ = app_data_dir;
        local_ipc::windows_default_pipe_path("plugin-ipc").unwrap_or_default()
    }
    #[cfg(not(windows))]
    app_data_dir.join("run").join(SOCKET_FILE)
}

/// `$XDG_RUNTIME_DIR/com.neutrafi.eq/plugin-ipc.sock`. A relative value is
/// invalid per the XDG spec and ignored, as the plugin does.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn runtime_socket_path(runtime_dir: Option<std::ffi::OsString>) -> Option<PathBuf> {
    runtime_dir
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("com.neutrafi.eq").join(SOCKET_FILE))
}

/// Running endpoint. Dropping it stops the accept loop and removes the socket.
#[cfg(any(unix, windows))]
pub struct PluginIpcServer {
    _server: local_ipc::LocalServer,
}

#[cfg(any(unix, windows))]
impl PluginIpcServer {
    /// Bind the socket under the app data directory and start accepting.
    pub fn start(app_data_dir: &Path, core: Arc<IpcCore>) -> io::Result<Self> {
        Self::start_at(socket_path(app_data_dir), core)
    }

    /// Bind an explicit path (tests and development overrides).
    pub fn start_at(path: PathBuf, core: Arc<IpcCore>) -> io::Result<Self> {
        let server = local_ipc::serve_at(
            path,
            "nf-plugin-ipc",
            Arc::new(move |stream, shutdown| {
                handle_client(stream, Arc::clone(&core), shutdown);
            }),
        )?;
        Ok(Self { _server: server })
    }
}

#[cfg(not(any(unix, windows)))]
pub struct PluginIpcServer;
#[cfg(not(any(unix, windows)))]
impl PluginIpcServer {
    pub fn start(_app_data_dir: &Path, _core: Arc<IpcCore>) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "plugin IPC is unavailable",
        ))
    }
}

#[cfg(any(unix, windows))]
fn handle_client(stream: local_ipc::Connection, core: Arc<IpcCore>, shutdown: Arc<AtomicBool>) {
    let _ = stream.set_read_timeout(Some(POLL_INTERVAL));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    handle_protocol(stream, writer, core, shutdown);
}

#[cfg(any(unix, windows))]
fn handle_protocol(
    stream: impl Read,
    mut writer: impl Write,
    core: Arc<IpcCore>,
    shutdown: Arc<AtomicBool>,
) {
    let mut reader = BufReader::new(stream);
    let mut partial = Vec::new();
    let mut hello_done = false;
    let mut subscribed = false;
    let mut last_status: Option<IpcStatus> = None;

    while !shutdown.load(Ordering::Acquire) {
        match local_ipc::read_message_line(&mut reader, &mut partial, MAX_MESSAGE_BYTES) {
            Ok(local_ipc::ReadLine::Eof) => return,
            Ok(local_ipc::ReadLine::TooLarge(read)) => {
                let _ = send(
                    &mut writer,
                    &ServerMessage::Error {
                        code: "message_too_large",
                        message: format!("message is {read} bytes, above {MAX_MESSAGE_BYTES}"),
                    },
                );
                return;
            }
            Ok(local_ipc::ReadLine::Line(line)) => {
                let message: ClientMessage = match serde_json::from_str(line.trim()) {
                    Ok(message) => message,
                    Err(error) => {
                        let _ = send(
                            &mut writer,
                            &ServerMessage::Error {
                                code: "invalid_message",
                                message: error.to_string(),
                            },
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
                                protocol: PROTOCOL_NAME,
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
                            &ServerMessage::Error {
                                code: "version_unsupported",
                                message: format!(
                                    "desktop speaks plugin IPC v{PROTOCOL_VERSION}; client sent v{version}"
                                ),
                            },
                        );
                        return;
                    }
                    _ if !hello_done => {
                        let _ = send(
                            &mut writer,
                            &ServerMessage::Error {
                                code: "hello_required",
                                message: "send hello before any other message".to_string(),
                            },
                        );
                        return;
                    }
                    ClientMessage::Status => {
                        let status = core.status();
                        last_status = Some(status.clone());
                        if send(&mut writer, &ServerMessage::Status { status }).is_err() {
                            return;
                        }
                    }
                    ClientMessage::Subscribe => {
                        subscribed = true;
                        let status = core.status();
                        last_status = Some(status.clone());
                        if send(&mut writer, &ServerMessage::Status { status }).is_err() {
                            return;
                        }
                    }
                    ClientMessage::DisableSystemwideCorrection => {
                        let response = match core.disable_systemwide_correction() {
                            Ok(status) => {
                                ServerMessage::DisableSystemwideCorrection { ok: true, status }
                            }
                            Err(message) => ServerMessage::Error {
                                code: "disable_failed",
                                message,
                            },
                        };
                        if send(&mut writer, &response).is_err() {
                            return;
                        }
                        if let ServerMessage::DisableSystemwideCorrection { status, .. } = &response
                        {
                            last_status = Some(status.clone());
                        }
                    }
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut =>
            {
                if subscribed {
                    let status = core.status();
                    if last_status.as_ref() != Some(&status) {
                        last_status = Some(status.clone());
                        if send(&mut writer, &ServerMessage::Status { status }).is_err() {
                            return;
                        }
                    }
                }
            }
            Err(_) => return,
        }
    }
}

#[cfg(any(unix, windows))]
fn send(writer: &mut impl Write, message: &ServerMessage) -> io::Result<()> {
    let text = serde_json::to_string(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    writer.write_all(text.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[cfg(all(test, any(unix, windows)))]
mod tests;
