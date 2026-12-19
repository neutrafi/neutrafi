//! `pactl` error mapping and the stop flag used by the subscribe reader. No
//! `pactl` process is started here.

use super::*;
use std::sync::Mutex as StdMutex;

#[test]
fn unexpected_spawn_failures_keep_the_os_message() {
    let error = spawn_error(io::Error::other("fork refused"));
    assert!(matches!(error, DeviceError::Io(_)));
    assert_eq!(
        error.to_string(),
        "I/O error: could not run `pactl`: fork refused"
    );
}

#[test]
fn pactl_failures_map_by_their_stderr_text() {
    let table = [
        ("", "I/O error: `pactl` failed without a message", false),
        (
            "Connection refused",
            "I/O error: `pactl`: Connection refused",
            false,
        ),
        ("Invalid option --format", "", true),
    ];
    for (stderr, message, unsupported) in table {
        let error = command_error(stderr);
        assert_eq!(error.is_unsupported(), unsupported, "{stderr:?}");
        if !unsupported {
            assert_eq!(error.to_string(), message, "{stderr:?}");
        } else {
            assert!(
                error.to_string().contains("cannot print JSON"),
                "{stderr:?}"
            );
            assert!(error.to_string().contains("PulseAudio 16"), "{stderr:?}");
        }
    }
}

#[test]
fn stop_flag_reads_what_was_last_stored() {
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    assert!(!stop_requested(&stop));
    *stop.0.lock().unwrap() = true;
    assert!(stop_requested(&stop));
}

#[test]
fn wait_returns_at_once_when_already_stopped() {
    let stop = Arc::new((Mutex::new(true), Condvar::new()));
    assert!(wait_for_stop(&stop, Duration::from_secs(30)));
}

#[test]
fn wait_with_no_delay_reports_still_running() {
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    assert!(!wait_for_stop(&stop, Duration::ZERO));
}

#[test]
fn poisoned_locks_are_recovered_not_propagated() {
    let slot: Mutex<Option<Child>> = Mutex::new(None);
    let poisoned = Arc::new(StdMutex::new(0_u8));
    let clone = Arc::clone(&poisoned);
    let _ = std::thread::spawn(move || {
        let _guard = clone.lock().unwrap();
        panic!("poison the lock");
    })
    .join();
    assert!(poisoned.is_poisoned());

    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let flag = Arc::clone(&stop);
    let _ = std::thread::spawn(move || {
        let _guard = flag.0.lock().unwrap();
        panic!("poison the stop flag");
    })
    .join();
    assert!(!stop_requested(&stop));
    assert!(lock_child(&slot).is_none());
}
