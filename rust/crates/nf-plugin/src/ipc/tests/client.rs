//! The client handle: offline construction, the connection state before a
//! desktop answers, and the disable request when no channel is open.

use super::*;

#[test]
fn spawning_without_a_socket_path_is_offline() {
    let client = IpcClient::spawn_at(None);
    assert!(!client.is_connected());
    assert_eq!(client.snapshot(), IpcSnapshot::default());
    assert!(!client.request_disable_systemwide());
}

#[cfg(unix)]
#[test]
fn a_client_with_no_desktop_behind_its_socket_stays_disconnected() {
    // Nothing listens on this path, so the thread keeps retrying in the
    // background; the handle must still answer without blocking.
    let client = IpcClient::spawn_at(Some(temp_socket("nobody-home")));
    assert!(!client.is_connected());
    assert_eq!(client.snapshot().systemwide_correction_active(), None);
    assert!(!client.request_disable_systemwide());
    drop(client);
}

#[test]
fn a_test_client_that_reports_connected_still_cannot_send_a_disable() {
    // No command channel is attached, so the request cannot reach a desktop.
    let client = IpcClient::for_test(IpcSnapshot {
        connected: true,
        status: Some(IpcStatus {
            systemwide_correction_active: true,
            active_profile_id: None,
        }),
        last_error: None,
        disable_error: None,
    });
    assert!(client.is_connected());
    assert!(!client.request_disable_systemwide());
    assert_eq!(client.snapshot().systemwide_correction_active(), Some(true));
}
