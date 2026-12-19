//! Capture message contract: every field limit is rejected with its field name.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

use nf_remote_proto::{
    CaptureReady, CaptureRequest, CaptureUpload, Message, MessageBody, SampleEncoding,
};

const SHA_OF_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn request() -> CaptureRequest {
    CaptureRequest {
        survey_id: "srv_1".into(),
        point_id: "pt_1".into(),
        duration_ms: 3_000,
        sample_rate_hz: 48_000,
        channels: 1,
        encoding: SampleEncoding::F32le,
        max_chunk_bytes: 65_536,
        output_route: None,
    }
}

fn upload() -> CaptureUpload {
    CaptureUpload {
        survey_id: "srv_1".into(),
        point_id: "pt_1".into(),
        sequence: 0,
        sample_count: 1_024,
        pcm_base64: "AAAA".into(),
        sha256: SHA_OF_EMPTY.into(),
        final_chunk: true,
        captured_at_ms: Some(0),
    }
}

fn ready() -> CaptureReady {
    CaptureReady {
        survey_id: "srv_1".into(),
        point_id: "pt_1".into(),
        captured_at_ms: None,
    }
}

/// Serialize as the server does; returns the validation error text, if any.
fn rejection(body: MessageBody) -> Option<String> {
    Message::new("c-1", body)
        .to_json()
        .err()
        .map(|error| error.to_string())
}

#[test]
fn valid_capture_bodies_serialize() {
    assert!(rejection(MessageBody::CaptureRequest(request())).is_none());
    assert!(rejection(MessageBody::CaptureUpload(upload())).is_none());
    assert!(rejection(MessageBody::CaptureReady(ready())).is_none());
}

#[test]
fn capture_request_limits_are_enforced_per_field() {
    let cases: Vec<(&str, CaptureRequest)> = vec![
        (
            "id",
            CaptureRequest {
                survey_id: String::new(),
                ..request()
            },
        ),
        (
            "id",
            CaptureRequest {
                point_id: "bad id".into(),
                ..request()
            },
        ),
        (
            "outputRoute",
            CaptureRequest {
                output_route: Some(vec![]),
                ..request()
            },
        ),
        (
            "outputRoute",
            CaptureRequest {
                output_route: Some(vec![1024]),
                ..request()
            },
        ),
        (
            "outputRoute",
            CaptureRequest {
                output_route: Some(vec![0; 1025]),
                ..request()
            },
        ),
        (
            "durationMs",
            CaptureRequest {
                duration_ms: 999,
                ..request()
            },
        ),
        (
            "durationMs",
            CaptureRequest {
                duration_ms: 30_001,
                ..request()
            },
        ),
        (
            "sampleRateHz",
            CaptureRequest {
                sample_rate_hz: 44_100,
                ..request()
            },
        ),
        (
            "channels",
            CaptureRequest {
                channels: 2,
                ..request()
            },
        ),
        (
            "maxChunkBytes",
            CaptureRequest {
                max_chunk_bytes: 4_095,
                ..request()
            },
        ),
        (
            "maxChunkBytes",
            CaptureRequest {
                max_chunk_bytes: 131_073,
                ..request()
            },
        ),
    ];
    for (field, bad) in cases {
        let text = rejection(MessageBody::CaptureRequest(bad.clone()))
            .unwrap_or_else(|| panic!("accepted {bad:?}"));
        assert!(text.contains(field), "{field}: {text}");
    }
}

#[test]
fn capture_request_accepts_the_boundary_values() {
    let edges = [
        CaptureRequest {
            duration_ms: 1_000,
            ..request()
        },
        CaptureRequest {
            duration_ms: 30_000,
            ..request()
        },
        CaptureRequest {
            max_chunk_bytes: 4_096,
            ..request()
        },
        CaptureRequest {
            max_chunk_bytes: 131_072,
            ..request()
        },
        CaptureRequest {
            output_route: Some(vec![0, 1023]),
            ..request()
        },
    ];
    for edge in edges {
        assert!(
            rejection(MessageBody::CaptureRequest(edge.clone())).is_none(),
            "{edge:?}"
        );
    }
}

#[test]
fn capture_ready_rejects_negative_capture_time() {
    let bad = CaptureReady {
        captured_at_ms: Some(-1),
        ..ready()
    };
    let text = rejection(MessageBody::CaptureReady(bad)).expect("rejected");
    assert!(text.contains("capturedAtMs"), "{text}");
    let zero = CaptureReady {
        captured_at_ms: Some(0),
        ..ready()
    };
    assert!(rejection(MessageBody::CaptureReady(zero)).is_none());
}

#[test]
fn capture_upload_limits_are_enforced_per_field() {
    let cases: Vec<(&str, CaptureUpload)> = vec![
        (
            "sampleCount",
            CaptureUpload {
                sample_count: 0,
                ..upload()
            },
        ),
        (
            "sampleCount",
            CaptureUpload {
                sample_count: 32_769,
                ..upload()
            },
        ),
        (
            "pcmBase64",
            CaptureUpload {
                pcm_base64: String::new(),
                ..upload()
            },
        ),
        (
            "pcmBase64",
            CaptureUpload {
                pcm_base64: "A".repeat(200_001),
                ..upload()
            },
        ),
        (
            "sha256",
            CaptureUpload {
                sha256: SHA_OF_EMPTY.to_uppercase(),
                ..upload()
            },
        ),
        (
            "sha256",
            CaptureUpload {
                sha256: "abc".into(),
                ..upload()
            },
        ),
        (
            "capturedAtMs",
            CaptureUpload {
                captured_at_ms: Some(-5),
                ..upload()
            },
        ),
    ];
    for (field, bad) in cases {
        let text = rejection(MessageBody::CaptureUpload(bad.clone()))
            .unwrap_or_else(|| panic!("accepted {bad:?}"));
        assert!(text.contains(field), "{field}: {text}");
    }
}

#[test]
fn capture_upload_accepts_the_boundary_values() {
    let edges = [
        CaptureUpload {
            sample_count: 1,
            ..upload()
        },
        CaptureUpload {
            sample_count: 32_768,
            ..upload()
        },
        CaptureUpload {
            pcm_base64: "A".repeat(200_000),
            ..upload()
        },
    ];
    for edge in edges {
        assert!(
            rejection(MessageBody::CaptureUpload(edge.clone())).is_none(),
            "{edge:?}"
        );
    }
}

#[test]
fn capture_messages_parse_back_from_their_own_json() {
    let original = Message::new("c-9", MessageBody::CaptureUpload(upload()));
    let text = original.to_json().unwrap();
    let parsed = Message::parse_json(&text).unwrap();
    assert_eq!(parsed.body, original.body);
    assert!(text.contains("\"final\":true"), "final is the wire name");
}
