use super::{
    invalid, known_capabilities, validate_hex_32, validate_message_id, validate_progress,
    validate_text, validate_token, AuthMethod, Capability, ErrorCode, Platform, ProtocolError,
    PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Client announces itself before authentication.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    /// User-visible phone name.
    pub client_name: String,
    /// Companion app version.
    pub client_version: String,
    /// Phone platform.
    pub platform: Platform,
    /// Capabilities the app can use.
    #[serde(deserialize_with = "known_capabilities")]
    pub capabilities: Vec<Capability>,
}

impl Hello {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_text("clientName", &self.client_name, 64)?;
        validate_text("clientVersion", &self.client_version, 32)?;
        Ok(())
    }
}

/// Server response to [`Hello`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloAck {
    /// Desktop/session name.
    pub server_name: String,
    /// Display name (kept separate for future multi-server use).
    pub desktop_name: String,
    /// Must equal [`PROTOCOL_VERSION`].
    pub protocol_version: u32,
    /// Auth methods the server accepts.
    pub auth_methods: Vec<AuthMethod>,
    /// Server capabilities.
    #[serde(deserialize_with = "known_capabilities")]
    pub capabilities: Vec<Capability>,
}

impl HelloAck {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.protocol_version));
        }
        validate_text("serverName", &self.server_name, 128)?;
        validate_text("desktopName", &self.desktop_name, 128)?;
        if !(1..=3).contains(&self.auth_methods.len()) {
            return Err(invalid("authMethods", "must have 1..=3 entries"));
        }
        Ok(())
    }
}

/// Client authentication after `hello_ack`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Auth {
    /// Which credential is being presented.
    pub method: AuthMethod,
    /// Pairing or session token for token methods.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Six digit code for `pairing_code`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Label shown on the desktop for a new pairing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
}

impl Auth {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        match self.method {
            AuthMethod::PairingCode => {
                let code = self
                    .code
                    .as_deref()
                    .ok_or_else(|| invalid("code", "is required for pairing_code"))?;
                if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(invalid("code", "must be exactly six digits"));
                }
            }
            AuthMethod::PairingToken | AuthMethod::SessionToken => {
                let token = self
                    .token
                    .as_deref()
                    .ok_or_else(|| invalid("token", "is required for token methods"))?;
                validate_token("token", token)?;
            }
        }
        if let Some(name) = &self.device_name {
            validate_text("deviceName", name, 64)?;
        }
        Ok(())
    }
}

/// Server response to a right pairing code: the promise of its nonce, sent
/// before it has seen the phone's (protocol §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCommitment {
    /// SHA-256 of a fixed text and the desktop nonce, lowercase hexadecimal.
    pub commitment: String,
}

impl PairingCommitment {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_hex_32("commitment", &self.commitment)
    }
}

/// `pairing_nonce`: the phone's 32 random bytes, sent only after it has the
/// commitment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingNonce {
    /// 32 random bytes, lowercase hexadecimal.
    pub nonce: String,
}

impl PairingNonce {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_hex_32("nonce", &self.nonce)
    }
}

/// `pairing_reveal`: the desktop's 32 random bytes, sent only after it has the
/// phone's. The phone checks them against the commitment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingReveal {
    /// 32 random bytes, lowercase hexadecimal.
    pub nonce: String,
}

impl PairingReveal {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_hex_32("nonce", &self.nonce)
    }
}

/// `pairing_confirm`. The person at the phone saw the same check number on the
/// computer. Empty payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingConfirm {}

/// Server response to [`Auth`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthOk {
    /// Short-lived resume token.
    pub session_token: String,
    /// Long-lived pairing token, present only on first pairing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pairing_token: Option<String>,
    /// Session-token lifetime in seconds.
    pub expires_in_sec: u32,
    /// Desktop identity.
    pub desktop: DesktopInfo,
    /// Effective capabilities for this session.
    #[serde(deserialize_with = "known_capabilities")]
    pub capabilities: Vec<Capability>,
    /// Room survey this phone was measuring, when the desktop can continue it.
    /// Additive: older phones ignore it and the desktop omits it when there is
    /// nothing to resume (protocol §8.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<SurveyResume>,
}

impl AuthOk {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_token("sessionToken", &self.session_token)?;
        if let Some(token) = &self.pairing_token {
            validate_token("pairingToken", token)?;
        }
        if let Some(resume) = &self.resume {
            resume.validate()?;
        }
        if !(60..=86_400).contains(&self.expires_in_sec) {
            return Err(invalid("expiresInSec", "must be 60..=86400"));
        }
        validate_text("desktop.name", &self.desktop.name, 128)?;
        validate_text("desktop.appVersion", &self.desktop.app_version, 32)?;
        Ok(())
    }
}

/// Resume hint inside [`AuthOk`]: the survey this phone was paired to, the
/// next position the desktop expects and the positions already stored, so the
/// phone can show where it continues and never record a restored point again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyResume {
    /// Survey id the phone measured.
    pub survey_id: String,
    /// 1-based position the desktop will ask for next.
    pub point_index: u32,
    /// Total positions in the survey.
    pub point_count: u32,
    /// Point ids already captured and stored on the desktop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captured_point_ids: Vec<String>,
    /// Whether the desktop has the survey loaded, so `survey_join` succeeds now.
    #[serde(default)]
    pub active: bool,
}

impl SurveyResume {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_progress(self.point_index, self.point_count)?;
        if self.captured_point_ids.len() > self.point_count as usize {
            return Err(invalid(
                "resume.capturedPointIds",
                "must not exceed pointCount",
            ));
        }
        for id in &self.captured_point_ids {
            validate_message_id(id)?;
        }
        Ok(())
    }
}

/// Desktop identity shown in the companion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopInfo {
    /// Desktop name.
    pub name: String,
    /// Desktop app version.
    pub app_version: String,
}

/// Positive acknowledgement of a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ack {
    /// `id` of the request being acknowledged.
    pub reply_to: String,
    /// Request type, for logs and assertions.
    pub request_type: String,
    /// Always true; failures use `error`.
    pub ok: bool,
}

impl Ack {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.reply_to)?;
        validate_text("requestType", &self.request_type, 64)?;
        if !self.ok {
            return Err(invalid(
                "ok",
                "must be true; failures use the error message",
            ));
        }
        Ok(())
    }
}

/// Error response. Safe to show on the phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    /// Stable machine code.
    pub code: ErrorCode,
    /// Human-readable, secret-free message.
    pub message: String,
    /// Whether an immediate retry may succeed.
    pub retryable: bool,
    /// Request id when this error answers a request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// Machine-readable context; never secrets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl ErrorPayload {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_text("message", &self.message, 300)?;
        if let Some(reply_to) = &self.reply_to {
            validate_message_id(reply_to)?;
        }
        if self
            .details
            .as_ref()
            .is_some_and(|value| !value.is_object())
        {
            return Err(invalid("details", "must be an object"));
        }
        Ok(())
    }
}
