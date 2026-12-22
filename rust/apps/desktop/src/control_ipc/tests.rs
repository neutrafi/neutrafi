mod client;
mod paths;
use super::*;
use serde_json::json;
use std::io::BufRead;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;

pub(super) struct FakeHandler {
    pub(super) queries: Mutex<Vec<Query>>,
    pub(super) actions: Mutex<Vec<Action>>,
}

impl FakeHandler {
    pub(super) fn new() -> Arc<Self> {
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

pub(crate) struct TestRig {
    pub(super) root: PathBuf,
    pub(super) path: PathBuf,
    pub(super) handler: Arc<FakeHandler>,
}

impl TestRig {
    pub(super) fn new(name: &str) -> Self {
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

    pub(super) fn server(&self) -> ControlIpcServer {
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
pub(crate) fn read_json_line(reader: &mut BufReader<local_ipc::Connection>) -> String {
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

pub(super) fn raw_connect(
    path: &Path,
) -> (local_ipc::Connection, BufReader<local_ipc::Connection>) {
    let stream = local_ipc::connect(path).expect("connect");
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let reader_stream = stream.try_clone().expect("clone");
    (stream, BufReader::new(reader_stream))
}

pub(super) fn send_line(stream: &mut local_ipc::Connection, line: &str) {
    stream.write_all(line.as_bytes()).expect("write");
    stream.write_all(b"\n").expect("newline");
    stream.flush().expect("flush");
}

#[test]
pub(super) fn socket_round_trip_with_fake_executor() {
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

#[test]
fn a_message_split_by_the_read_timeout_arrives_whole() {
    let rig = TestRig::new("split");
    let server = rig.server();
    let (mut writer, mut reader) = raw_connect(&rig.path);
    writer
        .write_all(b"{\"type\":\"hello\",")
        .expect("first half");
    std::thread::sleep(POLL_INTERVAL * 2);
    send_line(&mut writer, "\"version\":1}");
    let hello = read_json_line(&mut reader);
    assert!(hello.contains("\"type\":\"hello\""), "{hello}");
    drop(server);
}

#[cfg(unix)]
#[test]
pub(super) fn socket_permissions_are_private() {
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
pub(super) fn rejects_versions_messages_before_hello_and_malformed_lines() {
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
pub(super) fn rejects_oversized_messages() {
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
pub(super) fn missing_socket_is_unavailable_and_not_an_action() {
    let rig = TestRig::new("missing");
    let error = query_at(&rig.path, Query::Status).expect_err("not running");
    assert!(matches!(error, ClientError::Unavailable(_)), "{error:?}");
}

#[test]
pub(super) fn linux_default_socket_path_follows_xdg_rules() {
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
