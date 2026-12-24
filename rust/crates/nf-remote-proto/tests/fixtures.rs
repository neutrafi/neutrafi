//! Interoperability fixtures for NFRP v1.
//!
//! The Rust crate and the mobile Jest suite both read
//! `docs/protocol/examples/*.json`. A fixture must parse, validate and
//! serialise back to the same JSON value.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use nf_remote_proto::{
    Auth, AuthMethod, AuthOk, CaptureUpload, ErrorCode, ErrorPayload, Message, MessageBody,
    ProtocolError, SetVolume, State,
};
use serde_json::Value;

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/protocol/examples")
}

fn fixtures() -> Vec<(PathBuf, Value)> {
    let dir = examples_dir();
    assert!(dir.is_dir(), "missing {dir:?}; run from the workspace root");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read examples")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no JSON fixtures in {dir:?}");
    files
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).expect("read fixture");
            let value: Value = serde_json::from_str(&text).expect("fixture is JSON");
            (path, value)
        })
        .collect()
}

#[test]
fn every_fixture_round_trips() {
    for (path, original) in fixtures() {
        let text = serde_json::to_string(&original).unwrap();
        let message = Message::parse_json(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let encoded = serde_json::to_value(&message)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert_eq!(
            encoded,
            original,
            "{} did not round-trip exactly",
            path.display()
        );
        assert_eq!(message.protocol, "neutrafi.remote");
        assert_eq!(message.version, 1);
    }
}

#[test]
fn fixtures_cover_every_message_type() {
    let mut seen = BTreeSet::new();
    for (path, value) in fixtures() {
        let text = serde_json::to_string(&value).unwrap();
        let message = Message::parse_json(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        seen.insert(message.body.type_name());
    }
    let expected: BTreeSet<&str> = [
        "ack",
        "auth",
        "auth_ok",
        "bypass_hold",
        "bypass_release",
        "forget_device",
        "capture_ready",
        "capture_request",
        "capture_result",
        "capture_upload",
        "error",
        "hello",
        "hello_ack",
        "mic_stream_request",
        "mic_stream_stop",
        "motion_state",
        "pairing_commitment",
        "pairing_confirm",
        "pairing_nonce",
        "pairing_reveal",
        "phone_log",
        "position_guidance",
        "position_update",
        "remote_action",
        "remote_view",
        "set_neutrafi",
        "set_mute",
        "set_volume",
        "state",
        "survey_ended",
        "survey_join",
        "survey_leave",
        "switch_output",
        "switch_profile",
    ]
    .into_iter()
    .collect();
    assert_eq!(seen, expected, "fixtures must cover every v1 message type");
}

#[test]
fn new_message_uses_current_protocol() {
    let message = Message::new("c-999", MessageBody::SetVolume(SetVolume { volume: 72.5 }));
    assert_eq!(message.protocol, "neutrafi.remote");
    assert_eq!(message.version, 1);
    let json = message.to_json().unwrap();
    assert!(json.contains("\"type\":\"set_volume\""));
    assert!(json.contains("\"payload\":{\"volume\":72.5}"));
    let parsed = Message::parse_json(&json).unwrap();
    assert_eq!(parsed, message);
    assert_eq!(parsed.body.type_name(), "set_volume");
}

#[test]
fn rejects_wrong_protocol_and_version() {
    let bad_protocol =
        r#"{"protocol":"not-neutrafi","version":1,"id":"c-1","type":"bypass_hold","payload":{}}"#;
    assert!(matches!(
        Message::parse_json(bad_protocol),
        Err(ProtocolError::InvalidProtocol(_))
    ));

    let bad_version = r#"{"protocol":"neutrafi.remote","version":2,"id":"c-1","type":"bypass_hold","payload":{}}"#;
    assert!(matches!(
        Message::parse_json(bad_version),
        Err(ProtocolError::UnsupportedVersion(2))
    ));
}

#[test]
fn rejects_invalid_command_values() {
    for volume in [-0.1, 100.1, f64::NAN, f64::INFINITY] {
        let message = Message::new("c-1", MessageBody::SetVolume(SetVolume { volume }));
        assert!(matches!(message.validate(), Err(ProtocolError::Invalid(_))));
    }

    let bad_id = Message::new("bad id!", MessageBody::BypassHold(Default::default()));
    assert!(bad_id.validate().is_err());
}

#[test]
fn rejects_bad_auth_combinations() {
    let missing_code = Message::new(
        "c-1",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingCode,
            token: None,
            code: None,
            device_name: None,
        }),
    );
    assert!(missing_code.validate().is_err());

    let short_token = Message::new(
        "c-2",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingToken,
            token: Some("short".into()),
            code: None,
            device_name: None,
        }),
    );
    assert!(short_token.validate().is_err());

    let good = Message::new(
        "c-3",
        MessageBody::Auth(Auth {
            method: AuthMethod::PairingCode,
            token: None,
            code: Some("428137".into()),
            device_name: Some("Ada's iPhone".into()),
        }),
    );
    assert!(good.validate().is_ok());
}

#[test]
fn rejects_bad_capture_hashes() {
    let upload = CaptureUpload {
        survey_id: "srv_room01".into(),
        point_id: "pt_003".into(),
        sequence: 0,
        sample_count: 8,
        pcm_base64: "AAAAAA==".into(),
        sha256: "ABC".into(),
        final_chunk: true,
        captured_at_ms: None,
    };
    let message = Message::new("c-1", MessageBody::CaptureUpload(upload));
    assert!(matches!(message.validate(), Err(ProtocolError::Invalid(_))));
}

#[test]
fn accepts_a_representative_state() {
    let state = State {
        seq: 1,
        volume: 68.0,
        mute: false,
        neutrafi_enabled: true,
        bypassed: false,
        processing: None,
        plays: "Nothing to change".into(),
        active_profile_id: Some("prf_studio".into()),
        profiles: Vec::new(),
        output: None,
        outputs: None,
        headroom_db: 4.5,
        survey: None,
        updated_at: None,
        effect_state: None,
        effect_message: None,
    };
    let message = Message::new("s-1", MessageBody::State(state));
    assert!(message.validate().is_ok());
}

#[test]
fn effect_state_and_message_are_validated() {
    let base = State {
        seq: 1,
        volume: 50.0,
        mute: false,
        neutrafi_enabled: true,
        bypassed: false,
        processing: Some(false),
        plays: "Nothing to change".into(),
        active_profile_id: None,
        profiles: Vec::new(),
        output: None,
        outputs: None,
        headroom_db: 0.0,
        survey: None,
        updated_at: None,
        effect_state: Some("not_set_up".into()),
        effect_message: Some("Neutrafi is not set up on Speakers.".into()),
    };
    assert!(Message::new("s-1", MessageBody::State(base.clone()))
        .validate()
        .is_ok());

    let mut bad_code = base.clone();
    bad_code.effect_state = Some("Not Set Up".into());
    assert!(Message::new("s-1", MessageBody::State(bad_code))
        .validate()
        .is_err());

    let mut too_long = base;
    too_long.effect_message = Some("x".repeat(301));
    assert!(Message::new("s-1", MessageBody::State(too_long))
        .validate()
        .is_err());
}

#[test]
fn auth_ok_token_lengths_are_checked() {
    let bad = AuthOk {
        session_token: "too-short".into(),
        pairing_token: None,
        expires_in_sec: 600,
        desktop: nf_remote_proto::DesktopInfo {
            name: "Studio Mac".into(),
            app_version: "2.4.0".into(),
        },
        capabilities: vec![],
        resume: None,
    };
    let message = Message::new("s-1", MessageBody::AuthOk(bad));
    assert!(message.validate().is_err());
}

#[test]
fn error_codes_are_stable() {
    let error = ErrorPayload {
        code: ErrorCode::PairingInvalid,
        message: "That code is not valid or has expired.".into(),
        retryable: false,
        reply_to: Some("c-2".into()),
        details: None,
    };
    let message = Message::new("s-1", MessageBody::Error(error));
    let json = message.to_json().unwrap();
    assert!(json.contains("\"code\":\"pairing_invalid\""));
    Message::parse_json(&json).unwrap();
}

#[test]
fn capture_request_optional_output_route_is_validated() {
    let path = examples_dir().join("capture_request.json");
    let mut json: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert!(Message::parse_json(&json.to_string()).is_ok());
    json["payload"]["outputRoute"] = serde_json::json!([2, 3]);
    let parsed = Message::parse_json(&json.to_string()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), json);
    json["payload"]["outputRoute"] = serde_json::json!([]);
    assert!(Message::parse_json(&json.to_string()).is_err());
    json["payload"]["outputRoute"] = serde_json::json!([1024]);
    assert!(Message::parse_json(&json.to_string()).is_err());
}

#[test]
fn state_outputs_list_is_optional_and_validated() {
    let path = examples_dir().join("state.json");
    let mut json: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let original = json.clone();
    let parsed = Message::parse_json(&json.to_string()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), original);

    json["payload"].as_object_mut().unwrap().remove("outputs");
    let parsed = Message::parse_json(&json.to_string()).unwrap();
    assert!(serde_json::to_value(parsed).unwrap()["payload"]
        .get("outputs")
        .is_none());

    let output = original["payload"]["outputs"][0].clone();
    json["payload"]["outputs"] = serde_json::Value::Array(vec![output; 33]);
    assert!(Message::parse_json(&json.to_string()).is_err());

    let mut invalid = original.clone();
    invalid["payload"]["outputs"][0]["name"] = serde_json::json!("");
    assert!(Message::parse_json(&invalid.to_string()).is_err());
}

#[test]
fn switch_output_validates_a_device_id() {
    let mut payload = serde_json::from_str::<Value>(
        &fs::read_to_string(examples_dir().join("switch_output.json")).unwrap(),
    )
    .unwrap();
    let parsed = Message::parse_json(&payload.to_string()).unwrap();
    assert_eq!(parsed.body.type_name(), "switch_output");
    assert_eq!(serde_json::to_value(parsed).unwrap(), payload);

    payload["payload"]["deviceId"] = serde_json::json!("");
    assert!(Message::parse_json(&payload.to_string()).is_err());
    payload["payload"]["deviceId"] = serde_json::json!("x".repeat(257));
    assert!(Message::parse_json(&payload.to_string()).is_err());
}

#[test]
fn phone_log_round_trips_and_enforces_the_text_limit() {
    let mut payload = serde_json::from_str::<Value>(
        &fs::read_to_string(examples_dir().join("phone_log.json")).unwrap(),
    )
    .unwrap();
    let parsed = Message::parse_json(&payload.to_string()).unwrap();
    assert_eq!(parsed.body.type_name(), "phone_log");
    assert_eq!(serde_json::to_value(&parsed).unwrap(), payload);

    payload["payload"]["text"] = serde_json::json!("");
    assert!(Message::parse_json(&payload.to_string()).is_err());

    let limit = nf_remote_proto::MAX_PHONE_LOG_TEXT_BYTES;
    payload["payload"]["text"] = serde_json::json!("x".repeat(limit));
    assert!(Message::parse_json(&payload.to_string()).is_ok());
    payload["payload"]["text"] = serde_json::json!("x".repeat(limit + 1));
    assert!(matches!(
        Message::parse_json(&payload.to_string()),
        Err(ProtocolError::Invalid(_))
    ));
}

/// Both programs read `limits.jsonl`, so a limit cannot differ between the
/// desktop and the phone. Each case changes one field of an example message.
#[test]
fn field_limits_match_the_shared_cases() {
    let cases = fs::read_to_string(examples_dir().join("limits.jsonl")).unwrap();
    let mut wrong = Vec::new();
    for line in cases.lines() {
        let case: Value = serde_json::from_str(line).unwrap();
        let file = examples_dir().join(case["file"].as_str().unwrap());
        let mut message: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        let (last, parents) = case["path"].as_array().unwrap().split_last().unwrap();
        let mut target = &mut message;
        for key in parents {
            target = match key.as_u64() {
                Some(index) => &mut target[index as usize],
                None => &mut target[key.as_str().unwrap()],
            };
        }
        let count = |pair: &Value| pair[1].as_u64().unwrap() as usize;
        let value = match (case.get("repeat"), case.get("items")) {
            (Some(text), _) => text[0].as_str().unwrap().repeat(count(text)).into(),
            (_, Some(items)) => vec![items[0].clone(); count(items)].into(),
            _ => case["value"].clone(),
        };
        match last.as_u64() {
            Some(index) => target[index as usize] = value,
            None => target[last.as_str().unwrap()] = value,
        }
        let accepted = Message::parse_json(&message.to_string()).is_ok();
        if accepted != case["ok"].as_bool().unwrap() {
            wrong.push(line);
        }
    }
    assert!(wrong.is_empty(), "wrong verdict:\n{}", wrong.join("\n"));
}
