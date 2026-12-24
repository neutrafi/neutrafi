//! A phone that signs in again while the desktop still counts its older
//! connection, as after a lost Wi-Fi: the older one closes and takes nothing
//! from the new one.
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
use futures_util::SinkExt;
use nf_remote_proto::{BypassHold, Capability, MessageBody, StreamPurpose};
use nf_remote_server::RemoteServer;
use std::time::Duration;

fn capabilities() -> Vec<Capability> {
    vec![
        Capability::Control,
        Capability::SurveyMic,
        Capability::MicStream,
    ]
}

/// A paired phone whose socket stays open and silent, and its pairing token.
async fn first_connection(server: &RemoteServer) -> (Socket, String) {
    let ticket = server.start_pairing().expect("pairing armed");
    let (socket, _, _, token) = pair_phone(server, &ticket, "Phone", capabilities()).await;
    (socket, token)
}

#[tokio::test]
async fn the_older_connection_does_not_end_the_stream_of_the_new_one() {
    let (server, backend, dir) = start_server("again-stream").await;
    let (mut old, token) = first_connection(&server).await;
    join_survey(&mut old).await;
    let mut new = sign_in(&server, &token, capabilities()).await;
    join_survey(&mut new).await;

    let first = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    accept_stream(&mut new).await;
    // Longer than the 5 s the desktop waits for an answer.
    for n in 0..60 {
        new.send(frame(first, n * 480, 480, false)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let events = backend.stream_events.lock().unwrap().clone();
    assert!(
        !events.iter().any(|event| event.starts_with("ended")),
        "the stream goes on: {events:?}"
    );
    assert_eq!(server.joined_phones(), 1);
    assert_eq!(server.live_connections().connections, 1);
    wait_for_close(&mut old, Duration::from_secs(1)).await;

    // The phone can start again after the desktop stops the stream.
    server.stop_mic_stream("srv_test", first);
    let second = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("second request");
    accept_stream(&mut new).await;
    wait_until("the second stream starts", || {
        let events = backend.stream_events.lock().unwrap();
        events.last() == Some(&format!("started:srv_test:{second}"))
    })
    .await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_older_connection_does_not_release_the_hold_of_the_new_one() {
    let (server, backend, dir) = start_server("again-hold").await;
    let (mut old, token) = first_connection(&server).await;
    send(&mut old, "b-1", MessageBody::BypassHold(BypassHold {})).await;
    receive_ack(&mut old, "bypass_hold").await;

    let mut new = sign_in(&server, &token, capabilities()).await;
    send(&mut new, "b-1", MessageBody::BypassHold(BypassHold {})).await;
    receive_ack(&mut new, "bypass_hold").await;
    drop(old);
    wait_for_live(&server, 1).await;
    assert!(
        backend.state.lock().unwrap().bypassed,
        "the person still holds"
    );

    drop(new);
    wait_for_live(&server, 0).await;
    assert!(
        !backend.state.lock().unwrap().bypassed,
        "the hold ends with the phone"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_hold_ends_when_its_phone_comes_back_without_it() {
    let (server, backend, dir) = start_server("again-no-hold").await;
    let (mut old, token) = first_connection(&server).await;
    send(&mut old, "b-1", MessageBody::BypassHold(BypassHold {})).await;
    receive_ack(&mut old, "bypass_hold").await;
    let _new = sign_in(&server, &token, capabilities()).await;
    wait_until("the bypass ends", || {
        !backend.state.lock().unwrap().bypassed
    })
    .await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_capture_asked_of_the_older_connection_fails_and_a_new_one_goes_on() {
    let (server, backend, dir) = start_server("again-capture").await;
    let (mut old, token) = first_connection(&server).await;
    join_survey(&mut old).await;
    server.request_capture(capture_request("pt_007")).unwrap();

    let mut new = sign_in(&server, &token, capabilities()).await;
    wait_until("the desktop hears that the capture is lost", || {
        backend.left.lock().unwrap().len() == 1
    })
    .await;
    join_survey(&mut new).await;
    server.request_capture(capture_request("pt_008")).unwrap();
    drop(old);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        backend.left.lock().unwrap().len(),
        1,
        "the new capture is still awaited"
    );

    drop(new);
    wait_until("the desktop hears that the phone left", || {
        backend.left.lock().unwrap().len() == 2
    })
    .await;
    assert_eq!(server.joined_phones(), 0);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
