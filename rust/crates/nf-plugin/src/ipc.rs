//! Local control endpoint between the plugin editor and the Neutrafi
//! desktop app.
//!
//! This client talks to a local Unix domain socket or Windows named pipe.
//! It never opens a network socket. All I/O happens on a dedicated background thread; the GUI
//! thread only reads a small snapshot and sends commands over a channel, and
//! the audio thread never touches this module.
//!
//! The protocol is documented in `docs/protocol/PLUGIN_IPC.md`. The desktop
//! endpoint is authoritative while connected: its `status` message replaces
//! the `active.json` polling heuristic for the double-correction warning.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
#[path = "ipc_windows.rs"]
// The server half (`listen`, `accept`) is used by the desktop app, which
// includes this file by path.
#[cfg_attr(not(test), allow(dead_code))]
mod windows_transport;

/// Protocol version understood by this client.
pub const PROTOCOL_VERSION: u32 = 1;
/// Environment override used by tests and by development builds.
pub const SOCKET_ENV: &str = "NEUTRAFI_PLUGIN_IPC";
const MAX_MESSAGE_BYTES: usize = 8 * 1024;
#[cfg(unix)]
const READ_TIMEOUT: Duration = Duration::from_millis(250);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const MIN_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_secs(4);
const KEEPALIVE: Duration = Duration::from_secs(3);

/// Status published by the desktop endpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcStatus {
    /// The desktop's systemwide Correction switch is on.
    pub systemwide_correction_active: bool,
    /// Active desktop profile, when the store has one.
    pub active_profile_id: Option<String>,
}

/// Last known connection and desktop status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IpcSnapshot {
    /// A handshake-validated connection is open.
    pub connected: bool,
    /// Most recent status message, if one has arrived.
    pub status: Option<IpcStatus>,
    /// Last connection or protocol error, for diagnostics.
    pub last_error: Option<String>,
}

impl IpcSnapshot {
    /// Whether the desktop reports systemwide correction as active. A
    /// disconnected client has no opinion; the caller keeps the file fallback.
    pub fn systemwide_correction_active(&self) -> Option<bool> {
        if self.connected {
            self.status
                .as_ref()
                .map(|status| status.systemwide_correction_active)
        } else {
            None
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    Hello { version: u32 },
    Status,
    Subscribe,
    DisableSystemwideCorrection,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMessage {
    Hello {
        version: u32,
        protocol: String,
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
        code: String,
        message: String,
    },
}

enum ClientCommand {
    DisableSystemwide,
    Stop,
}

/// Background client for the desktop endpoint.
///
/// Dropping the client stops the thread. Prefer [`IpcClient::snapshot`] over
/// blocking calls on the GUI thread.
pub struct IpcClient {
    shared: Arc<Mutex<IpcSnapshot>>,
    commands: Option<Sender<ClientCommand>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl IpcClient {
    /// Spawn a client pointed at the default desktop socket path (or the
    /// `NEUTRAFI_PLUGIN_IPC` override). Returns a disabled client on
    /// platforms without a local endpoint and when no path can be resolved.
    pub fn spawn() -> Self {
        Self::spawn_at(default_socket_path())
    }

    /// Spawn a client for an explicit socket path. `None` disables IPC, which
    /// keeps tests and unsupported platforms offline without retry threads.
    pub fn spawn_at(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            return Self::disabled();
        };
        let shared = Arc::new(Mutex::new(IpcSnapshot {
            connected: false,
            status: None,
            last_error: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (commands, receiver) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("nf-plugin-ipc".to_string())
            .spawn(move || client_loop(path, thread_shared, receiver, thread_stop))
            .ok();
        if handle.is_none() {
            if let Ok(mut snapshot) = shared.lock() {
                snapshot.last_error = Some("could not start the IPC thread".to_string());
            }
        }
        Self {
            shared,
            commands: Some(commands),
            stop,
            handle,
        }
    }

    /// A static connected client with a pre-seeded snapshot, for editor tests
    /// that need to exercise the IPC-preferred status without a socket.
    #[cfg(test)]
    pub(crate) fn for_test(snapshot: IpcSnapshot) -> Self {
        Self {
            shared: Arc::new(Mutex::new(snapshot)),
            commands: None,
            stop: Arc::new(AtomicBool::new(true)),
            handle: None,
        }
    }

    /// A client that never connects and spawns no thread. Used when the
    /// platform has no endpoint and by editor unit tests.
    pub fn disabled() -> Self {
        Self {
            shared: Arc::new(Mutex::new(IpcSnapshot::default())),
            commands: None,
            stop: Arc::new(AtomicBool::new(true)),
            handle: None,
        }
    }

    /// Latest connection and desktop status. Cheap: one short mutex lock.
    pub fn snapshot(&self) -> IpcSnapshot {
        match self.shared.lock() {
            Ok(snapshot) => snapshot.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Whether the handshake completed and the socket is still open.
    pub fn is_connected(&self) -> bool {
        self.snapshot().connected
    }

    /// Ask the desktop to turn its systemwide Correction switch off. Returns
    /// `false` when the endpoint is not connected or the worker thread has
    /// stopped, so the editor can keep the instruction-only fallback.
    pub fn request_disable_systemwide(&self) -> bool {
        if !self.is_connected() {
            return false;
        }
        self.commands
            .as_ref()
            .is_some_and(|commands| commands.send(ClientCommand::DisableSystemwide).is_ok())
    }
}

impl Drop for IpcClient {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(commands) = &self.commands {
            let _ = commands.send(ClientCommand::Stop);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Default socket path used by both the plugin and the desktop app.
///
/// Mirrors the Tauri app-data directory for `com.neutrafi.eq` plus `run`.
/// The desktop app passes its own `app_data_dir()` to the server, so this
/// function only needs to agree on macOS and Linux layouts. Linux prefers
/// `$XDG_RUNTIME_DIR/com.neutrafi.eq`, the per-user place for sockets.
pub fn default_socket_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return Some(PathBuf::from(path));
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("com.neutrafi.eq")
                .join("run")
                .join("plugin-ipc.sock"),
        )
    }

    #[cfg(target_os = "linux")]
    {
        linux_socket_path(|name| std::env::var_os(name))
    }

    #[cfg(windows)]
    {
        windows_transport::default_path().ok()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

/// Linux endpoint: `$XDG_RUNTIME_DIR/com.neutrafi.eq/plugin-ipc.sock`, else
/// Tauri's app-data layout (`$XDG_DATA_HOME`, else `~/.local/share`). Relative
/// XDG values are ignored, as the XDG spec and Tauri's path resolver do. Pure
/// over `var` so the rules are tested on every host.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_socket_path(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(runtime) = absolute("XDG_RUNTIME_DIR") {
        return Some(runtime.join("com.neutrafi.eq").join("plugin-ipc.sock"));
    }
    let data = match absolute("XDG_DATA_HOME") {
        Some(data) => data,
        None => PathBuf::from(var("HOME")?).join(".local").join("share"),
    };
    Some(
        data.join("com.neutrafi.eq")
            .join("run")
            .join("plugin-ipc.sock"),
    )
}

fn set_snapshot(shared: &Arc<Mutex<IpcSnapshot>>, next: IpcSnapshot) {
    if let Ok(mut snapshot) = shared.lock() {
        *snapshot = next;
    }
}

fn set_connected(shared: &Arc<Mutex<IpcSnapshot>>, status: Option<IpcStatus>) {
    let mut snapshot = match shared.lock() {
        Ok(snapshot) => snapshot,
        Err(poisoned) => poisoned.into_inner(),
    };
    snapshot.connected = true;
    snapshot.last_error = None;
    if status.is_some() {
        snapshot.status = status;
    }
}

fn set_disconnected(shared: &Arc<Mutex<IpcSnapshot>>, error: Option<String>) {
    let mut snapshot = match shared.lock() {
        Ok(snapshot) => snapshot,
        Err(poisoned) => poisoned.into_inner(),
    };
    snapshot.connected = false;
    snapshot.status = None;
    snapshot.last_error = error;
}

fn client_loop(
    path: PathBuf,
    shared: Arc<Mutex<IpcSnapshot>>,
    commands: Receiver<ClientCommand>,
    stop: Arc<AtomicBool>,
) {
    let mut backoff = MIN_BACKOFF;
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }

        match connect_and_run(&path, &shared, &commands, &stop) {
            Ok(()) => {
                backoff = MIN_BACKOFF;
                // The desktop closed the connection (for example it quit):
                // drop its status now so the editor falls back to the file
                // heuristic instead of trusting it during the reconnect wait.
                set_disconnected(&shared, None);
            }
            Err(error) => {
                set_disconnected(&shared, Some(error.to_string()));
            }
        }

        if stop.load(Ordering::Acquire) {
            break;
        }

        // Wait before reconnecting, but stay responsive to the stop command
        // and to a Disable click made while reconnecting.
        let deadline = Instant::now() + backoff;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait = remaining.min(Duration::from_millis(100));
            match commands.recv_timeout(wait) {
                Ok(ClientCommand::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(ClientCommand::DisableSystemwide) => {
                    if let Ok(mut snapshot) = shared.lock() {
                        snapshot.last_error =
                            Some("the desktop endpoint is not connected".to_string());
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

#[cfg(unix)]
fn connect_and_run(
    path: &PathBuf,
    shared: &Arc<Mutex<IpcSnapshot>>,
    commands: &Receiver<ClientCommand>,
    stop: &Arc<AtomicBool>,
) -> io::Result<()> {
    use std::os::unix::net::UnixStream;

    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
    let writer = stream.try_clone()?;
    run_stream(stream, writer, shared, commands, stop)
}

#[cfg(windows)]
fn connect_and_run(
    path: &std::path::Path,
    shared: &Arc<Mutex<IpcSnapshot>>,
    commands: &Receiver<ClientCommand>,
    stop: &Arc<AtomicBool>,
) -> io::Result<()> {
    let stream = windows_transport::connect(path)?;
    let writer = stream.try_clone()?;
    run_stream(stream, writer, shared, commands, stop)
}

#[cfg(any(unix, windows))]
fn run_stream(
    stream: impl Read,
    mut writer: impl Write,
    shared: &Arc<Mutex<IpcSnapshot>>,
    commands: &Receiver<ClientCommand>,
    stop: &Arc<AtomicBool>,
) -> io::Result<()> {
    write_message(
        &mut writer,
        &ClientMessage::Hello {
            version: PROTOCOL_VERSION,
        },
    )?;

    let mut reader = BufReader::new(stream);
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let line = loop {
        match read_line(&mut reader, MAX_MESSAGE_BYTES) {
            Ok(Some(line)) => break line,
            Ok(None) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "no hello response",
                ))
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) && Instant::now() < deadline
                    && !stop.load(Ordering::Acquire) =>
            {
                continue
            }
            Err(error) => return Err(error),
        }
    };
    let message: ServerMessage = serde_json::from_str(&line)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    match message {
        ServerMessage::Hello { version, protocol } => {
            if version != PROTOCOL_VERSION {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "desktop speaks plugin IPC v{version}, this plugin speaks v{PROTOCOL_VERSION}"
                    ),
                ));
            }
            if protocol != "neutrafi.plugin-ipc" {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unexpected desktop protocol `{protocol}`"),
                ));
            }
        }
        ServerMessage::Error { code, message } => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("desktop rejected hello ({code}): {message}"),
            ));
        }
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unexpected hello response: {other:?}"),
            ));
        }
    }

    set_connected(shared, None);
    write_message(&mut writer, &ClientMessage::Status)?;
    write_message(&mut writer, &ClientMessage::Subscribe)?;
    writer.flush()?;

    let mut last_keepalive = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                ClientCommand::Stop => return Ok(()),
                ClientCommand::DisableSystemwide => {
                    write_message(&mut writer, &ClientMessage::DisableSystemwideCorrection)?;
                    writer.flush()?;
                }
            }
        }

        match read_line(&mut reader, MAX_MESSAGE_BYTES) {
            Ok(Some(line)) => {
                if let Ok(message) = serde_json::from_str::<ServerMessage>(&line) {
                    match message {
                        ServerMessage::Status { status } => {
                            set_snapshot(
                                shared,
                                IpcSnapshot {
                                    connected: true,
                                    status: Some(status),
                                    last_error: None,
                                },
                            );
                        }
                        ServerMessage::DisableSystemwideCorrection { ok, status } => {
                            set_snapshot(
                                shared,
                                IpcSnapshot {
                                    connected: true,
                                    status: Some(status),
                                    last_error: if ok {
                                        None
                                    } else {
                                        Some(
                                            "Neutrafi could not disable systemwide correction"
                                                .to_string(),
                                        )
                                    },
                                },
                            );
                        }
                        ServerMessage::Error { code, message } => {
                            let mut snapshot = match shared.lock() {
                                Ok(snapshot) => snapshot,
                                Err(poisoned) => poisoned.into_inner(),
                            };
                            snapshot.last_error = Some(format!("{code}: {message}"));
                        }
                        ServerMessage::Hello { .. } => {}
                    }
                }
            }
            Ok(None) => return Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut =>
            {
                if last_keepalive.elapsed() >= KEEPALIVE {
                    write_message(&mut writer, &ClientMessage::Status)?;
                    writer.flush()?;
                    last_keepalive = Instant::now();
                }
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn connect_and_run(
    _path: &PathBuf,
    _shared: &Arc<Mutex<IpcSnapshot>>,
    _commands: &Receiver<ClientCommand>,
    _stop: &Arc<AtomicBool>,
) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the plugin IPC endpoint is not implemented on this platform",
    ))
}

fn write_message(writer: &mut impl Write, message: &ClientMessage) -> io::Result<()> {
    let text = serde_json::to_string(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    writer.write_all(text.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Read one newline-terminated JSON line. Returns `Ok(None)` on EOF and lets
/// timeout errors surface so the caller can run its command loop.
fn read_line(reader: &mut impl BufRead, max: usize) -> io::Result<Option<String>> {
    let mut line = String::new();
    // Cap the allocation before reading: a local peer must not be able to make
    // the plugin allocate an unbounded line.
    let read = reader
        .by_ref()
        .take((max + 1) as u64)
        .read_line(&mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if read > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("plugin IPC message is {read} bytes, above the {max}-byte limit"),
        ));
    }
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return Ok(Some(String::new()));
    }
    Ok(Some(trimmed.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::io::{BufRead, BufReader, Write};
    use std::path::Path;
    #[cfg(unix)]
    use std::sync::atomic::AtomicU64;

    #[cfg(unix)]
    static NEXT_SOCKET: AtomicU64 = AtomicU64::new(0);

    #[cfg(unix)]
    fn temp_socket(name: &str) -> PathBuf {
        let unique = NEXT_SOCKET.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "nf-plugin-ipc-{}-{unique}-{name}.sock",
            std::process::id()
        ))
    }

    #[cfg(unix)]
    fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = check() {
                return value;
            }
            assert!(Instant::now() < deadline, "timed out waiting for IPC state");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    fn fake_server(path: PathBuf, status: IpcStatus) -> (JoinHandle<()>, Receiver<IpcStatus>) {
        use std::os::unix::net::UnixListener;

        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let listener = UnixListener::bind(&path).expect("bind fake server");
            let (stream, _) = listener.accept().expect("accept plugin client");
            let mut writer = stream.try_clone().expect("clone stream");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).expect("read hello");
            assert!(line.contains("\"hello\""), "expected hello, got {line}");
            assert!(line.contains("\"version\":1"), "expected v1, got {line}");
            writeln!(
                writer,
                "{{\"type\":\"hello\",\"version\":1,\"protocol\":\"neutrafi.plugin-ipc\"}}"
            )
            .expect("write hello");
            writer.flush().expect("flush hello");

            let mut latest = status.clone();
            let mut subscribed = false;
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if line.contains("\"subscribe\"") {
                            subscribed = true;
                            writeln!(
                                writer,
                                "{{\"type\":\"status\",\"systemwideCorrectionActive\":{},\"activeProfileId\":{}}}",
                                latest.systemwide_correction_active,
                                latest
                                    .active_profile_id
                                    .as_deref()
                                    .map(|id| format!("\"{id}\""))
                                    .unwrap_or_else(|| "null".to_string())
                            )
                            .expect("write status");
                            writer.flush().expect("flush status");
                        } else if line.contains("\"disable_systemwide_correction\"") {
                            let next = IpcStatus {
                                systemwide_correction_active: false,
                                active_profile_id: latest.active_profile_id.clone(),
                            };
                            latest = next.clone();
                            writeln!(
                                writer,
                                "{{\"type\":\"disable_systemwide_correction\",\"ok\":true,\"systemwideCorrectionActive\":false,\"activeProfileId\":{}}}",
                                latest
                                    .active_profile_id
                                    .as_deref()
                                    .map(|id| format!("\"{id}\""))
                                    .unwrap_or_else(|| "null".to_string())
                            )
                            .expect("write disable response");
                            writer.flush().expect("flush disable response");
                            let _ = tx.send(latest.clone());
                        } else if line.contains("\"status\"") && subscribed {
                            writeln!(
                                writer,
                                "{{\"type\":\"status\",\"systemwideCorrectionActive\":{},\"activeProfileId\":{}}}",
                                latest.systemwide_correction_active,
                                latest
                                    .active_profile_id
                                    .as_deref()
                                    .map(|id| format!("\"{id}\""))
                                    .unwrap_or_else(|| "null".to_string())
                            )
                            .expect("write polled status");
                            writer.flush().expect("flush polled status");
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                    Err(_) => break,
                }
            }
            let _ = std::fs::remove_file(&path);
        });
        (handle, rx)
    }

    #[cfg(unix)]
    #[test]
    fn connects_reads_status_and_sends_disable() {
        let path = temp_socket("happy");
        let (server, received) = fake_server(
            path.clone(),
            IpcStatus {
                systemwide_correction_active: true,
                active_profile_id: Some("studio-room".to_string()),
            },
        );
        let client = IpcClient::spawn_at(Some(path.clone()));
        wait_for(|| client.is_connected().then_some(()));
        let snapshot = wait_for(|| client.snapshot().status.as_ref().map(|_| client.snapshot()));
        assert_eq!(
            snapshot
                .status
                .as_ref()
                .map(|status| status.systemwide_correction_active),
            Some(true)
        );
        assert_eq!(
            snapshot
                .status
                .as_ref()
                .and_then(|status| status.active_profile_id.as_deref()),
            Some("studio-room")
        );
        assert_eq!(snapshot.systemwide_correction_active(), Some(true));

        assert!(client.request_disable_systemwide());
        let after = wait_for(|| {
            let snapshot = client.snapshot();
            (snapshot.connected
                && snapshot
                    .status
                    .as_ref()
                    .is_some_and(|status| !status.systemwide_correction_active))
            .then_some(snapshot)
        });
        assert_eq!(after.systemwide_correction_active(), Some(false));
        let seen = received
            .recv_timeout(Duration::from_secs(2))
            .expect("server saw disable");
        assert!(!seen.systemwide_correction_active);
        drop(client);
        let _ = server.join();
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn disconnected_client_keeps_retrying_without_blocking_the_gui() {
        let path = temp_socket("missing");
        let client = IpcClient::spawn_at(Some(path.clone()));
        assert!(!client.is_connected());
        assert!(!client.request_disable_systemwide());
        // The background thread may not have attempted the first connect yet.
        wait_for(|| client.snapshot().last_error.map(|_| ()));
        let snapshot = client.snapshot();
        assert!(snapshot.last_error.is_some());
        assert_eq!(snapshot.systemwide_correction_active(), None);
        // Dropping joins the background thread promptly (bounded by the
        // reconnect wait, which is at most 4 s).
        let started = Instant::now();
        drop(client);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn framing_is_one_capped_json_line_per_message() {
        let mut wire = Vec::new();
        write_message(&mut wire, &ClientMessage::Hello { version: 1 }).expect("write hello");
        write_message(&mut wire, &ClientMessage::DisableSystemwideCorrection).expect("write");
        assert_eq!(
            String::from_utf8(wire).expect("utf-8"),
            "{\"type\":\"hello\",\"version\":1}\n{\"type\":\"disable_systemwide_correction\"}\n"
        );

        let mut reader = io::Cursor::new(b"{\"a\":1}\r\n\n{\"b\":2}".to_vec());
        assert_eq!(
            read_line(&mut reader, 16).unwrap().as_deref(),
            Some("{\"a\":1}")
        );
        assert_eq!(read_line(&mut reader, 16).unwrap().as_deref(), Some(""));
        // A last line without `\n` still counts; then EOF.
        assert_eq!(
            read_line(&mut reader, 16).unwrap().as_deref(),
            Some("{\"b\":2}")
        );
        assert_eq!(read_line(&mut reader, 16).unwrap(), None);

        let mut oversized = io::Cursor::new(vec![b'x'; 32]);
        let error = read_line(&mut oversized, 16).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn disabled_client_is_offline_without_a_thread() {
        let client = IpcClient::disabled();
        assert!(!client.is_connected());
        assert!(!client.request_disable_systemwide());
        assert_eq!(client.snapshot().systemwide_correction_active(), None);
    }

    // Unix-style absolute paths are not absolute on Windows.
    #[cfg(unix)]
    #[test]
    fn linux_path_prefers_the_runtime_dir_then_the_app_data_layout() {
        let path = |vars: &[(&str, &str)]| {
            linux_socket_path(|name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.into())
            })
        };
        let home = ("HOME", "/home/ana");
        assert_eq!(
            path(&[("XDG_RUNTIME_DIR", "/run/user/1000"), home]).as_deref(),
            Some(Path::new("/run/user/1000/com.neutrafi.eq/plugin-ipc.sock"))
        );
        assert_eq!(
            path(&[("XDG_DATA_HOME", "/data"), home]).as_deref(),
            Some(Path::new("/data/com.neutrafi.eq/run/plugin-ipc.sock"))
        );
        // Relative XDG values are invalid per the spec and Tauri skips them.
        assert_eq!(
            path(&[("XDG_RUNTIME_DIR", "run"), ("XDG_DATA_HOME", "data"), home]).as_deref(),
            Some(Path::new(
                "/home/ana/.local/share/com.neutrafi.eq/run/plugin-ipc.sock"
            ))
        );
        assert_eq!(path(&[]), None);
    }

    #[test]
    fn default_path_honours_the_environment_override() {
        let previous = std::env::var_os(SOCKET_ENV);
        std::env::set_var(SOCKET_ENV, "/tmp/neutrafi-test.sock");
        assert_eq!(
            default_socket_path().as_deref(),
            Some(Path::new("/tmp/neutrafi-test.sock"))
        );
        match previous {
            Some(value) => std::env::set_var(SOCKET_ENV, value),
            None => std::env::remove_var(SOCKET_ENV),
        }
    }
}
