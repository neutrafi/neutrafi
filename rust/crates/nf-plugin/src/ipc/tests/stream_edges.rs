//! Client edge cases over in-memory streams: a timed-out hello is retried,
//! a garbled hello is an error, and a poisoned snapshot lock still publishes
//! state. Nothing here opens a socket.

use std::io::Cursor;
use std::panic::{self, AssertUnwindSafe};

use super::*;

const HELLO_OK: &str = r#"{"type":"hello","version":1,"protocol":"neutrafi.plugin-ipc"}"#;

/// A stream that reports `WouldBlock` for its first `failures` reads, then
/// serves the scripted bytes, as a socket with a read timeout does.
struct Flaky {
    failures: usize,
    inner: Cursor<Vec<u8>>,
}

impl Read for Flaky {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.failures > 0 {
            self.failures -= 1;
            return Err(io::Error::new(io::ErrorKind::WouldBlock, "timed out"));
        }
        self.inner.read(buf)
    }
}

fn scripted(lines: &[&str]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|line| format!("{line}\n").into_bytes())
        .collect()
}

/// A snapshot whose mutex was poisoned by a panic while it was held. The
/// stored value is kept, so the client must still read and write through it.
fn poisoned(snapshot: IpcSnapshot) -> Arc<Mutex<IpcSnapshot>> {
    let shared = Arc::new(Mutex::new(snapshot));
    let clone = Arc::clone(&shared);
    let _ = panic::catch_unwind(AssertUnwindSafe(move || {
        let _guard = clone.lock().expect("lock before poisoning");
        panic!("poison the snapshot lock");
    }));
    assert!(shared.is_poisoned(), "test setup must poison the lock");
    shared
}

fn status_on() -> IpcStatus {
    IpcStatus {
        systemwide_correction_active: true,
        active_profile_id: Some("studio-room".to_string()),
    }
}

#[test]
fn a_timed_out_hello_wait_is_retried_until_the_hello_arrives() {
    let mut stream = Flaky {
        failures: 3,
        inner: Cursor::new(scripted(&[HELLO_OK])),
    };
    let shared = Arc::new(Mutex::new(IpcSnapshot::default()));
    let (_sender, receiver) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let mut wire = Vec::new();

    let result = run_stream(&mut stream, &mut wire, &shared, &receiver, &stop);

    assert!(result.is_ok(), "{result:?}");
    let wire = String::from_utf8(wire).expect("utf-8 wire");
    assert!(
        wire.contains("\"hello\""),
        "client must say hello first: {wire}"
    );
    assert!(wire.contains("\"subscribe\""), "{wire}");
    assert!(shared.lock().expect("snapshot").connected);
}

#[test]
fn a_timeout_with_stop_raised_ends_the_hello_wait_with_that_error() {
    let mut stream = Flaky {
        failures: 1,
        inner: Cursor::new(scripted(&[HELLO_OK])),
    };
    let shared = Arc::new(Mutex::new(IpcSnapshot::default()));
    let (_sender, receiver) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(true));
    let mut wire = Vec::new();

    let error = run_stream(&mut stream, &mut wire, &shared, &receiver, &stop)
        .expect_err("a raised stop must not wait out the hello");

    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert!(!shared.lock().expect("snapshot").connected);
}

#[test]
fn a_hello_that_is_not_json_is_invalid_data() {
    let mut wire = Vec::new();
    let shared = Arc::new(Mutex::new(IpcSnapshot::default()));
    let (_sender, receiver) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stream = Cursor::new(scripted(&["{not json"]));

    let error = run_stream(stream, &mut wire, &shared, &receiver, &stop)
        .expect_err("garbled hello must fail");

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(!shared.lock().expect("snapshot").connected);
}

#[test]
fn set_connected_publishes_a_status_it_is_given() {
    let shared = Arc::new(Mutex::new(IpcSnapshot {
        connected: false,
        status: None,
        last_error: Some("old".to_string()),
        disable_error: None,
    }));

    set_connected(&shared, Some(status_on()));

    let snapshot = shared.lock().expect("snapshot").clone();
    assert!(snapshot.connected);
    assert_eq!(snapshot.status, Some(status_on()));
    assert_eq!(snapshot.last_error, None);
}

#[test]
fn set_connected_without_a_status_keeps_the_last_known_one() {
    let shared = Arc::new(Mutex::new(IpcSnapshot {
        connected: false,
        status: Some(status_on()),
        last_error: None,
        disable_error: None,
    }));

    set_connected(&shared, None);

    assert_eq!(shared.lock().expect("snapshot").status, Some(status_on()));
}

#[test]
fn a_poisoned_lock_still_takes_connection_updates() {
    let shared = poisoned(IpcSnapshot::default());

    set_connected(&shared, Some(status_on()));
    let snapshot = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
    assert!(snapshot.connected);
    assert_eq!(snapshot.status, Some(status_on()));

    set_disconnected(&shared, Some("gone".to_string()));
    let snapshot = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
    assert!(!snapshot.connected);
    assert_eq!(snapshot.status, None);
    assert_eq!(snapshot.last_error.as_deref(), Some("gone"));
}

#[test]
fn a_poisoned_lock_still_records_a_desktop_error() {
    let shared = poisoned(IpcSnapshot::default());
    let error = r#"{"type":"error","code":"bad_request","message":"unknown field"}"#;
    let (_sender, receiver) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let mut wire = Vec::new();
    let stream = Cursor::new(scripted(&[HELLO_OK, error]));

    let result = run_stream(stream, &mut wire, &shared, &receiver, &stop);

    assert!(result.is_ok(), "{result:?}");
    let snapshot = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
    assert_eq!(
        snapshot.last_error.as_deref(),
        Some("bad_request: unknown field")
    );
}

#[test]
fn client_snapshot_reads_through_a_poisoned_lock() {
    let shared = poisoned(IpcSnapshot {
        connected: true,
        status: Some(status_on()),
        last_error: None,
        disable_error: None,
    });
    let client = IpcClient {
        shared,
        commands: None,
        stop: Arc::new(AtomicBool::new(true)),
        handle: None,
    };

    assert!(client.is_connected());
    assert_eq!(client.snapshot().status, Some(status_on()));
}

#[test]
fn a_poisoned_lock_still_takes_a_full_snapshot() {
    let shared = poisoned(IpcSnapshot::default());

    set_snapshot(
        &shared,
        IpcSnapshot {
            connected: true,
            status: Some(status_on()),
            last_error: None,
            disable_error: None,
        },
    );

    let snapshot = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
    assert!(snapshot.connected);
    assert_eq!(snapshot.status, Some(status_on()));
}
