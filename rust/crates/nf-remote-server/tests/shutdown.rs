//! A listener that shuts down gives its port back, without waiting for a
//! connection to notice.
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
use std::net::TcpListener;

#[tokio::test]
async fn a_listener_shut_down_right_after_its_start_frees_its_port() {
    let (server, _backend, dir) = start_server("shutdown-at-once").await;
    let address = server.local_addr();
    // Its accept loop has not run yet.
    server.shutdown();
    // Nobody connects: a connection would end the loop too.
    wait_until("the port is free", || TcpListener::bind(address).is_ok()).await;
    let _ = std::fs::remove_dir_all(dir);
}
