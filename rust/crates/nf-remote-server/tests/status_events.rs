//! Status-change callbacks reach the backend when pairing, connections or
//! devices change, so the desktop UI can refresh without polling.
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
use nf_remote_proto::{Capability, MessageBody};
use std::time::Duration;

#[tokio::test]
async fn pairing_connect_disconnect_and_forget_each_report_a_status_change() {
    let (server, backend, dir) = start_server("status-events").await;
    assert_eq!(backend.status_changes(), 0);

    let ticket = server.start_pairing().expect("pairing armed");
    assert_eq!(backend.status_changes(), 1, "pairing window armed");

    let (socket, _, _, _) =
        pair_phone(&server, &ticket, "Status Phone", vec![Capability::Control]).await;
    wait_for_live(&server, 1).await;
    assert!(backend.status_changes() >= 2, "phone connected");

    drop(socket);
    wait_for_live(&server, 0).await;
    assert!(backend.status_changes() >= 3, "phone disconnected");

    let device = server.devices().unwrap().remove(0);
    assert!(server.revoke_device(&device.id).unwrap());
    assert!(backend.status_changes() >= 4, "phone forgotten");

    // A repeated forget that removes nothing changes nothing.
    let before = backend.status_changes();
    assert!(!server.revoke_device(&device.id).unwrap());
    assert_eq!(backend.status_changes(), before);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_expiring_pairing_window_reports_the_change_once() {
    let backend = TestBackend::new();
    let dir = temp_dir("status-expiry");
    let mut config = nf_remote_server::RemoteServerConfig::loopback_for_tests(&dir);
    config.desktop_name = "Studio Mac".to_string();
    config.advertised_host = Some("127.0.0.1".to_string());
    config.pairing_window = Duration::from_secs(1);
    let server = nf_remote_server::RemoteServer::start(config, backend.clone())
        .await
        .unwrap();
    let ticket = server.start_pairing().expect("pairing armed");
    assert_eq!(backend.status_changes(), 1);
    tokio::time::sleep(Duration::from_millis(1_050)).await;
    assert!(server.pairing_status().is_none());
    assert_eq!(backend.status_changes(), 2, "expiry reported once");
    assert!(server.pairing_status().is_none());
    assert_eq!(backend.status_changes(), 2, "no repeat on later reads");
    assert_eq!(ticket.code.len(), 6);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn joining_and_leaving_a_survey_reports_status_for_the_survey_ui() {
    let (server, backend, dir) = start_server("status-survey").await;
    let (mut socket, _) = joined_phone(&server, vec![Capability::SurveyMic]).await;
    let after_join = backend.status_changes();
    assert!(after_join >= 1, "survey join reported");
    send(
        &mut socket,
        "l-1",
        MessageBody::SurveyLeave(nf_remote_proto::SurveyLeave {}),
    )
    .await;
    receive_ack(&mut socket, "survey_leave").await;
    assert!(
        backend.status_changes() > after_join,
        "survey leave reported"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_pairing_window_ends_without_anyone_reading_it() {
    let backend = TestBackend::new();
    let (server, dir) = start_with("status-unread", backend.clone(), |config| {
        config.pairing_window = Duration::from_secs(1);
    })
    .await;
    server.start_pairing().expect("pairing armed");
    assert_eq!(backend.status_changes(), 1);
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(
        backend.status_changes(),
        2,
        "the desktop hears that the code expired"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
