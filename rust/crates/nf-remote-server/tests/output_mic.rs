//! Output switching, desktop changes and mic streams.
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
use nf_remote_proto::{ErrorCode, MessageBody, OutputInfo, StreamPurpose, SwitchOutput};

#[tokio::test]
async fn switch_output_switches_and_reports_list_changes() {
    use nf_remote_proto::{Auth, AuthMethod, Capability, Hello, Platform};
    let (server, backend, dir) = start_server("switch-output").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut phone = connect(&server, &server.pin()).await.expect("connect");
    send(
        &mut phone,
        "h-1",
        MessageBody::Hello(Hello {
            client_name: "Output Phone".to_string(),
            client_version: "1.0.0".to_string(),
            platform: Platform::Other,
            capabilities: vec![Capability::Control, Capability::SwitchOutput],
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::HelloAck(ack) => {
            assert!(ack.capabilities.contains(&Capability::SwitchOutput));
        }
        other => panic!("expected hello_ack, got {other:?}"),
    }
    send(
        &mut phone,
        "a-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some(ticket.token),
            code: None,
            device_name: Some("Output Phone".to_string()),
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::AuthOk(ack) => {
            assert!(ack.capabilities.contains(&Capability::SwitchOutput));
        }
        other => panic!("expected auth_ok, got {other:?}"),
    }
    match receive(&mut phone).await.body {
        MessageBody::State(state) => {
            assert_eq!(state.outputs.as_ref().map(|outputs| outputs.len()), Some(2));
        }
        other => panic!("expected state, got {other:?}"),
    }

    // Success: ack, then a state with the new output and the same list.
    send(
        &mut phone,
        "s-1",
        MessageBody::SwitchOutput(SwitchOutput {
            device_id: "dev-b".to_string(),
        }),
    )
    .await;
    let ack = receive_ack(&mut phone, "switch_output").await;
    assert!(matches!(ack.body, MessageBody::Ack(_)));
    match receive_type(&mut phone, "state").await.body {
        MessageBody::State(state) => {
            let output = state.output.expect("switched output");
            assert_eq!(output.device_id, "dev-b");
            assert_eq!(
                state
                    .outputs
                    .unwrap()
                    .iter()
                    .map(|output| output.device_id.as_str())
                    .collect::<Vec<_>>(),
                ["dev-a", "dev-b"]
            );
        }
        other => panic!("expected state, got {other:?}"),
    }
    assert!(backend.calls().contains(&"switch_output:dev-b".to_string()));

    // Unknown device: error, no change, no backend call.
    send(
        &mut phone,
        "s-2",
        MessageBody::SwitchOutput(SwitchOutput {
            device_id: "dev-gone".to_string(),
        }),
    )
    .await;
    match receive(&mut phone).await.body {
        MessageBody::Error(error) => {
            assert_eq!(error.code, ErrorCode::NotAvailable);
            assert!(error.retryable);
            assert_eq!(error.reply_to.as_deref(), Some("s-2"));
            assert_eq!(
                error
                    .details
                    .as_ref()
                    .and_then(|details| details.get("deviceId"))
                    .and_then(|value| value.as_str()),
                Some("dev-gone")
            );
        }
        other => panic!("expected error, got {other:?}"),
    }
    assert_eq!(
        backend
            .state
            .lock()
            .unwrap()
            .output
            .as_ref()
            .map(|output| output.device_id.as_str()),
        Some("dev-b")
    );
    assert!(!backend
        .calls()
        .contains(&"switch_output:dev-gone".to_string()));

    // A list change on the desktop reaches the phone as a fresh state.
    backend.state.lock().unwrap().outputs = Some(vec![
        OutputInfo {
            device_id: "dev-b".to_string(),
            name: "Headphones".to_string(),
            sample_rate_hz: 44_100,
            channels: 2,
        },
        OutputInfo {
            device_id: "dev-c".to_string(),
            name: "Desk Speakers".to_string(),
            sample_rate_hz: 48_000,
            channels: 2,
        },
    ]);
    server.publish_state();
    match receive_type(&mut phone, "state").await.body {
        MessageBody::State(state) => {
            let outputs = state.outputs.expect("outputs list");
            assert_eq!(
                outputs
                    .iter()
                    .map(|output| output.name.as_str())
                    .collect::<Vec<_>>(),
                ["Headphones", "Desk Speakers"]
            );
        }
        other => panic!("expected state, got {other:?}"),
    }

    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_desktop_side_change_reaches_an_authenticated_phone() {
    let (server, backend, dir) = start_server("desktop-publish").await;
    let ticket = server.start_pairing().expect("pairing armed");
    let mut phone = connect(&server, &server.pin()).await.expect("connect");
    authenticate(&mut phone, &ticket.token).await;
    let initial = receive_type(&mut phone, "state").await;

    // A volume key on the Mac changes the backend without a phone command.
    {
        let mut state = backend.state.lock().unwrap();
        state.volume = 31.25;
        state.mute = true;
    }
    server.publish_state();
    let pushed = receive_type(&mut phone, "state").await;
    match (initial.body, pushed.body) {
        (MessageBody::State(before), MessageBody::State(after)) => {
            assert_eq!(after.volume, 31.25);
            assert!(after.mute);
            assert!(after.seq > before.seq);
        }
        other => panic!("expected two states, got {other:?}"),
    }
    assert!(backend.calls().is_empty(), "no phone command was applied");
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn mic_stream_frames_reach_the_backend_with_gaps_marked() {
    let (server, backend, _dir) = start_server("mic-stream").await;
    let (mut socket, session) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::SurveyMic,
            nf_remote_proto::Capability::MicStream,
            nf_remote_proto::Capability::Motion,
        ],
    )
    .await;
    assert!(session.contains(&nf_remote_proto::Capability::MicStream));
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    match &request.body {
        MessageBody::MicStreamRequest(body) => {
            assert_eq!(body.stream_no, stream_no);
            assert_eq!(body.frame_samples, 480);
        }
        other => panic!("expected mic_stream_request, got {other:?}"),
    }
    send(
        &mut socket,
        "c-10",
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
    socket
        .send(frame(stream_no, 0, 480, false))
        .await
        .expect("send");
    socket
        .send(frame(stream_no, 960, 480, false))
        .await
        .expect("send");
    socket
        .send(frame(stream_no, 1_440, 100, true))
        .await
        .expect("send");
    let events = stream_events(&backend, 5).await;
    assert_eq!(
        events[1..5],
        [
            format!("chunk:{stream_no}:0:0:480:false"),
            format!("chunk:{stream_no}:960:480:480:false"),
            format!("chunk:{stream_no}:1440:0:100:true"),
            format!("ended:srv_test:{stream_no}:final"),
        ]
    );
}

#[tokio::test]
async fn a_silent_mic_stream_times_out() {
    let (server, backend, _dir) = start_server("mic-timeout").await;
    let (mut socket, _) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::MicStream,
        ],
    )
    .await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Level, 960, 30)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    send(
        &mut socket,
        "c-10",
        MessageBody::Ack(nf_remote_proto::Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    let stop = receive_type(&mut socket, "mic_stream_stop").await;
    match stop.body {
        MessageBody::MicStreamStop(body) => {
            assert_eq!(body.stream_no, stream_no);
            assert_eq!(body.reason.as_deref(), Some("timeout"));
        }
        other => panic!("expected mic_stream_stop, got {other:?}"),
    }
    assert_eq!(
        stream_events(&backend, 2).await[1],
        format!("ended:srv_test:{stream_no}:timeout")
    );
}

#[tokio::test]
async fn permission_denied_ends_the_mic_stream() {
    let (server, backend, _dir) = start_server("mic-denied").await;
    let (mut socket, _) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::MicStream,
        ],
    )
    .await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;
    send(
        &mut socket,
        "c-10",
        MessageBody::Error(nf_remote_proto::ErrorPayload {
            code: ErrorCode::PermissionDenied,
            message: "Microphone access is off.".to_string(),
            retryable: false,
            reply_to: Some(request.id.clone()),
            details: None,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("ended:srv_test:{stream_no}:permission_denied")
    );
}

#[tokio::test]
async fn a_phone_without_mic_stream_is_never_asked() {
    let (server, backend, _dir) = start_server("mic-unsupported").await;
    let (_socket, session) =
        joined_phone(&server, vec![nf_remote_proto::Capability::Control]).await;
    assert!(!session.contains(&nf_remote_proto::Capability::MicStream));
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("ended:srv_test:{stream_no}:unsupported")
    );
}

#[tokio::test]
async fn motion_state_reaches_the_backend_and_stray_frames_are_refused() {
    let (server, backend, _dir) = start_server("motion").await;
    let (mut socket, _) = joined_phone(
        &server,
        vec![
            nf_remote_proto::Capability::Control,
            nf_remote_proto::Capability::Motion,
        ],
    )
    .await;
    send(
        &mut socket,
        "c-20",
        MessageBody::MotionState(nf_remote_proto::MotionState {
            survey_id: "srv_test".to_string(),
            still: true,
        }),
    )
    .await;
    assert_eq!(stream_events(&backend, 1).await[0], "motion:srv_test:true");
    socket.send(frame(1, 0, 480, false)).await.expect("send");
    match receive_type(&mut socket, "error").await.body {
        MessageBody::Error(error) => assert_eq!(error.code, ErrorCode::InvalidArgument),
        other => panic!("expected error, got {other:?}"),
    }
}

#[tokio::test]
async fn request_mic_stream_needs_a_joined_phone() {
    let (server, _backend, _dir) = start_server("mic-nobody").await;
    assert!(server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .is_err());
}
