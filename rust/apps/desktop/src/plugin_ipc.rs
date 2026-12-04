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

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[cfg(windows)]
#[path = "../../../crates/nf-plugin/src/ipc_windows.rs"]
mod windows_transport;

use crate::correction_commands::CorrectionControl;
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
#[cfg(unix)]
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Status reported to the plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcStatus {
    /// The desktop Correction switch is on, no A/B hold is active, and a
    /// profile is selected.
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
    event_sink: Option<Arc<dyn Fn(IpcStatus) + Send + Sync>>,
}

impl IpcCore {
    /// Build the core around the live correction control and profile store.
    pub fn new(correction: Arc<Mutex<CorrectionControl>>, store: ProfileStore) -> Self {
        Self {
            correction,
            store,
            event_sink: None,
        }
    }

    /// Add a UI notification sink (the Tauri event emitter in production).
    pub fn with_event_sink(mut self, sink: Arc<dyn Fn(IpcStatus) + Send + Sync>) -> Self {
        self.event_sink = Some(sink);
        self
    }

    /// Current status, read from the live correction stage and profile store.
    pub fn status(&self) -> IpcStatus {
        let control = match self.correction.lock() {
            Ok(control) => control,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.status_for(&control)
    }

    fn status_for(&self, control: &CorrectionControl) -> IpcStatus {
        let active_profile_id = self.store.active_id().ok().flatten();
        IpcStatus {
            systemwide_correction_active: active_profile_id.is_some()
                && control.is_enabled()
                && !control.is_bypassed(),
            active_profile_id,
        }
    }

    /// Perform the same action as switching the UI Correction switch off.
    ///
    /// Returns an error only when the correction stage rejects the settings;
    /// the stage keeps its previous state in that case. Never bypasses the
    /// plugin and never writes plugin state.
    pub fn disable_systemwide_correction(&self) -> Result<IpcStatus, String> {
        let status = {
            let mut control = match self.correction.lock() {
                Ok(control) => control,
                Err(poisoned) => poisoned.into_inner(),
            };
            control.set_enabled(false)?;
            self.status_for(&control)
        };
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
        windows_transport::default_path().unwrap_or_default()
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
#[cfg(unix)]
pub struct PluginIpcServer {
    path: PathBuf,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[cfg(unix)]
impl PluginIpcServer {
    /// Bind the socket under the app data directory and start accepting.
    pub fn start(app_data_dir: &Path, core: Arc<IpcCore>) -> io::Result<Self> {
        Self::start_at(socket_path(app_data_dir), core)
    }

    /// Bind an explicit path (tests and development overrides).
    pub fn start_at(path: PathBuf, core: Arc<IpcCore>) -> io::Result<Self> {
        use std::fs;
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        use std::os::unix::net::{UnixListener, UnixStream};

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
            // Only the current user may traverse the runtime directory.
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_socket() => {
                // A running instance still answers: keep its endpoint rather
                // than orphaning it.
                if UnixStream::connect(&path).is_ok() {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("another Neutrafi instance serves `{}`", path.display()),
                    ));
                }
                // A crashed process left the socket behind. Unlink before
                // binding so a crash does not require a manual clean-up.
                fs::remove_file(&path)?;
            }
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("refusing to replace non-socket path `{}`", path.display()),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown);
        let thread_core = Arc::clone(&core);
        let thread_path = path.clone();
        let handle = thread::Builder::new()
            .name("nf-plugin-ipc-server".to_string())
            .spawn(move || accept_loop(listener, thread_path, thread_core, thread_shutdown))?;

        Ok(Self {
            path,
            shutdown,
            handle: Some(handle),
        })
    }
}

#[cfg(unix)]
impl Drop for PluginIpcServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(windows)]
pub struct PluginIpcServer {
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[cfg(windows)]
impl PluginIpcServer {
    pub fn start(app_data_dir: &Path, core: Arc<IpcCore>) -> io::Result<Self> {
        Self::start_at(socket_path(app_data_dir), core)
    }

    /// Serve an explicit `\\.\pipe\` name (tests and development overrides).
    pub fn start_at(path: PathBuf, core: Arc<IpcCore>) -> io::Result<Self> {
        let first = windows_transport::listen(&path, true)?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown);
        let handle = thread::Builder::new()
            .name("nf-plugin-ipc-server".to_string())
            .spawn(move || {
                let mut listener = first;
                while !thread_shutdown.load(Ordering::Acquire) {
                    match windows_transport::accept(&listener) {
                        Ok(true) => {
                            let next = match windows_transport::listen(&path, false) {
                                Ok(next) => next,
                                Err(_) => break,
                            };
                            let stream = windows_transport::PipeStream::new(std::mem::replace(
                                &mut listener,
                                next,
                            ));
                            let client_core = Arc::clone(&core);
                            let client_shutdown = Arc::clone(&thread_shutdown);
                            let _ = thread::Builder::new()
                                .name("nf-plugin-ipc-client".to_string())
                                .spawn(move || {
                                    if let Ok(writer) = stream.try_clone() {
                                        handle_protocol(
                                            stream,
                                            writer,
                                            client_core,
                                            client_shutdown,
                                        );
                                    }
                                });
                        }
                        Ok(false) => thread::sleep(Duration::from_millis(25)),
                        Err(_) => match windows_transport::listen(&path, false) {
                            Ok(next) => listener = next,
                            Err(_) => break,
                        },
                    }
                }
            })?;
        Ok(Self {
            shutdown,
            handle: Some(handle),
        })
    }
}

#[cfg(windows)]
impl Drop for PluginIpcServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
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

#[cfg(unix)]
fn accept_loop(
    listener: std::os::unix::net::UnixListener,
    path: PathBuf,
    core: Arc<IpcCore>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _address)) => {
                let client_core = Arc::clone(&core);
                let client_shutdown = Arc::clone(&shutdown);
                let _ = thread::Builder::new()
                    .name("nf-plugin-ipc-client".to_string())
                    .spawn(move || handle_client(stream, client_core, client_shutdown));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
    // `Drop` also removes the file; doing it here as well makes a test that
    // drops the server while a client thread is still unwinding deterministic.
    let _ = std::fs::remove_file(path);
}

#[cfg(unix)]
fn handle_client(
    stream: std::os::unix::net::UnixStream,
    core: Arc<IpcCore>,
    shutdown: Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(POLL_INTERVAL));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(_) => return,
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
    let mut hello_done = false;
    let mut subscribed = false;
    let mut last_status: Option<IpcStatus> = None;

    while !shutdown.load(Ordering::Acquire) {
        let mut line = String::new();
        match reader
            .by_ref()
            .take((MAX_MESSAGE_BYTES + 1) as u64)
            .read_line(&mut line)
        {
            Ok(0) => return,
            Ok(read) if read > MAX_MESSAGE_BYTES => {
                let _ = send(
                    &mut writer,
                    &ServerMessage::Error {
                        code: "message_too_large",
                        message: format!("message is {read} bytes, above {MAX_MESSAGE_BYTES}"),
                    },
                );
                return;
            }
            Ok(_) => {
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
mod tests {
    use super::*;
    use nf_correction::{CorrectionSettings, CorrectionSource};
    use nf_eq::{Channel, FilterKind, ParametricBand};
    #[cfg(unix)]
    use std::io::{BufRead, BufReader, Write};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicU64;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TestRig {
        root: PathBuf,
        path: PathBuf,
        control: Arc<Mutex<CorrectionControl>>,
        store: ProfileStore,
        events: Arc<Mutex<Vec<IpcStatus>>>,
    }

    impl TestRig {
        fn new(name: &str) -> Self {
            let unique = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "nf-desktop-ipc-{}-{unique}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let store = ProfileStore::new(root.join("profiles"));
            store.ensure_seeded().expect("seed profile store");
            let control = Arc::new(Mutex::new(CorrectionControl::default()));
            control
                .lock()
                .expect("control")
                .set_settings(CorrectionSettings {
                    enabled: true,
                    source: CorrectionSource::Room,
                    bands: vec![ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 80.0,
                        gain_db: -4.0,
                        q: 2.0,
                        channel: Channel::Both,
                    }],
                    preamp_db: -2.0,
                })
                .expect("enable correction");
            let events = Arc::new(Mutex::new(Vec::new()));
            #[cfg(unix)]
            let path = root.join("run").join(SOCKET_FILE);
            #[cfg(windows)]
            let path = PathBuf::from(format!(
                r"\\.\pipe\nf-desktop-ipc-{}-{unique}-{name}",
                std::process::id()
            ));
            Self {
                root,
                path,
                control,
                store,
                events,
            }
        }

        fn core(&self) -> Arc<IpcCore> {
            let events = Arc::clone(&self.events);
            Arc::new(
                IpcCore::new(Arc::clone(&self.control), self.store.clone()).with_event_sink(
                    Arc::new(move |status| events.lock().expect("events").push(status)),
                ),
            )
        }
    }

    impl Drop for TestRig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[cfg(unix)]
    fn read_json_line(reader: &mut BufReader<std::os::unix::net::UnixStream>) -> String {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read response");
        assert!(!line.is_empty(), "server closed unexpectedly");
        line.trim().to_string()
    }

    #[cfg(unix)]
    #[test]
    fn handler_hello_status_disable_and_event() {
        let rig = TestRig::new("handler");
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        let stream = std::os::unix::net::UnixStream::connect(rig.path.clone()).expect("connect");
        let mut writer = stream.try_clone().expect("writer");
        let mut reader = BufReader::new(stream);

        writeln!(writer, "{{\"type\":\"hello\",\"version\":1}}").expect("hello");
        writer.flush().expect("flush");
        let hello = read_json_line(&mut reader);
        assert!(hello.contains("\"type\":\"hello\""), "{hello}");
        assert!(hello.contains("\"version\":1"), "{hello}");

        writeln!(writer, "{{\"type\":\"status\"}}").expect("status");
        writer.flush().expect("flush");
        let status = read_json_line(&mut reader);
        assert!(
            status.contains("\"systemwideCorrectionActive\":true"),
            "{status}"
        );
        assert!(
            status.contains("\"activeProfileId\":\"studio-room\""),
            "{status}"
        );

        writeln!(writer, "{{\"type\":\"subscribe\"}}").expect("subscribe");
        writer.flush().expect("flush");
        let initial = read_json_line(&mut reader);
        assert!(initial.contains("\"systemwideCorrectionActive\":true"));

        writeln!(writer, "{{\"type\":\"disable_systemwide_correction\"}}").expect("disable");
        writer.flush().expect("flush");
        let response = read_json_line(&mut reader);
        assert!(
            response.contains("\"type\":\"disable_systemwide_correction\""),
            "{response}"
        );
        assert!(response.contains("\"ok\":true"), "{response}");
        assert!(
            response.contains("\"systemwideCorrectionActive\":false"),
            "{response}"
        );

        assert!(!rig.control.lock().expect("control").is_enabled());
        let events = rig.events.lock().expect("events");
        assert_eq!(events.len(), 1);
        assert!(!events[0].systemwide_correction_active);
        assert_eq!(events[0].active_profile_id.as_deref(), Some("studio-room"));
        drop(events);
        drop(server);
    }

    #[cfg(unix)]
    #[test]
    fn subscribe_pushes_status_changes_from_another_thread() {
        let rig = TestRig::new("subscribe");
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        let stream = std::os::unix::net::UnixStream::connect(rig.path.clone()).expect("connect");
        let mut writer = stream.try_clone().expect("writer");
        let mut reader = BufReader::new(stream);
        writeln!(writer, "{{\"type\":\"hello\",\"version\":1}}").expect("hello");
        writeln!(writer, "{{\"type\":\"subscribe\"}}").expect("subscribe");
        writer.flush().expect("flush");
        assert!(read_json_line(&mut reader).contains("\"type\":\"hello\""));
        assert!(read_json_line(&mut reader).contains("\"systemwideCorrectionActive\":true"));

        // Change the live stage, as the UI Correction switch does.
        rig.control
            .lock()
            .expect("control")
            .set_enabled(false)
            .expect("disable");
        let pushed = read_json_line(&mut reader);
        assert!(
            pushed.contains("\"systemwideCorrectionActive\":false"),
            "{pushed}"
        );
        drop(server);
    }

    #[cfg(unix)]
    #[test]
    fn socket_is_private_and_stale_sockets_are_replaced() {
        let rig = TestRig::new("permissions");
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        let mode = std::fs::metadata(&rig.path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "socket mode {mode:o}");
        let directory_mode = std::fs::metadata(rig.path.parent().expect("parent"))
            .expect("directory metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(directory_mode, 0o700, "directory mode {directory_mode:o}");
        drop(server);

        // A second server may bind the same path after a clean stop.
        let again = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("rebind");
        drop(again);

        // A crash leaves the socket file with nobody listening on it.
        drop(std::os::unix::net::UnixListener::bind(&rig.path).expect("stale socket"));
        assert!(rig.path.exists());
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("replace");
        drop(server);
    }

    #[cfg(unix)]
    #[test]
    fn a_live_socket_is_never_taken_over() {
        let rig = TestRig::new("live");
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        let Err(error) = PluginIpcServer::start_at(rig.path.clone(), rig.core()) else {
            panic!("a second server replaced a live endpoint");
        };
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        std::os::unix::net::UnixStream::connect(&rig.path).expect("first server still serves");
        drop(server);
    }

    // Unix-style absolute paths are not absolute on Windows.
    #[cfg(unix)]
    #[test]
    fn linux_runtime_socket_path() {
        assert_eq!(
            runtime_socket_path(Some("/run/user/1000".into())).as_deref(),
            Some(Path::new("/run/user/1000/com.neutrafi.eq/plugin-ipc.sock"))
        );
        assert_eq!(runtime_socket_path(Some("relative".into())), None);
        assert_eq!(runtime_socket_path(None), None);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_versions_and_messages_before_hello() {
        let rig = TestRig::new("version");
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        let stream = std::os::unix::net::UnixStream::connect(rig.path.clone()).expect("connect");
        let mut writer = stream.try_clone().expect("writer");
        let mut reader = BufReader::new(stream);
        writeln!(writer, "{{\"type\":\"status\"}}").expect("status");
        writer.flush().expect("flush");
        let error = read_json_line(&mut reader);
        assert!(error.contains("hello_required"), "{error}");
        drop(server);

        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        let stream = std::os::unix::net::UnixStream::connect(rig.path.clone()).expect("connect");
        let mut writer = stream.try_clone().expect("writer");
        let mut reader = BufReader::new(stream);
        writeln!(writer, "{{\"type\":\"hello\",\"version\":99}}").expect("hello");
        writer.flush().expect("flush");
        let error = read_json_line(&mut reader);
        assert!(error.contains("version_unsupported"), "{error}");
        drop(server);
    }

    #[test]
    fn plugin_client_and_desktop_server_work_end_to_end() {
        let rig = TestRig::new("e2e");
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        let client = nf_plugin::ipc::IpcClient::spawn_at(Some(rig.path.clone()));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = client.snapshot().status {
                assert!(status.systemwide_correction_active);
                assert_eq!(status.active_profile_id.as_deref(), Some("studio-room"));
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "client never connected"
            );
            std::thread::sleep(Duration::from_millis(20));
        }

        assert!(client.request_disable_systemwide());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let snapshot = client.snapshot();
            if snapshot
                .status
                .as_ref()
                .is_some_and(|status| !status.systemwide_correction_active)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "client never saw the disabled status"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!rig.control.lock().expect("control").is_enabled());
        assert_eq!(rig.events.lock().expect("events").len(), 1);
        drop(client);
        drop(server);
    }

    #[test]
    fn plugin_client_fails_open_and_reconnects_after_a_desktop_restart() {
        let rig = TestRig::new("restart");
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !done() {
                assert!(std::time::Instant::now() < deadline, "timed out: {what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let client = nf_plugin::ipc::IpcClient::spawn_at(Some(rig.path.clone()));
        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
        wait("first connect", &|| client.snapshot().status.is_some());

        // The desktop quits: the client drops its status and keeps retrying.
        drop(server);
        wait("disconnect", &|| !client.is_connected());
        assert_eq!(client.snapshot().systemwide_correction_active(), None);
        assert!(!client.request_disable_systemwide());

        let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("restart");
        wait("reconnect", &|| {
            client.snapshot().systemwide_correction_active() == Some(true)
        });
        drop(client);
        drop(server);
    }
}
