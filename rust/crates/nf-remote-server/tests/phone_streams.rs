//! Mic stream edges: one stream per phone, desktop stop, answers that do not
//! match, malformed and late frames, and survey-scoped phone commands.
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
use nf_remote_proto::{
    Ack, Capability, CaptureRequest, ErrorCode, MessageBody, MicStreamStop, SampleEncoding,
    StreamPurpose,
};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message as WsMessage;

fn capabilities() -> Vec<Capability> {
    vec![
        Capability::Control,
        Capability::SurveyMic,
        Capability::MicStream,
    ]
}

/// Request a stream, answer it with an ack and return its stream number.
async fn open_stream(server: &nf_remote_server::RemoteServer, socket: &mut Socket) -> u32 {
    open_stream_for(server, socket, 60).await
}

async fn open_stream_for(
    server: &nf_remote_server::RemoteServer,
    socket: &mut Socket,
    max_seconds: u32,
) -> u32 {
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, max_seconds)
        .expect("request");
    let request = receive_type(socket, "mic_stream_request").await;
    send(
        socket,
        "c-ack",
        MessageBody::Ack(Ack {
            reply_to: request.id.clone(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    stream_no
}

#[tokio::test]
async fn second_stream_request_is_refused_while_one_is_open() {
    let (server, backend, dir) = start_server("stream-second").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let first = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("first request");
    receive_type(&mut socket, "mic_stream_request").await;

    let second = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("second request");
    assert_ne!(first, second);
    assert_eq!(
        stream_events(&backend, 1).await,
        vec![format!("ended:srv_test:{second}:refused")]
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn desktop_stop_ends_the_open_stream_and_tells_the_phone() {
    let (server, backend, dir) = start_server("stream-stop").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let stream_no = open_stream(&server, &mut socket).await;
    assert_eq!(
        stream_events(&backend, 1).await[0],
        format!("started:srv_test:{stream_no}")
    );

    // A stop for another stream number does nothing; the next stop is ours.
    server.stop_mic_stream("srv_test", stream_no + 1);
    server.stop_mic_stream("srv_test", stream_no);
    match receive_type(&mut socket, "mic_stream_stop").await.body {
        MessageBody::MicStreamStop(stop) => {
            assert_eq!(stop.stream_no, stream_no);
            assert_eq!(stop.reason.as_deref(), Some("stopped"));
        }
        other => panic!("expected mic_stream_stop, got {other:?}"),
    }
    assert_eq!(
        stream_events(&backend, 2).await[1],
        format!("ended:srv_test:{stream_no}:stopped")
    );
    assert_eq!(backend.stream_events.lock().unwrap().len(), 2);
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_stream_answer_for_another_request_is_not_the_phones_answer() {
    let (server, backend, dir) = start_server("stream-answer").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    receive_type(&mut socket, "mic_stream_request").await;

    send(
        &mut socket,
        "c-stray",
        MessageBody::Ack(Ack {
            reply_to: "s-unknown".to_string(),
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.reply_to.as_deref(), Some("c-stray"));

    // The stream is still pending: no started event, and a stop still reaches the phone.
    assert!(backend.stream_events.lock().unwrap().is_empty());
    server.stop_mic_stream("srv_test", stream_no);
    let stop = receive_type(&mut socket, "mic_stream_stop").await;
    assert!(matches!(stop.body, MessageBody::MicStreamStop(_)));
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn malformed_and_late_frames_are_handled_on_an_open_stream() {
    let (server, backend, dir) = start_server("stream-frames").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let stream_no = open_stream(&server, &mut socket).await;
    stream_events(&backend, 1).await;

    socket
        .send(WsMessage::Binary(vec![1, 2, 3].into()))
        .await
        .unwrap();
    let error = next_error(&mut socket).await;
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(error.message, "Malformed mic stream frame.");
    assert_eq!(error.reply_to, None);

    socket.send(frame(stream_no, 0, 480, false)).await.unwrap();
    // A replay from before the stream's next sample, and a frame of another
    // stream, are dropped without an event.
    socket.send(frame(stream_no, 0, 480, false)).await.unwrap();
    socket
        .send(frame(stream_no + 1, 480, 480, false))
        .await
        .unwrap();
    socket
        .send(frame(stream_no, 480, 480, false))
        .await
        .unwrap();
    socket.send(frame(stream_no, 960, 480, true)).await.unwrap();

    assert_eq!(
        stream_events(&backend, 5).await,
        vec![
            format!("started:srv_test:{stream_no}"),
            format!("chunk:{stream_no}:0:0:480:false"),
            format!("chunk:{stream_no}:480:0:480:false"),
            format!("chunk:{stream_no}:960:0:480:true"),
            format!("ended:srv_test:{stream_no}:final"),
        ]
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn audio_ahead_of_time_or_past_the_asked_seconds_is_ignored() {
    let (server, backend, dir) = start_server("stream-limits").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;

    // Ten seconds of audio cannot exist yet, right after the request.
    let early = open_stream(&server, &mut socket).await;
    for first_sample in [0, 480_000, 480] {
        let sent = frame(early, first_sample, 480, false);
        socket.send(sent).await.unwrap();
    }
    stream_events(&backend, 3).await;
    server.stop_mic_stream("srv_test", early);
    receive_type(&mut socket, "mic_stream_stop").await;

    // One second was asked for.
    let long = open_stream_for(&server, &mut socket, 1).await;
    for first_sample in [48_000, 47_520] {
        let sent = frame(long, first_sample, 480, false);
        socket.send(sent).await.unwrap();
    }
    stream_events(&backend, 6).await;
    server.stop_mic_stream("srv_test", long);
    receive_type(&mut socket, "mic_stream_stop").await;

    assert_eq!(
        *backend.stream_events.lock().unwrap(),
        vec![
            format!("started:srv_test:{early}"),
            format!("chunk:{early}:0:0:480:false"),
            format!("chunk:{early}:480:0:480:false"),
            format!("ended:srv_test:{early}:stopped"),
            format!("started:srv_test:{long}"),
            format!("chunk:{long}:47520:47520:480:false"),
            format!("ended:srv_test:{long}:stopped"),
        ]
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn survey_scoped_commands_ignore_other_surveys() {
    let (server, _backend, dir) = start_server("phone-scope").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;

    server.cancel_capture("srv_other", "pt_001");
    assert_no_type(&mut socket, "error", std::time::Duration::from_millis(50)).await;

    server
        .request_capture(CaptureRequest {
            survey_id: "srv_other".to_string(),
            point_id: "pt_001".to_string(),
            duration_ms: 1000,
            sample_rate_hz: nf_remote_proto::CAPTURE_SAMPLE_RATE_HZ,
            channels: 1,
            encoding: SampleEncoding::F32le,
            max_chunk_bytes: 65_536,
            output_route: None,
        })
        .expect("valid request");
    assert_no_type(
        &mut socket,
        "capture_request",
        std::time::Duration::from_millis(50),
    )
    .await;

    server.stop_mic_stream("srv_other", 7);
    assert_no_type(
        &mut socket,
        "mic_stream_stop",
        std::time::Duration::from_millis(50),
    )
    .await;
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn phone_stop_ends_only_the_matching_stream_with_its_reason() {
    let (server, backend, dir) = start_server("stream-phone-stop").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let stream_no = open_stream(&server, &mut socket).await;
    stream_events(&backend, 1).await;

    // A stop for another stream number is ignored.
    send(
        &mut socket,
        "s-other",
        MessageBody::MicStreamStop(MicStreamStop {
            survey_id: "srv_test".to_string(),
            stream_no: stream_no + 1,
            reason: Some("done".to_string()),
        }),
    )
    .await;
    // The matching stop without a reason is recorded as stopped_by_phone.
    send(
        &mut socket,
        "s-1",
        MessageBody::MicStreamStop(MicStreamStop {
            survey_id: "srv_test".to_string(),
            stream_no,
            reason: None,
        }),
    )
    .await;
    assert_eq!(
        stream_events(&backend, 2).await,
        vec![
            format!("started:srv_test:{stream_no}"),
            format!("ended:srv_test:{stream_no}:stopped_by_phone"),
        ]
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_stream_for_a_survey_the_phone_did_not_join_is_never_requested() {
    let (server, backend, dir) = start_server("stream-other-survey").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    server
        .request_mic_stream("srv_other", StreamPurpose::Locate, 480, 60)
        .expect("a phone is joined, so the request is queued");
    assert_no_type(
        &mut socket,
        "mic_stream_request",
        std::time::Duration::from_millis(50),
    )
    .await;
    assert!(backend.stream_events.lock().unwrap().is_empty());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn frames_still_on_their_way_when_a_stream_stops_are_not_an_error() {
    let (server, backend, dir) = start_server("stream-late").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let stream_no = open_stream(&server, &mut socket).await;
    stream_events(&backend, 1).await;
    server.stop_mic_stream("srv_test", stream_no);
    receive_type(&mut socket, "mic_stream_stop").await;

    for (first_sample, last) in [(0, false), (480, true)] {
        let late = frame(stream_no, first_sample, 480, last);
        socket.send(late).await.unwrap();
    }
    assert_no_type(&mut socket, "error", Duration::from_millis(500)).await;
    // A stream nobody asked for is still an error.
    let stray = frame(stream_no + 1, 0, 480, false);
    socket.send(stray).await.unwrap();
    assert_eq!(
        next_error(&mut socket).await.code,
        ErrorCode::InvalidArgument
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_answer_that_comes_too_late_stops_the_phone_without_an_error() {
    let (server, backend, dir) = start_server("stream-late-answer").await;
    let (mut socket, _) = joined_phone(&server, capabilities()).await;
    let stream_no = server
        .request_mic_stream("srv_test", StreamPurpose::Locate, 480, 60)
        .expect("request");
    let request = receive_type(&mut socket, "mic_stream_request").await;

    // The phone still shows its microphone prompt when the desktop gives up,
    // after 5 s.
    tokio::time::sleep(Duration::from_millis(4_500)).await;
    assert_eq!(
        stream_events(&backend, 1).await,
        vec![format!("ended:srv_test:{stream_no}:no_answer")]
    );
    match receive_type(&mut socket, "mic_stream_stop").await.body {
        MessageBody::MicStreamStop(stop) => assert_eq!(stop.stream_no, stream_no),
        other => panic!("expected mic_stream_stop, got {other:?}"),
    }
    send(
        &mut socket,
        "c-late",
        MessageBody::Ack(Ack {
            reply_to: request.id,
            request_type: "mic_stream_request".to_string(),
            ok: true,
        }),
    )
    .await;
    assert_no_type(&mut socket, "error", Duration::from_millis(500)).await;
    assert_eq!(
        backend.stream_events.lock().unwrap().len(),
        1,
        "not started"
    );
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
