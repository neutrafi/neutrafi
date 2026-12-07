//! Backward-compatible `resume` hint inside `auth_ok` (protocol §8.5).

use nf_remote_proto::{AuthOk, DesktopInfo, Message, MessageBody, SurveyResume};
use serde_json::{json, Value};

fn auth_ok_json(resume: Option<Value>) -> String {
    let mut payload = json!({
        "sessionToken": "st_4kP8mW2nQ6rT0vY3zC7fH1jL5sD9bG2eA6xK8uN4oM",
        "expiresInSec": 600,
        "desktop": { "name": "Studio Mac", "appVersion": "2.4.0" },
        "capabilities": ["control", "survey_mic"]
    });
    if let Some(resume) = resume {
        payload["resume"] = resume;
    }
    json!({
        "protocol": "neutrafi.remote",
        "version": 1,
        "id": "s-9",
        "type": "auth_ok",
        "payload": payload
    })
    .to_string()
}

fn resume(point_index: u32, point_count: u32) -> SurveyResume {
    SurveyResume {
        survey_id: "srv_1a2b3c_4".into(),
        point_index,
        point_count,
        captured_point_ids: vec!["pt_001".into(), "pt_002".into()],
        active: true,
    }
}

fn auth_ok_with(resume: SurveyResume) -> Message {
    Message::new(
        "s-10",
        MessageBody::AuthOk(AuthOk {
            session_token: "st_4kP8mW2nQ6rT0vY3zC7fH1jL5sD9bG2eA6xK8uN4oM".into(),
            pairing_token: None,
            expires_in_sec: 600,
            desktop: DesktopInfo {
                name: "Studio Mac".into(),
                app_version: "2.4.0".into(),
            },
            capabilities: vec![],
            resume: Some(resume),
        }),
    )
}

#[test]
fn auth_ok_without_resume_still_parses_from_older_desktops() {
    let message = Message::parse_json(&auth_ok_json(None)).expect("older desktop");
    let MessageBody::AuthOk(auth_ok) = message.body else {
        panic!("expected auth_ok");
    };
    assert!(auth_ok.resume.is_none());
    let encoded = serde_json::to_value(&auth_ok).unwrap();
    assert!(
        encoded.get("resume").is_none(),
        "an absent hint must not appear on the wire"
    );
}

#[test]
fn resume_hint_round_trips_with_survey_position() {
    let message = Message::parse_json(&auth_ok_json(Some(json!({
        "surveyId": "srv_1a2b3c_4",
        "pointIndex": 3,
        "pointCount": 9,
        "capturedPointIds": ["pt_001", "pt_002"],
        "active": true
    }))))
    .expect("resume hint");
    let MessageBody::AuthOk(auth_ok) = message.body else {
        panic!("expected auth_ok");
    };
    assert_eq!(auth_ok.resume, Some(resume(3, 9)));
}

#[test]
fn resume_hint_fields_are_optional_on_the_wire() {
    let message = Message::parse_json(&auth_ok_json(Some(json!({
        "surveyId": "srv_1a2b3c_4",
        "pointIndex": 1,
        "pointCount": 9
    }))))
    .expect("minimal hint");
    let MessageBody::AuthOk(auth_ok) = message.body else {
        panic!("expected auth_ok");
    };
    let hint = auth_ok.resume.expect("hint");
    assert!(hint.captured_point_ids.is_empty());
    assert!(!hint.active, "active defaults to false");
}

#[test]
fn resume_hint_serialises_back_to_the_same_shape() {
    let message = auth_ok_with(resume(3, 9));
    message.validate().expect("valid hint");
    let text = message.to_json().unwrap();
    let parsed = Message::parse_json(&text).unwrap();
    assert_eq!(parsed, message);
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["payload"]["resume"]["pointIndex"], 3);
    assert_eq!(value["payload"]["resume"]["capturedPointIds"][1], "pt_002");
}

#[test]
fn resume_hint_positions_are_range_checked() {
    assert!(auth_ok_with(resume(0, 9)).validate().is_err());
    assert!(auth_ok_with(resume(10, 9)).validate().is_err());
    assert!(auth_ok_with(resume(1, 0)).validate().is_err());
    assert!(auth_ok_with(resume(9, 9)).validate().is_ok());
}

#[test]
fn resume_hint_rejects_bad_ids_and_oversized_capture_lists() {
    let mut bad_survey = resume(3, 9);
    bad_survey.survey_id = "srv/../escape".into();
    assert!(auth_ok_with(bad_survey).validate().is_err());

    let mut bad_point = resume(3, 9);
    bad_point.captured_point_ids = vec!["pt 001".into()];
    assert!(auth_ok_with(bad_point).validate().is_err());

    let mut too_many = resume(3, 3);
    too_many.captured_point_ids = vec![
        "pt_001".into(),
        "pt_002".into(),
        "pt_003".into(),
        "pt_004".into(),
    ];
    assert!(auth_ok_with(too_many).validate().is_err());
}
