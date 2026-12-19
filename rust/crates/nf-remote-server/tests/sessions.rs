//! Keep-alive, idle timeout, revocation and live-count behaviour.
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
use futures_util::{SinkExt, StreamExt};
use nf_remote_proto::{ErrorCode, Message, MessageBody, SetVolume, StreamPurpose, SurveyRole};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message as WsMessage;

#[tokio::test]
async fn server_pings_a_quiet_connection_at_the_configured_interval() {
    use nf_remote_proto::Capability;
    let (server, _backend, _dir) = start_server_with_keepalive(
        "keepalive-ping",
        Duration::from_millis(60),
        Duration::from_secs(5),
    )
    .await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut socket, _device_id, _session, _pairing) =
        pair_phone(&server, &ticket, "Quiet Phone", vec![Capability::Control]).await;
    let ping = tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            match socket.next().await {
                Some(Ok(WsMessage::Ping(payload))) => break payload,
                Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => {
                    panic!("connection closed before a ping arrived")
                }
                Some(Ok(_)) => {}
            }
        }
    })
    .await
    .expect("server ping arrived");
    assert!(ping.is_empty());
    server.shutdown();
}

#[tokio::test]
async fn a_silent_connection_is_closed_after_the_idle_timeout() {
    use nf_remote_proto::Capability;
    let (server, backend, _dir) = start_server_with_keepalive(
        "keepalive-timeout",
        Duration::from_millis(100),
        Duration::from_secs(1),
    )
    .await;
    let (mut socket, _session) =
        joined_phone(&server, vec![Capability::Control, Capability::SurveyMic]).await;
    assert_eq!(server.joined_phones(), 1);
    // The test client deliberately stops reading, so tungstenite never sends
    // a pong and nothing at all arrives from the phone.
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if server.joined_phones() == 0
                && backend
                    .left
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|survey| survey == "srv_test")
            {
                break true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or(false);
    assert!(closed, "idle connection was not cleaned up");
    assert_eq!(server.joined_phones(), 0);
    wait_for_live(&server, 0).await;
    wait_for_close(&mut socket, Duration::from_secs(1)).await;
    server.shutdown();
}

#[tokio::test]
async fn revoking_a_connected_phone_closes_it_and_stops_commands_and_streams() {
    use nf_remote_proto::Capability;
    let (server, backend, dir) = start_server("revoke-connected").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, device_id, _session_token, _pairing_token) = pair_phone(
        &server,
        &ticket,
        "Phone A",
        vec![
            Capability::Control,
            Capability::SurveyMic,
            Capability::MicStream,
        ],
    )
    .await;
    send(
        &mut phone,
        "j-1",
        MessageBody::SurveyJoin(nf_remote_proto::SurveyJoin {
            survey_id: Some("srv_test".to_string()),
            role: SurveyRole::PhoneMic,
        }),
    )
    .await;
    receive_ack(&mut phone, "survey_join").await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request stream");
    let request = receive_type(&mut phone, "mic_stream_request").await;
    send(
        &mut phone,
        "s-1",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("started:srv_test:{stream_no}")
    );
    assert_eq!(server.joined_phones(), 1);

    assert!(server.revoke_device(&device_id).unwrap());
    // Sent while revoking: it must never reach the backend.
    let volume = Message::new(
        "c-after-revoke",
        MessageBody::SetVolume(SetVolume { volume: 91.0 }),
    )
    .to_json()
    .unwrap();
    let _ = phone.send(WsMessage::Text(volume.into())).await;
    wait_for_close(&mut phone, Duration::from_secs(1)).await;

    assert!(
        !backend
            .calls()
            .iter()
            .any(|call| call.starts_with("set_volume:")),
        "a revoked phone must not reach the backend: {:?}",
        backend.calls()
    );
    assert_eq!(
        stream_events(&backend, 2).await[1],
        format!("ended:srv_test:{stream_no}:disconnected")
    );
    assert_eq!(server.joined_phones(), 0);
    wait_for_live(&server, 0).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn revoking_an_away_phone_refuses_its_session_token() {
    use nf_remote_proto::{Auth, AuthMethod, Capability};
    let (server, _backend, dir) = start_server("revoke-away").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, device_id, session_token, _pairing_token) =
        pair_phone(&server, &ticket, "Phone Away", vec![Capability::Control]).await;
    phone.close(None).await.expect("close");
    wait_for_live(&server, 0).await;
    assert!(server.revoke_device(&device_id).unwrap());

    let mut again = connect(&server, &server.pin()).await.expect("connect");
    send(&mut again, "h-1", MessageBody::Hello(test_hello())).await;
    assert!(matches!(
        receive(&mut again).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut again,
        "a-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::SessionToken,
            token: Some(session_token),
            code: None,
            device_name: None,
        }),
    )
    .await;
    match receive(&mut again).await.body {
        MessageBody::Error(error) => {
            assert!(matches!(
                error.code,
                ErrorCode::NotAuthenticated | ErrorCode::PairingInvalid
            ));
            assert!(!error.retryable);
        }
        other => panic!("expected a refused session token, got {other:?}"),
    }
    assert_eq!(server.live_connections().connections, 0);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn revoking_one_phone_leaves_another_paired_phone_connected() {
    use nf_remote_proto::Capability;
    let (server, backend, dir) = start_server("revoke-other").await;
    let first = server.start_pairing().expect("first pairing");
    let (mut phone_a, device_a, _, _) =
        pair_phone(&server, &first, "Phone A", vec![Capability::Control]).await;
    let second = server.start_pairing().expect("second pairing");
    let (mut phone_b, device_b, _, _) =
        pair_phone(&server, &second, "Phone B", vec![Capability::Control]).await;
    wait_for_live(&server, 2).await;

    assert!(server.revoke_device(&device_a).unwrap());
    wait_for_close(&mut phone_a, Duration::from_secs(1)).await;
    wait_for_live(&server, 1).await;
    let live = server.live_connections();
    assert!(!live.is_connected(&device_a));
    assert!(live.is_connected(&device_b));

    send(
        &mut phone_b,
        "c-1",
        MessageBody::SetVolume(SetVolume { volume: 37.0 }),
    )
    .await;
    let ack = receive_ack(&mut phone_b, "set_volume").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    assert!(backend.calls().contains(&"set_volume:37".to_string()));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn forgetting_from_the_phone_removes_the_device_and_closes_the_socket() {
    use nf_remote_proto::Capability;
    let (server, _backend, dir) = start_server("forget-from-phone").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, _device_id, _session, _pairing) =
        pair_phone(&server, &ticket, "Phone Gone", vec![Capability::Control]).await;
    send(
        &mut phone,
        "f-1",
        MessageBody::ForgetDevice(nf_remote_proto::ForgetDevice {}),
    )
    .await;
    receive_ack(&mut phone, "forget_device").await;
    wait_for_close(&mut phone, Duration::from_secs(2)).await;
    assert!(server.devices().unwrap().is_empty());
    wait_for_live(&server, 0).await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_forgotten_pairing_token_is_refused_at_the_next_sign_in() {
    use nf_remote_proto::{Auth, AuthMethod, Capability};
    let (server, _backend, dir) = start_server("forgotten-token").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let (mut phone, device_id, _session, pairing_token) =
        pair_phone(&server, &ticket, "Phone Old", vec![Capability::Control]).await;
    phone.close(None).await.expect("close");
    wait_for_live(&server, 0).await;
    assert!(server.revoke_device(&device_id).unwrap());

    let mut again = connect(&server, &server.pin()).await.expect("connect");
    send(&mut again, "h-1", MessageBody::Hello(test_hello())).await;
    assert!(matches!(
        receive(&mut again).await.body,
        MessageBody::HelloAck(_)
    ));
    send(
        &mut again,
        "a-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some(pairing_token),
            code: None,
            device_name: None,
        }),
    )
    .await;
    match receive(&mut again).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::PairingInvalid);
            assert!(!error.retryable);
        }
        other => panic!("expected pairing_invalid, got {other:?}"),
    }
    assert!(server.devices().unwrap().is_empty());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn live_count_follows_authenticated_sockets_only() {
    let (server, _backend, dir) = start_server("live").await;
    assert_eq!(server.live_connections().connections, 0);
    let ticket = server.start_pairing().expect("pairing armed");

    // A socket that never authenticates is never counted.
    let mut unauthenticated = connect(&server, &server.pin()).await.expect("connect");
    send(
        &mut unauthenticated,
        "h-0",
        MessageBody::Hello(test_hello()),
    )
    .await;
    receive(&mut unauthenticated).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(server.live_connections().connections, 0);

    // First pairing authenticates and counts as one live connection.
    let mut phone = connect(&server, &server.pin()).await.expect("connect");
    let pairing_token = authenticate(&mut phone, &ticket.token)
        .await
        .expect("first pairing returns a long-lived token");
    wait_for_live(&server, 1).await;
    let device_id = server.devices().unwrap()[0].id.clone();
    let snapshot = server.live_connections();
    assert!(snapshot.is_connected(&device_id));
    assert_eq!(snapshot.device_ids, vec![device_id.clone()]);

    // A clean close (close frame) releases it.
    phone.close(None).await.expect("close frame");
    wait_for_live(&server, 0).await;
    assert!(!server.live_connections().is_connected(&device_id));

    // A dropped socket with no close frame releases it too.
    let mut reconnect = connect(&server, &server.pin()).await.expect("connect");
    authenticate(&mut reconnect, &pairing_token).await;
    wait_for_live(&server, 1).await;
    drop(reconnect);
    wait_for_live(&server, 0).await;

    // The unauthenticated socket is still open and still uncounted.
    assert_eq!(server.live_connections().connections, 0);
    drop(unauthenticated);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
