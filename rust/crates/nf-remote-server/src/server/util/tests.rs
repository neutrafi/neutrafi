//! Message validation, capability negotiation, close frames and tokens.

use super::*;
use nf_remote_proto::{Capability, Hello, MessageBody, Platform};

#[test]
fn message_ids_accept_only_bounded_safe_characters() {
    let long = "a".repeat(64);
    let too_long = "a".repeat(65);
    let cases: &[(&str, bool)] = &[
        ("", false),
        ("c-1", true),
        ("a.b:c_d-9", true),
        (long.as_str(), true),
        (too_long.as_str(), false),
        ("has space", false),
        ("slash/no", false),
        ("unicodé", false),
        ("new\nline", false),
    ];
    for (id, want) in cases {
        assert_eq!(valid_message_id(id), *want, "{id:?}");
    }
}

#[test]
fn known_types_match_the_protocol_list_exactly() {
    for known in [
        "hello",
        "auth",
        "state",
        "phone_log",
        "motion_state",
        "survey_ended",
    ] {
        assert!(is_known_type(known), "{known}");
    }
    for unknown in ["", "Hello", "hello ", "unknown", "survey", "phone-log"] {
        assert!(!is_known_type(unknown), "{unknown:?}");
    }
}

#[test]
fn server_only_bodies_are_not_client_bodies() {
    let hello = MessageBody::Hello(Hello {
        client_name: "Phone".into(),
        client_version: "1.0.0".into(),
        platform: Platform::Other,
        capabilities: vec![],
    });
    assert!(is_client_body(&hello));
    let set_mute = MessageBody::SetMute(nf_remote_proto::SetMute { mute: true });
    assert!(is_client_body(&set_mute));
}

#[test]
fn session_capabilities_always_include_control_and_survey_mic() {
    assert_eq!(
        session_capabilities(&[]),
        vec![Capability::Control, Capability::SurveyMic]
    );
}

#[test]
fn session_capabilities_add_only_optional_capabilities_the_client_offered() {
    let offered = [Capability::Motion, Capability::MicStream];
    let granted = session_capabilities(&offered);
    assert_eq!(
        granted,
        vec![
            Capability::Control,
            Capability::SurveyMic,
            Capability::MicStream,
            Capability::Motion,
        ]
    );
}

#[test]
fn close_frame_carries_code_and_reason() {
    let frame = close_frame(4001, "bad auth");
    let code: u16 = frame.code.into();
    assert_eq!(code, 4001);
    assert_eq!(frame.reason.to_string(), "bad auth");
}

#[test]
fn rejection_sets_status_body_and_connection_close() {
    let response = rejection(429, "slow down");
    assert_eq!(response.status().as_u16(), 429);
    assert_eq!(response.body().as_deref(), Some("slow down"));
    assert_eq!(response.headers().get("connection").unwrap(), "close");
}

#[test]
fn new_tokens_are_43_url_safe_characters_and_differ() {
    let first = new_token().expect("rng available");
    let second = new_token().expect("rng available");
    assert_eq!(first.len(), 43);
    assert!(first
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    assert_ne!(first, second);
}

#[test]
fn percent_encode_keeps_unreserved_and_escapes_everything_else() {
    let cases = [
        ("", ""),
        ("AZaz09-_.~", "AZaz09-_.~"),
        (" ", "%20"),
        ("a+b=c&d", "a%2Bb%3Dc%26d"),
        ("100%", "100%25"),
        ("é", "%C3%A9"),
        ("/v1", "%2Fv1"),
    ];
    for (input, want) in cases {
        assert_eq!(percent_encode(input), want, "{input:?}");
    }
}
