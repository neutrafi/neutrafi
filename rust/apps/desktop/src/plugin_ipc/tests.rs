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
    audio_runs: Arc<AtomicBool>,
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
            audio_runs: Arc::new(AtomicBool::new(true)),
            events,
        }
    }

    fn core(&self) -> Arc<IpcCore> {
        let events = Arc::clone(&self.events);
        let audio_runs = Arc::clone(&self.audio_runs);
        Arc::new(
            IpcCore::new(
                Arc::clone(&self.control),
                self.store.clone(),
                Arc::new(move || audio_runs.load(Ordering::Relaxed)),
            )
            .with_event_sink(Arc::new(move |status| {
                events.lock().expect("events").push(status);
            })),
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
    assert!(status.contains("\"activeProfileId\":\"flat\""), "{status}");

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
    assert_eq!(events[0].active_profile_id.as_deref(), Some("flat"));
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
fn a_message_split_by_the_read_timeout_arrives_whole() {
    let rig = TestRig::new("split");
    let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
    let stream = std::os::unix::net::UnixStream::connect(rig.path.clone()).expect("connect");
    let mut writer = stream.try_clone().expect("writer");
    let mut reader = BufReader::new(stream);
    write!(writer, "{{\"type\":\"hello\",").expect("first half");
    std::thread::sleep(POLL_INTERVAL * 2);
    writeln!(writer, "\"version\":1}}").expect("second half");
    let hello = read_json_line(&mut reader);
    assert!(hello.contains("\"type\":\"hello\""), "{hello}");
    drop(server);
}

/// Only the plug-in corrects when system audio does not run.
#[cfg(unix)]
#[test]
fn stopped_audio_is_no_second_correction_and_each_change_is_pushed() {
    let rig = TestRig::new("audio");
    rig.audio_runs.store(false, Ordering::Relaxed);
    let server = PluginIpcServer::start_at(rig.path.clone(), rig.core()).expect("server");
    let stream = std::os::unix::net::UnixStream::connect(rig.path.clone()).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    let mut writer = stream.try_clone().expect("writer");
    let mut reader = BufReader::new(stream);
    writeln!(writer, "{{\"type\":\"hello\",\"version\":1}}").expect("hello");
    writeln!(writer, "{{\"type\":\"subscribe\"}}").expect("subscribe");
    writer.flush().expect("flush");
    assert!(read_json_line(&mut reader).contains("\"type\":\"hello\""));
    let mut expect_active = |active: bool| {
        let status = read_json_line(&mut reader);
        assert!(
            status.contains(&format!("\"systemwideCorrectionActive\":{active}")),
            "{status}"
        );
    };
    expect_active(false);
    rig.audio_runs.store(true, Ordering::Relaxed);
    expect_active(true);
    rig.audio_runs.store(false, Ordering::Relaxed);
    expect_active(false);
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
            assert_eq!(status.active_profile_id.as_deref(), Some("flat"));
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
