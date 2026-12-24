use base64::Engine as _;
use nf_remote_proto::{Capability, MessageBody};
use tokio_tungstenite::tungstenite::handshake::server::ErrorResponse;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

pub(crate) fn is_client_body(body: &MessageBody) -> bool {
    matches!(
        body,
        MessageBody::Hello(_)
            | MessageBody::Auth(_)
            | MessageBody::PairingNonce(_)
            | MessageBody::PairingConfirm(_)
            | MessageBody::SetVolume(_)
            | MessageBody::SetMute(_)
            | MessageBody::SetNeutrafi(_)
            | MessageBody::BypassHold(_)
            | MessageBody::BypassRelease(_)
            | MessageBody::ForgetDevice(_)
            | MessageBody::SwitchProfile(_)
            | MessageBody::SwitchOutput(_)
            | MessageBody::SurveyJoin(_)
            | MessageBody::SurveyLeave(_)
            | MessageBody::CaptureReady(_)
            | MessageBody::CaptureUpload(_)
            | MessageBody::MicStreamStop(_)
            | MessageBody::MotionState(_)
            | MessageBody::RemoteAction(_)
            | MessageBody::PhoneLog(_)
    )
}

/// Effective capabilities: control and survey_mic as before v1.3, plus each
/// v1.3 capability the phone offered in `hello`.
pub(crate) fn session_capabilities(client: &[Capability]) -> Vec<Capability> {
    let mut capabilities = vec![Capability::Control, Capability::SurveyMic];
    for optional in [
        Capability::RemoteActions,
        Capability::MicStream,
        Capability::Motion,
        Capability::SwitchOutput,
        Capability::PhoneLog,
    ] {
        if client.contains(&optional) {
            capabilities.push(optional);
        }
    }
    capabilities
}

pub(crate) fn is_known_type(value: &str) -> bool {
    matches!(
        value,
        "hello"
            | "hello_ack"
            | "auth"
            | "pairing_commitment"
            | "pairing_nonce"
            | "pairing_reveal"
            | "pairing_confirm"
            | "auth_ok"
            | "ack"
            | "error"
            | "state"
            | "set_volume"
            | "set_mute"
            | "set_neutrafi"
            | "bypass_hold"
            | "bypass_release"
            | "forget_device"
            | "switch_profile"
            | "switch_output"
            | "survey_join"
            | "survey_leave"
            | "position_guidance"
            | "capture_request"
            | "capture_ready"
            | "capture_upload"
            | "capture_result"
            | "survey_ended"
            | "remote_view"
            | "remote_action"
            | "mic_stream_request"
            | "mic_stream_stop"
            | "position_update"
            | "motion_state"
            | "phone_log"
    )
}

pub(crate) fn valid_message_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

pub(crate) fn close_frame(code: u16, reason: &str) -> CloseFrame {
    CloseFrame {
        code: CloseCode::from(code),
        reason: reason.to_string().into(),
    }
}

pub(crate) fn rejection(status: u16, body: &str) -> ErrorResponse {
    let mut response = tokio_tungstenite::tungstenite::http::Response::builder()
        .status(status)
        .body(Some(body.to_string()))
        .unwrap_or_else(|_| {
            tokio_tungstenite::tungstenite::http::Response::new(Some(body.to_string()))
        });
    response.headers_mut().insert(
        "connection",
        tokio_tungstenite::tungstenite::http::HeaderValue::from_static("close"),
    );
    response
}

pub(crate) fn new_token() -> Option<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) fn percent_encode(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(byte as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(output, "%{byte:02X}");
            }
        }
    }
    output
}

#[cfg(test)]
mod tests;
