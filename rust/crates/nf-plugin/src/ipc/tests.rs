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

    let mut partial = Vec::new();
    let mut reader = io::Cursor::new(b"{\"a\":1}\r\n\n{\"b\":2}".to_vec());
    assert_eq!(
        read_line(&mut reader, &mut partial, 16).unwrap().as_deref(),
        Some("{\"a\":1}")
    );
    assert_eq!(
        read_line(&mut reader, &mut partial, 16).unwrap().as_deref(),
        Some("")
    );
    // A last line without `\n` still counts; then EOF.
    assert_eq!(
        read_line(&mut reader, &mut partial, 16).unwrap().as_deref(),
        Some("{\"b\":2}")
    );
    assert_eq!(read_line(&mut reader, &mut partial, 16).unwrap(), None);

    let mut oversized = io::Cursor::new(vec![b'x'; 32]);
    let error = read_line(&mut oversized, &mut partial, 16).unwrap_err();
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

mod client;
mod split;
mod stream;
mod stream_edges;
