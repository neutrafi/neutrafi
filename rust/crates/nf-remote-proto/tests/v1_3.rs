//! Protocol v1.3 messages, capability leniency and the OVS1 frame.

use nf_remote_proto::{Capability, ErrorCode, Message, MessageBody, MicFrame};
use serde_json::{json, Value};

fn message(kind: &str, payload: Value) -> String {
    json!({
        "protocol": "neutrafi.remote",
        "version": 1,
        "id": "m-1",
        "type": kind,
        "payload": payload
    })
    .to_string()
}

fn parse(kind: &str, payload: Value) -> Result<Message, nf_remote_proto::ProtocolError> {
    Message::parse_json(&message(kind, payload))
}

#[test]
fn unknown_capabilities_are_ignored() {
    let text = message(
        "hello",
        json!({
            "clientName": "Phone",
            "clientVersion": "1.3.0",
            "platform": "ios",
            "capabilities": ["control", "teleport", "mic_stream", "motion"]
        }),
    );
    let parsed = Message::parse_json(&text).expect("hello");
    let MessageBody::Hello(hello) = parsed.body else {
        panic!("expected hello");
    };
    assert_eq!(
        hello.capabilities,
        vec![
            Capability::Control,
            Capability::MicStream,
            Capability::Motion
        ]
    );
}

#[test]
fn remote_view_round_trips_and_validates() {
    let payload = json!({
        "surveyId": "s-1",
        "revision": 7,
        "view": "target",
        "actions": ["pick_target", "fine_tune", "set_addon"],
        "data": { "selected": "living_room_warm" }
    });
    let parsed = parse("remote_view", payload.clone()).expect("remote_view");
    assert_eq!(parsed.body.type_name(), "remote_view");
    assert_eq!(serde_json::to_value(&parsed).unwrap()["payload"], payload);
    let mut repeated = payload.clone();
    repeated["actions"] = json!(["retry", "retry"]);
    assert!(parse("remote_view", repeated).is_err());
    let mut not_object = payload;
    not_object["data"] = json!([1, 2]);
    assert!(parse("remote_view", not_object).is_err());
}

#[test]
fn remote_actions_check_their_values() {
    let ok = |action: &str, value: Option<Value>| {
        let mut payload = json!({ "surveyId": "s-1", "revision": 3, "action": action });
        if let Some(value) = value {
            payload["value"] = value;
        }
        parse("remote_action", payload)
    };
    assert!(ok("retry", None).is_ok());
    assert!(ok("apply", None).is_ok());
    assert!(ok("retry", Some(json!({}))).is_err());
    assert!(ok("choose_area", Some(json!({ "area": "seat" }))).is_ok());
    assert!(ok("choose_area", Some(json!({ "area": "kitchen" }))).is_err());
    assert!(ok("choose_area", None).is_err());
    assert!(ok("remove_spot", Some(json!({ "pointId": "p3" }))).is_ok());
    assert!(ok("pick_target", Some(json!({ "targetId": "studio_flat" }))).is_ok());
    assert!(ok(
        "fine_tune",
        Some(json!({ "bassDb": 2.5, "trebleDb": -1.0 }))
    )
    .is_ok());
    assert!(ok("fine_tune", Some(json!({ "bassDb": 9.0, "trebleDb": 0.0 }))).is_err());
    assert!(ok(
        "set_addon",
        Some(json!({ "addon": "night", "enabled": true }))
    )
    .is_ok());
    assert!(ok(
        "set_addon",
        Some(json!({ "addon": "night", "enabled": "yes" }))
    )
    .is_err());
    assert!(ok("set_strength", Some(json!({ "strength": "gentle" }))).is_ok());
    assert!(ok("set_strength", Some(json!({ "strength": "max" }))).is_err());
    assert!(ok("ab_select", Some(json!({ "side": "b" }))).is_ok());
    assert!(ok(
        "blind_answer",
        Some(json!({ "trialId": "t1", "answer": "x" }))
    )
    .is_ok());
    assert!(ok(
        "blind_answer",
        Some(json!({ "trialId": "t1", "answer": "z" }))
    )
    .is_err());
    assert!(ok("teleport", None).is_err());
}

#[test]
fn mic_stream_messages_validate() {
    let request = json!({
        "surveyId": "s-1",
        "streamNo": 1,
        "purpose": "locate",
        "sampleRateHz": 48000,
        "encoding": "f32le",
        "frameSamples": 960,
        "maxSeconds": 600
    });
    assert!(parse("mic_stream_request", request.clone()).is_ok());
    for (key, bad) in [
        ("streamNo", json!(0)),
        ("streamNo", json!(70000)),
        ("sampleRateHz", json!(44100)),
        ("frameSamples", json!(100)),
        ("maxSeconds", json!(1000)),
    ] {
        let mut changed = request.clone();
        changed[key] = bad;
        assert!(parse("mic_stream_request", changed).is_err(), "{key}");
    }
    assert!(parse(
        "mic_stream_stop",
        json!({ "surveyId": "s-1", "streamNo": 1, "reason": "timeout" })
    )
    .is_ok());
    assert!(parse(
        "mic_stream_stop",
        json!({ "surveyId": "s-1", "streamNo": 1 })
    )
    .is_ok());
}

#[test]
fn position_and_motion_validate() {
    let update = json!({
        "surveyId": "s-1",
        "xM": 2.1,
        "yM": 3.4,
        "uncertaintyM": 0.05,
        "tracking": "ok",
        "still": true,
        "band": "a"
    });
    assert!(parse("position_update", update.clone()).is_ok());
    let mut negative = update;
    negative["xM"] = json!(-1.0);
    assert!(parse("position_update", negative).is_err());
    assert!(parse("motion_state", json!({ "surveyId": "s-1", "still": false })).is_ok());
}

#[test]
fn stale_view_is_an_error_code() {
    let code: ErrorCode = serde_json::from_value(json!("stale_view")).expect("code");
    assert_eq!(code, ErrorCode::StaleView);
}

#[test]
fn mic_frames_round_trip() {
    let frame = MicFrame {
        stream_no: 3,
        final_frame: false,
        first_sample: 96_000,
        captured_at_unix_ms: 1_784_764_800_000,
        samples: vec![0.0, 0.5, -0.25, 1.0],
    };
    let bytes = frame.encode();
    assert_eq!(&bytes[0..4], b"OVS1");
    assert_eq!(bytes.len(), 32 + 16);
    let decoded = MicFrame::decode(&bytes).expect("decode");
    assert_eq!(decoded, frame);
    assert_eq!(decoded.next_first_sample(), 96_004);
}

#[test]
fn bad_mic_frames_are_rejected() {
    let good = MicFrame {
        stream_no: 1,
        final_frame: false,
        first_sample: 0,
        captured_at_unix_ms: 0,
        samples: vec![0.1; 8],
    }
    .encode();
    assert!(MicFrame::decode(&good[..20]).is_err());
    let mut magic = good.clone();
    magic[0] = b'X';
    assert!(MicFrame::decode(&magic).is_err());
    let mut header = good.clone();
    header[4] = 40;
    assert!(MicFrame::decode(&header).is_err());
    let mut flags = good.clone();
    flags[12] = 2;
    assert!(MicFrame::decode(&flags).is_err());
    let mut stream = good.clone();
    stream[8..12].copy_from_slice(&0u32.to_le_bytes());
    assert!(MicFrame::decode(&stream).is_err());
    let mut partial = good.clone();
    partial.pop();
    assert!(MicFrame::decode(&partial).is_err());
    let mut nan = good.clone();
    nan[32..36].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(MicFrame::decode(&nan).is_err());
    let empty = MicFrame {
        stream_no: 1,
        final_frame: false,
        first_sample: 0,
        captured_at_unix_ms: 0,
        samples: Vec::new(),
    };
    assert!(MicFrame::decode(&empty.encode()).is_err());
    let empty_final = MicFrame {
        final_frame: true,
        ..empty
    };
    assert!(MicFrame::decode(&empty_final.encode()).is_ok());
    let too_long = MicFrame {
        stream_no: 1,
        final_frame: false,
        first_sample: 0,
        captured_at_unix_ms: 0,
        samples: vec![0.0; 4_801],
    };
    assert!(MicFrame::decode(&too_long.encode()).is_err());
    let overflow = MicFrame {
        stream_no: 1,
        final_frame: false,
        first_sample: u64::MAX,
        captured_at_unix_ms: 0,
        samples: vec![0.0; 1],
    };
    assert!(MicFrame::decode(&overflow.encode()).is_err());
    assert_eq!(overflow.next_first_sample(), u64::MAX);
}
