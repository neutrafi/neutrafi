//! Control commands from a paired phone: mute, Correction, bypass, profile
//! switch and the control rate limit.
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
use nf_remote_proto::{
    Capability, ErrorCode, MessageBody, SetCorrection, SetMute, SetVolume, State, SwitchProfile,
};
use std::time::Duration;

/// Send one command, then return the state snapshot that follows its ack.
async fn command_state(
    socket: &mut Socket,
    id: &str,
    body: MessageBody,
    request_type: &str,
) -> State {
    send(socket, id, body).await;
    receive_ack(socket, request_type).await;
    match receive_type(socket, "state").await.body {
        MessageBody::State(state) => state,
        other => panic!("expected state, got {other:?}"),
    }
}

#[tokio::test]
async fn mute_correction_and_bypass_update_the_snapshot() {
    let (server, backend, dir) = start_server("commands-state").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Remote", vec![Capability::Control]).await;

    let state = command_state(
        &mut socket,
        "m-1",
        MessageBody::SetMute(SetMute { mute: true }),
        "set_mute",
    )
    .await;
    assert!(state.mute);
    assert_eq!(state.volume, 50.0, "mute leaves volume alone");

    let state = command_state(
        &mut socket,
        "c-1",
        MessageBody::SetCorrection(SetCorrection { enabled: false }),
        "set_correction",
    )
    .await;
    assert!(!state.correction_enabled);

    // Bypass with Correction off must not switch Correction on or bypass.
    let state = command_state(
        &mut socket,
        "b-1",
        MessageBody::BypassHold(nf_remote_proto::BypassHold {}),
        "bypass_hold",
    )
    .await;
    assert!(!state.bypassed);
    assert!(!state.correction_enabled);

    let state = command_state(
        &mut socket,
        "c-2",
        MessageBody::SetCorrection(SetCorrection { enabled: true }),
        "set_correction",
    )
    .await;
    assert!(state.correction_enabled);

    let state = command_state(
        &mut socket,
        "b-2",
        MessageBody::BypassHold(nf_remote_proto::BypassHold {}),
        "bypass_hold",
    )
    .await;
    assert!(state.bypassed);

    let state = command_state(
        &mut socket,
        "b-3",
        MessageBody::BypassRelease(nf_remote_proto::BypassRelease {}),
        "bypass_release",
    )
    .await;
    assert!(!state.bypassed);
    assert!(state.correction_enabled, "release keeps Correction on");

    for call in [
        "set_mute:true",
        "set_correction:false",
        "bypass_hold",
        "bypass_release",
    ] {
        assert!(
            backend.calls().iter().any(|seen| seen.starts_with(call)),
            "{call}"
        );
    }
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn switch_profile_applies_it_and_refuses_an_unknown_id() {
    let (server, _backend, dir) = start_server("commands-profile").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Switcher", vec![Capability::Control]).await;

    let state = command_state(
        &mut socket,
        "p-1",
        MessageBody::SwitchProfile(SwitchProfile {
            profile_id: "prf_hd600".to_string(),
        }),
        "switch_profile",
    )
    .await;
    assert_eq!(state.active_profile_id.as_deref(), Some("prf_hd600"));
    assert!(
        state.correction_enabled,
        "a profile leaves Correction as it is"
    );

    send(
        &mut socket,
        "p-2",
        MessageBody::SwitchProfile(SwitchProfile {
            profile_id: "prf_missing".to_string(),
        }),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::NotAvailable);
    assert!(error.retryable);
    assert_eq!(error.reply_to.as_deref(), Some("p-2"));
    assert_eq!(error.details.expect("details")["profileId"], "prf_missing");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn control_burst_is_rate_limited_after_the_bucket_empties() {
    let (server, _backend, dir) = start_server("commands-rate").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Burst", vec![Capability::Control]).await;

    for index in 0..60 {
        send(
            &mut socket,
            &format!("v-{index}"),
            MessageBody::SetVolume(SetVolume {
                volume: f64::from(index),
            }),
        )
        .await;
    }
    let mut acks_before_limit = 0;
    let mut limited_reply = None;
    for _ in 0..400 {
        match receive(&mut socket).await.body {
            MessageBody::Ack(_) => acks_before_limit += 1,
            MessageBody::Error(error) if error.code == ErrorCode::RateLimited => {
                limited_reply = Some(error);
                break;
            }
            _ => {}
        }
    }
    let error = limited_reply.expect("a burst of 60 hits the limit");
    assert!(error.retryable);
    assert!(error.reply_to.is_some());
    assert!(
        error.details.expect("details")["retryAfterMs"]
            .as_u64()
            .unwrap()
            > 0
    );
    // The bucket holds 40 and refills at 20 a second: far fewer than 60 pass.
    assert!(
        acks_before_limit <= 45,
        "{acks_before_limit} acks before the limit"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_hold_ends_with_its_phone_however_the_phone_goes() {
    let (server, backend, dir) = start_server("commands-hold").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Remote", vec![Capability::Control]).await;
    let (mut other, _, _, _) = pair_phone(
        &server,
        &server.start_pairing().expect("pairing armed"),
        "Other",
        vec![Capability::Control],
    )
    .await;

    // Dropped mid-hold: the desktop must come back out of bypass.
    send(
        &mut socket,
        "b-1",
        MessageBody::BypassHold(nf_remote_proto::BypassHold {}),
    )
    .await;
    receive_ack(&mut socket, "bypass_hold").await;
    assert!(backend.state.lock().unwrap().bypassed);
    drop(socket);
    wait_for_live(&server, 1).await;
    assert!(
        !backend.state.lock().unwrap().bypassed,
        "a dropped hold releases"
    );

    // Forgotten mid-hold.
    send(
        &mut other,
        "b-2",
        MessageBody::BypassHold(nf_remote_proto::BypassHold {}),
    )
    .await;
    receive_ack(&mut other, "bypass_hold").await;
    send(
        &mut other,
        "f-1",
        MessageBody::ForgetDevice(nf_remote_proto::ForgetDevice {}),
    )
    .await;
    receive_ack(&mut other, "forget_device").await;
    wait_for_close(&mut other, Duration::from_secs(2)).await;
    wait_for_live(&server, 0).await;
    assert!(
        !backend.state.lock().unwrap().bypassed,
        "a forgotten hold releases"
    );
    assert_eq!(
        backend
            .calls()
            .iter()
            .filter(|call| *call == "bypass_release")
            .count(),
        2
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_released_hold_is_not_released_again_on_close() {
    let (server, backend, dir) = start_server("commands-release").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _, _, _) =
        pair_phone(&server, &ticket, "Remote", vec![Capability::Control]).await;
    send(
        &mut socket,
        "b-1",
        MessageBody::BypassHold(nf_remote_proto::BypassHold {}),
    )
    .await;
    receive_ack(&mut socket, "bypass_hold").await;
    send(
        &mut socket,
        "b-2",
        MessageBody::BypassRelease(nf_remote_proto::BypassRelease {}),
    )
    .await;
    receive_ack(&mut socket, "bypass_release").await;
    drop(socket);
    wait_for_live(&server, 0).await;
    assert_eq!(
        backend
            .calls()
            .iter()
            .filter(|call| *call == "bypass_release")
            .count(),
        1
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
