//! Client protocol over in-memory streams: the handshake, status and error
//! handling, and the command queue. The server side is a scripted byte
//! buffer, so nothing touches a socket.

use std::io::Cursor;

use super::*;

const HELLO_OK: &str = r#"{"type":"hello","version":1,"protocol":"neutrafi.plugin-ipc"}"#;
const STATUS_ON: &str =
    r#"{"type":"status","systemwideCorrectionActive":true,"activeProfileId":"studio-room"}"#;

/// Result of one scripted session.
struct Session {
    result: io::Result<()>,
    /// Everything the client wrote to the desktop.
    wire: String,
    shared: IpcSnapshot,
}

/// Run `run_stream` against scripted server lines, with commands queued
/// before the session starts.
fn run_session(lines: &[&str], commands: Vec<ClientCommand>, stop: bool) -> Session {
    let mut script = String::new();
    for line in lines {
        script.push_str(line);
        script.push('\n');
    }
    let (sender, receiver) = mpsc::channel();
    for command in commands {
        sender.send(command).expect("queue command");
    }
    let shared = Arc::new(Mutex::new(IpcSnapshot::default()));
    let stop = Arc::new(AtomicBool::new(stop));
    let mut wire = Vec::new();
    let result = run_stream(
        Cursor::new(script.into_bytes()),
        &mut wire,
        &shared,
        &receiver,
        &stop,
    );
    let shared = shared.lock().expect("snapshot").clone();
    Session {
        result,
        wire: String::from_utf8(wire).expect("utf-8 wire"),
        shared,
    }
}

fn handshake_error(line: &str) -> String {
    let session = run_session(&[line], Vec::new(), false);
    let error = session.result.expect_err("handshake should fail");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{line}");
    error.to_string()
}

#[test]
fn handshake_then_status_connects_and_publishes_the_desktop_state() {
    let session = run_session(&[HELLO_OK, STATUS_ON], Vec::new(), false);
    assert!(session.result.is_ok());
    assert!(session.shared.connected);
    assert_eq!(session.shared.last_error, None);
    assert_eq!(
        session.shared.status,
        Some(IpcStatus {
            systemwide_correction_active: true,
            active_profile_id: Some("studio-room".to_string()),
        })
    );
    assert_eq!(
        session.wire,
        "{\"type\":\"hello\",\"version\":1}\n{\"type\":\"status\"}\n{\"type\":\"subscribe\"}\n"
    );
}

#[test]
fn handshake_rejects_other_versions_and_protocols() {
    let cases = [
        (
            r#"{"type":"hello","version":2,"protocol":"neutrafi.plugin-ipc"}"#,
            "desktop speaks plugin IPC v2, this plugin speaks v1",
        ),
        (
            r#"{"type":"hello","version":1,"protocol":"other.protocol"}"#,
            "unexpected desktop protocol `other.protocol`",
        ),
        (
            r#"{"type":"error","code":"unsupported","message":"upgrade the plugin"}"#,
            "desktop rejected hello (unsupported): upgrade the plugin",
        ),
        (
            r#"{"type":"status","systemwideCorrectionActive":false}"#,
            "unexpected hello response",
        ),
        ("not json", ""),
    ];
    for (line, expected) in cases {
        let message = handshake_error(line);
        assert!(message.contains(expected), "{line}: {message}");
    }
}

#[test]
fn closed_or_oversized_handshake_is_an_error_not_a_hang() {
    let session = run_session(&[], Vec::new(), false);
    let error = session.result.expect_err("no hello");
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert!(!session.shared.connected);

    let oversized = "x".repeat(MAX_MESSAGE_BYTES + 1);
    let session = run_session(&[&oversized], Vec::new(), false);
    let error = session.result.expect_err("oversized hello");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("byte limit"), "{error}");
}

#[test]
fn status_messages_replace_the_last_known_status() {
    let off = r#"{"type":"status","systemwideCorrectionActive":false}"#;
    let session = run_session(&[HELLO_OK, STATUS_ON, off], Vec::new(), false);
    assert!(session.result.is_ok());
    let status = session.shared.status.expect("status");
    assert!(!status.systemwide_correction_active);
    assert_eq!(status.active_profile_id, None);
}

#[test]
fn disable_reply_reports_success_or_the_refusal() {
    let refused =
        r#"{"type":"disable_systemwide_correction","ok":false,"systemwideCorrectionActive":true}"#;
    let session = run_session(&[HELLO_OK, refused], Vec::new(), false);
    assert!(session.result.is_ok());
    assert_eq!(
        session.shared.last_error.as_deref(),
        Some("Neutrafi could not disable systemwide correction")
    );
    assert_eq!(session.shared.systemwide_correction_active(), Some(true));

    let accepted =
        r#"{"type":"disable_systemwide_correction","ok":true,"systemwideCorrectionActive":false}"#;
    let session = run_session(&[HELLO_OK, refused, accepted], Vec::new(), false);
    assert_eq!(session.shared.last_error, None);
    assert_eq!(session.shared.systemwide_correction_active(), Some(false));
}

#[test]
fn desktop_errors_after_the_handshake_are_recorded_and_the_session_continues() {
    let error = r#"{"type":"error","code":"bad_request","message":"unknown field"}"#;
    let session = run_session(&[HELLO_OK, error, STATUS_ON], Vec::new(), false);
    assert!(session.result.is_ok());
    // The later status clears the error, as a healthy reply should.
    assert_eq!(session.shared.last_error, None);

    let session = run_session(&[HELLO_OK, error], Vec::new(), false);
    assert!(session.result.is_ok());
    assert_eq!(
        session.shared.last_error.as_deref(),
        Some("bad_request: unknown field")
    );
}

#[test]
fn a_refused_disable_is_remembered_until_the_other_correction_stops() {
    let refused = r#"{"type":"error","code":"disable_failed","message":"engine busy"}"#;
    let off = r#"{"type":"status","systemwideCorrectionActive":false}"#;
    // The status that follows every few seconds must not hide the refusal.
    let session = run_session(
        &[HELLO_OK, STATUS_ON, refused, STATUS_ON],
        Vec::new(),
        false,
    );
    assert_eq!(session.shared.disable_error.as_deref(), Some("engine busy"));

    let session = run_session(&[HELLO_OK, refused, off, STATUS_ON], Vec::new(), false);
    assert_eq!(session.shared.disable_error, None);
}

#[test]
fn unknown_and_repeated_messages_are_ignored() {
    let session = run_session(
        &[
            HELLO_OK,
            r#"{"type":"mystery","x":1}"#,
            "this is not json",
            HELLO_OK,
        ],
        Vec::new(),
        false,
    );
    assert!(session.result.is_ok());
    assert!(session.shared.connected);
    assert_eq!(session.shared.status, None);
    assert_eq!(session.shared.last_error, None);
}

#[test]
fn queued_disable_is_sent_and_queued_stop_ends_the_session_early() {
    let session = run_session(
        &[HELLO_OK, STATUS_ON],
        vec![ClientCommand::DisableSystemwide],
        false,
    );
    assert!(session.result.is_ok());
    assert!(session
        .wire
        .ends_with("{\"type\":\"disable_systemwide_correction\"}\n"));

    // Stop is read before any status line, so the status is never consumed.
    let session = run_session(&[HELLO_OK, STATUS_ON], vec![ClientCommand::Stop], false);
    assert!(session.result.is_ok());
    assert!(session.shared.connected);
    assert_eq!(session.shared.status, None);
}

#[test]
fn a_raised_stop_flag_ends_the_session_after_the_handshake() {
    let session = run_session(&[HELLO_OK, STATUS_ON], Vec::new(), true);
    assert!(session.result.is_ok());
    assert!(session.shared.connected);
    assert_eq!(session.shared.status, None);
    assert_eq!(
        session.wire,
        "{\"type\":\"hello\",\"version\":1}\n{\"type\":\"status\"}\n{\"type\":\"subscribe\"}\n"
    );
}

#[test]
fn disconnect_clears_status_and_keeps_the_reason() {
    let shared = Arc::new(Mutex::new(IpcSnapshot {
        connected: true,
        status: Some(IpcStatus::default()),
        last_error: None,
        disable_error: None,
    }));
    set_disconnected(&shared, Some("gone".to_string()));
    let snapshot = shared.lock().expect("snapshot").clone();
    assert!(!snapshot.connected);
    assert_eq!(snapshot.status, None);
    assert_eq!(snapshot.last_error.as_deref(), Some("gone"));

    set_connected(&shared, None);
    let snapshot = shared.lock().expect("snapshot").clone();
    assert!(snapshot.connected);
    assert_eq!(snapshot.last_error, None);
    assert_eq!(snapshot.status, None);
}

#[cfg(unix)]
#[test]
fn client_loop_stops_on_command_while_waiting_to_reconnect() {
    let shared = Arc::new(Mutex::new(IpcSnapshot::default()));
    let (sender, receiver) = mpsc::channel();
    // The socket path does not exist, so every connect fails and the loop
    // waits to retry. The queued commands must end it without a full backoff.
    sender
        .send(ClientCommand::DisableSystemwide)
        .expect("queue disable");
    sender.send(ClientCommand::Stop).expect("queue stop");
    let stop = Arc::new(AtomicBool::new(false));
    client_loop(temp_socket("missing"), Arc::clone(&shared), receiver, stop);

    let snapshot = shared.lock().expect("snapshot").clone();
    assert!(!snapshot.connected);
    assert_eq!(
        snapshot.last_error.as_deref(),
        Some("the desktop endpoint is not connected")
    );
}
