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
        local_ipc::windows_default_pipe_path("control-ipc").unwrap_or_default()
    }
    #[cfg(not(windows))]
    app_data_dir.join("run").join(SOCKET_FILE)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn runtime_socket_path(runtime_dir: Option<std::ffi::OsString>) -> Option<PathBuf> {
    runtime_dir
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("com.neutrafi.eq").join(SOCKET_FILE))
}

/// Default endpoint used by the CLI before Tauri starts. It mirrors Tauri's
/// app-data directory for `com.neutrafi.eq` on macOS and Linux; Windows uses
/// the current-user named pipe.
pub fn default_socket_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return Some(PathBuf::from(path));
    }
    #[cfg(target_os = "linux")]
    {
        linux_default_socket_path(|name| std::env::var_os(name))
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
                .join(SOCKET_FILE),
        )
    }
    #[cfg(windows)]
    {
        local_ipc::windows_default_pipe_path("control-ipc").ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_default_socket_path(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(runtime) = absolute("XDG_RUNTIME_DIR") {
        return Some(runtime.join("com.neutrafi.eq").join(SOCKET_FILE));
    }
    let data = match absolute("XDG_DATA_HOME") {
        Some(data) => data,
        None => PathBuf::from(var("HOME")?).join(".local").join("share"),
    };
    Some(data.join("com.neutrafi.eq").join("run").join(SOCKET_FILE))
}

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
    let mut hello_done = false;

    while !shutdown.load(Ordering::Acquire) {
        match local_ipc::read_message_line(&mut reader, MAX_MESSAGE_BYTES) {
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

#[derive(Debug)]
pub enum ClientError {
    Unavailable(io::Error),
    Io(io::Error),
    Protocol(String),
    Remote { code: String, message: String },
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Protocol(message) => write!(formatter, "{message}"),
            Self::Remote { code, message } => write!(formatter, "{message} ({code})"),
        }
    }
}

impl std::error::Error for ClientError {}

/// Query the desktop at an explicit endpoint.
pub fn query_at(path: &Path, query: Query) -> Result<Value, ClientError> {
    exchange_at(
        path,
        ClientMessage::Query {
            id: "1".to_string(),
            query,
        },
    )
}

/// Run an action at an explicit endpoint.
pub fn action_at(path: &Path, action: Action) -> Result<Value, ClientError> {
    exchange_at(
        path,
        ClientMessage::Action {
            id: "1".to_string(),
            action,
        },
    )
}

fn exchange_at(path: &Path, message: ClientMessage) -> Result<Value, ClientError> {
    let expected_id = match &message {
        ClientMessage::Query { id, .. } | ClientMessage::Action { id, .. } => id.clone(),
        ClientMessage::Hello { .. } => String::new(),
    };
    let stream = local_ipc::connect(path).map_err(ClientError::Unavailable)?;
    stream
        .set_read_timeout(Some(CLIENT_TIMEOUT))
        .map_err(ClientError::Io)?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(ClientError::Io)?;
    let mut writer = stream.try_clone().map_err(ClientError::Io)?;
    let mut reader = BufReader::new(stream);

    write_message(
        &mut writer,
        &ClientMessage::Hello {
            version: PROTOCOL_VERSION,
        },
    )?;
    let hello_deadline = Instant::now() + CLIENT_TIMEOUT;
    match read_reply(&mut reader, hello_deadline)? {
        ServerMessage::Hello { version, protocol } => {
            if version != PROTOCOL_VERSION {
                return Err(ClientError::Protocol(format!(
                    "desktop speaks control IPC v{version}; this client speaks v{PROTOCOL_VERSION}"
                )));
            }
            if protocol != PROTOCOL_NAME {
                return Err(ClientError::Protocol(format!(
                    "unexpected control protocol `{protocol}`"
                )));
            }
        }
        ServerMessage::Error { code, message, .. } => {
            return Err(ClientError::Remote { code, message });
        }
        other => {
            return Err(ClientError::Protocol(format!(
                "unexpected hello response: {other:?}"
            )));
        }
    }

    write_message(&mut writer, &message)?;
    let reply_deadline = Instant::now() + CLIENT_TIMEOUT;
    match read_reply(&mut reader, reply_deadline)? {
        ServerMessage::Result { id, ok, data } => {
            if id != expected_id {
                return Err(ClientError::Protocol(format!(
                    "reply id `{id}` does not match request id `{expected_id}`"
                )));
            }
            if !ok {
                return Err(ClientError::Protocol(
                    "desktop returned an unsuccessful result".to_string(),
                ));
            }
            Ok(data)
        }
        ServerMessage::Error { id, code, message } => {
            if let Some(id) = id {
                if id != expected_id {
                    return Err(ClientError::Protocol(format!(
                        "error id `{id}` does not match request id `{expected_id}`"
                    )));
                }
            }
            Err(ClientError::Remote { code, message })
        }
        other => Err(ClientError::Protocol(format!(
            "unexpected reply: {other:?}"
        ))),
    }
}

fn write_message(writer: &mut impl Write, message: &ClientMessage) -> Result<(), ClientError> {
    let text =
        serde_json::to_string(message).map_err(|error| ClientError::Protocol(error.to_string()))?;
    writer
        .write_all(text.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush())
        .map_err(ClientError::Io)
}

fn read_reply(
    reader: &mut BufReader<local_ipc::Connection>,
    deadline: Instant,
) -> Result<ServerMessage, ClientError> {
    loop {
        match local_ipc::read_message_line(reader, MAX_REPLY_BYTES) {
            Ok(ReadLine::Line(line)) => {
                return serde_json::from_str(&line)
                    .map_err(|error| ClientError::Protocol(error.to_string()));
            }
            Ok(ReadLine::Eof) => {
                return Err(ClientError::Protocol(
                    "desktop closed the control endpoint before replying".to_string(),
                ));
            }
            Ok(ReadLine::TooLarge(read)) => {
                return Err(ClientError::Protocol(format!(
                    "desktop reply is {read} bytes, above {MAX_REPLY_BYTES}"
                )));
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(ClientError::Io(error));
                }
            }
            Err(error) => return Err(ClientError::Io(error)),
        }
    }
}

/// Ask a running copy to show its window now. Returns `false` when nothing is
/// listening; any live endpoint counts as already running.
pub fn try_show_running() -> bool {
    let Some(path) = default_socket_path() else {
        return false;
    };
    match action_at(&path, Action::WindowShow) {
        Ok(_) => true,
        Err(ClientError::Unavailable(_)) => false,
        Err(_) => true,
    }
}

/// Wait for a running copy to answer and ask it to show its window. Used by
/// the startup race loser after another copy claimed the endpoint.
pub fn show_running_wait(timeout: Duration) -> bool {
    let Some(path) = default_socket_path() else {
        return false;
    };
    let deadline = Instant::now() + timeout;
    loop {
        match action_at(&path, Action::WindowShow) {
            Ok(_) => return true,
            Err(ClientError::Unavailable(_)) => {
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return true,
        }
    }
}

/// Whether another copy answers the control endpoint.
pub fn probe_running() -> bool {
    let Some(path) = default_socket_path() else {
        return false;
    };
    local_ipc::connect(&path).is_ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::BufRead;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    struct FakeHandler {
        queries: Mutex<Vec<Query>>,
        actions: Mutex<Vec<Action>>,
    }

    impl FakeHandler {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                queries: Mutex::new(Vec::new()),
                actions: Mutex::new(Vec::new()),
            })
        }
    }

    impl ControlHandler for FakeHandler {
        fn query(&self, query: Query) -> Result<Value, ControlError> {
            self.queries.lock().expect("queries").push(query);
            Ok(json!({"query": query.id()}))
        }

        fn action(&self, action: Action) -> Result<Value, ControlError> {
            self.actions.lock().expect("actions").push(action.clone());
            if action == (Action::VolumeSet { percent: 99 }) {
                return Ok(json!({"long": "x".repeat(4 * MAX_MESSAGE_BYTES)}));
            }
            if action == (Action::VolumeSet { percent: 0 }) {
                return Err(ControlError::new("test.failed", "zero volume rejected"));
            }
            Ok(json!({"action": action.id()}))
        }
    }

    struct TestRig {
        root: PathBuf,
        path: PathBuf,
        handler: Arc<FakeHandler>,
    }

    impl TestRig {
        fn new(name: &str) -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            // macOS TMPDIR is longer than a Unix socket path may be.
            let base = if cfg!(target_os = "macos") {
                PathBuf::from("/tmp")
            } else {
                std::env::temp_dir()
            };
            let root = base.join(format!(
                "nf-control-ipc-{}-{unique}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let handler = FakeHandler::new();
            #[cfg(unix)]
            let path = root.join("run").join(SOCKET_FILE);
            #[cfg(windows)]
            let path = PathBuf::from(format!(
                r"\\.\pipe\nf-control-ipc-{}-{unique}-{name}",
                std::process::id()
            ));
            Self {
                root,
                path,
                handler,
            }
        }

        fn server(&self) -> ControlIpcServer {
            let handler: Arc<dyn ControlHandler> = self.handler.clone();
            ControlIpcServer::start_at(self.path.clone(), handler).expect("server")
        }
    }

    impl Drop for TestRig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[expect(clippy::panic, reason = "a failed read fails the test")]
    fn read_json_line(reader: &mut BufReader<local_ipc::Connection>) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut line = String::new();
        loop {
            match reader.read_line(&mut line) {
                Ok(read) => {
                    assert!(read > 0, "server closed unexpectedly");
                    return line.trim().to_string();
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    assert!(Instant::now() < deadline, "timed out reading reply");
                }
                Err(error) => panic!("read failed: {error}"),
            }
        }
    }

    fn raw_connect(path: &Path) -> (local_ipc::Connection, BufReader<local_ipc::Connection>) {
        let stream = local_ipc::connect(path).expect("connect");
        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
        let reader_stream = stream.try_clone().expect("clone");
        (stream, BufReader::new(reader_stream))
    }

    fn send_line(stream: &mut local_ipc::Connection, line: &str) {
        stream.write_all(line.as_bytes()).expect("write");
        stream.write_all(b"\n").expect("newline");
        stream.flush().expect("flush");
    }

    #[test]
    fn socket_round_trip_with_fake_executor() {
        let rig = TestRig::new("roundtrip");
        let server = rig.server();
        assert_eq!(
            query_at(&rig.path, Query::Status).expect("status"),
            json!({"query": "status"})
        );
        assert_eq!(
            action_at(&rig.path, Action::OutputNext).expect("next"),
            json!({"action": "output.next"})
        );
        assert_eq!(
            query_at(&rig.path, Query::ProfileList).expect("profiles"),
            json!({"query": "profile.list"})
        );
        assert_eq!(
            rig.handler.actions.lock().expect("actions").as_slice(),
            &[Action::OutputNext]
        );
        assert_eq!(
            rig.handler.queries.lock().expect("queries").as_slice(),
            &[Query::Status, Query::ProfileList]
        );

        // Lists grow past the request cap.
        let long = action_at(&rig.path, Action::VolumeSet { percent: 99 }).expect("long reply");
        assert_eq!(
            long["long"].as_str().map(str::len),
            Some(4 * MAX_MESSAGE_BYTES)
        );

        let error =
            action_at(&rig.path, Action::VolumeSet { percent: 0 }).expect_err("executor failure");
        match error {
            ClientError::Remote { code, message } => {
                assert_eq!(code, "test.failed");
                assert_eq!(message, "zero volume rejected");
            }
            other => panic!("expected remote error, got {other:?}"),
        }
        drop(server);
    }

    #[cfg(unix)]
    #[test]
    fn socket_permissions_are_private() {
        let rig = TestRig::new("permissions");
        let server = rig.server();
        let mode = std::fs::metadata(&rig.path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "socket mode {mode:o}");
        let parent_mode = std::fs::metadata(rig.path.parent().expect("parent"))
            .expect("parent metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(parent_mode, 0o700, "directory mode {parent_mode:o}");
        drop(server);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_versions_messages_before_hello_and_malformed_lines() {
        let rig = TestRig::new("protocol");
        let server = rig.server();

        let (mut stream, mut reader) = raw_connect(&rig.path);
        send_line(&mut stream, r#"{"type":"query","id":"1","query":"status"}"#);
        let error = read_json_line(&mut reader);
        assert!(error.contains("\"code\":\"hello_required\""), "{error}");

        let (mut stream, mut reader) = raw_connect(&rig.path);
        send_line(&mut stream, r#"{"type":"hello","version":99}"#);
        let error = read_json_line(&mut reader);
        assert!(
            error.contains("\"code\":\"version_unsupported\""),
            "{error}"
        );

        let (mut stream, mut reader) = raw_connect(&rig.path);
        send_line(&mut stream, "not json");
        let error = read_json_line(&mut reader);
        assert!(error.contains("\"code\":\"invalid_message\""), "{error}");
        // A malformed line does not close the connection.
        send_line(&mut stream, r#"{"type":"hello","version":1}"#);
        let hello = read_json_line(&mut reader);
        assert!(
            hello.contains("\"protocol\":\"neutrafi.control-ipc\""),
            "{hello}"
        );
        send_line(
            &mut stream,
            r#"{"type":"query","id":"abc","query":"status"}"#,
        );
        let reply = read_json_line(&mut reader);
        assert!(reply.contains("\"id\":\"abc\""), "{reply}");
        assert!(reply.contains("\"ok\":true"), "{reply}");

        send_line(
            &mut stream,
            r#"{"type":"action","id":"9","action":{"name":"volume.set","percent":150}}"#,
        );
        let error = read_json_line(&mut reader);
        assert!(error.contains("\"id\":\"9\""), "{error}");
        assert!(error.contains("\"code\":\"invalid_params\""), "{error}");
        assert!(rig.handler.actions.lock().expect("actions").is_empty());
        drop(server);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_oversized_messages() {
        let rig = TestRig::new("oversized");
        let server = rig.server();
        let (mut stream, mut reader) = raw_connect(&rig.path);
        let oversized = format!("{{{}}}\n", " ".repeat(MAX_MESSAGE_BYTES + 100));
        let _ = stream.write_all(oversized.as_bytes());
        let _ = stream.flush();
        let error = read_json_line(&mut reader);
        assert!(error.contains("\"code\":\"message_too_large\""), "{error}");
        drop(server);
    }

    #[test]
    fn missing_socket_is_unavailable_and_not_an_action() {
        let rig = TestRig::new("missing");
        let error = query_at(&rig.path, Query::Status).expect_err("not running");
        assert!(matches!(error, ClientError::Unavailable(_)), "{error:?}");
    }

    #[test]
    fn linux_default_socket_path_follows_xdg_rules() {
        #[cfg(target_os = "linux")]
        {
            let vars = |pairs: &'static [(&'static str, &'static str)]| {
                move |name: &str| {
                    pairs
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map(|(_, value)| std::ffi::OsString::from(value))
                }
            };
            assert_eq!(
                linux_default_socket_path(vars(&[("XDG_RUNTIME_DIR", "/run/user/7")])),
                Some(PathBuf::from(
                    "/run/user/7/com.neutrafi.eq/control-ipc.sock"
                ))
            );
            assert_eq!(
                linux_default_socket_path(vars(&[
                    ("XDG_RUNTIME_DIR", "relative"),
                    ("XDG_DATA_HOME", "/data"),
                ])),
                Some(PathBuf::from("/data/com.neutrafi.eq/run/control-ipc.sock"))
            );
            assert_eq!(
                runtime_socket_path(Some("/run/user/1000".into())),
                Some(PathBuf::from(
                    "/run/user/1000/com.neutrafi.eq/control-ipc.sock"
                ))
            );
            assert_eq!(runtime_socket_path(Some("relative".into())), None);
        }
    }
}
