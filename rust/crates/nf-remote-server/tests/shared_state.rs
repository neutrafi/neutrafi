//! The snapshot every phone shares: its order, who owns a bypass, and a
//! snapshot the protocol cannot carry.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

#[allow(
    dead_code,
    reason = "each test binary uses only part of the shared helpers"
)]
mod common;

use common::*;
use nf_remote_proto::{BypassHold, Capability, MessageBody};
use std::time::Duration;

#[tokio::test]
async fn a_phone_that_leaves_does_not_end_a_bypass_it_did_not_start() {
    let (server, backend, dir) = start_server("bypass-owner").await;
    let ticket = server.start_pairing().unwrap();
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Phone", vec![Capability::Control]).await;

    // With Correction off there is nothing to bypass, so this holds nothing.
    backend.state.lock().unwrap().correction_enabled = false;
    send(&mut socket, "b-1", MessageBody::BypassHold(BypassHold {})).await;
    receive_ack(&mut socket, "bypass_hold").await;
    assert!(!backend.state.lock().unwrap().bypassed);

    // The desktop then turns Correction on and starts its own bypass, and a
    // hold on top of it does not make the bypass this phone's.
    {
        let mut state = backend.state.lock().unwrap();
        state.correction_enabled = true;
        state.bypassed = true;
    }
    send(&mut socket, "b-2", MessageBody::BypassHold(BypassHold {})).await;
    receive_ack(&mut socket, "bypass_hold").await;
    drop(socket);
    wait_for_live(&server, 0).await;
    // `wait_for_live` returns while the connection task still cleans up.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        backend.state.lock().unwrap().bypassed,
        "the desktop's own bypass stays"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
