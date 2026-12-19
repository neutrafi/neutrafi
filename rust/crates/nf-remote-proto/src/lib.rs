//! # Neutrafi Remote Protocol v1 — wire types
//!
//! Pure Serde types for the local-network protocol documented in
//! [`docs/protocol/LOCAL_PROTOCOL.md`](../../../../docs/protocol/LOCAL_PROTOCOL.md).
//! This crate deliberately performs **no networking**, TLS, discovery or
//! audio work. It is a shared DTO layer: the AGPL-3.0 desktop may use it, and
//! the MIT/Apache-2.0 mobile companion can mirror the same JSON contract.
//!
//! ## Licence
//!
//! `MIT OR Apache-2.0`. It is a separate protocol description, not AGPL DSP
//! code; the desktop remains AGPL-3.0.
//!
//! ## Envelope
//!
//! One JSON object per WebSocket text frame:
//!
//! ```json
//! {
//!   "protocol": "neutrafi.remote",
//!   "version": 1,
//!   "id": "c-010",
//!   "type": "set_volume",
//!   "payload": { "volume": 72.5 }
//! }
//! ```
//!
//! Build and parse with [`Message::new`], [`Message::parse_json`] and
//! [`Message::to_json`]. Parsing validates the protocol name, the wire version
//! and the value ranges that are part of the v1 contract. Unknown object
//! fields are ignored by Serde so a newer desktop can add optional fields.
//!
//! ```no_run
//! use nf_remote_proto::{Message, MessageBody, SetVolume};
//!
//! let message = Message::new("c-010", MessageBody::SetVolume(SetVolume { volume: 72.5 }));
//! let json = message.to_json().unwrap();
//! let parsed = Message::parse_json(&json).unwrap();
//! assert_eq!(parsed.body.type_name(), "set_volume");
//! ```
//!
//! ## State model
//!
//! [`State`] is the authoritative snapshot. `bypassed` and
//! `correction_enabled` are independent: a momentary bypass never turns the
//! Correction switch off. See the protocol §9.
//!
//! ## Survey capture
//!
//! [`CaptureRequest`] asks for 48 kHz mono `f32le`; [`CaptureUpload`] carries
//! base64 PCM chunks with a sequence number and SHA-256 of the decoded bytes.
//! The binary-frame alternative is reserved and not part of v1; see the
//! protocol §8.3.

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod v1_3;

pub use v1_3::{
    LocateBand, MicFrame, MicStreamRequest, MicStreamStop, MotionState, PositionUpdate,
    RemoteAction, RemoteActionId, RemoteView, RemoteViewId, StreamPurpose, Tracking,
    MAX_MIC_FRAME_SAMPLES, MAX_MIC_STREAM_SECONDS, MAX_REMOTE_ACTIONS, MIC_FRAME_HEADER_LEN,
    MIC_FRAME_MAGIC, MIC_STREAM_SAMPLE_RATE_HZ, MIN_MIC_FRAME_SAMPLES,
};

/// Value of the `protocol` envelope field.
pub const PROTOCOL_NAME: &str = "neutrafi.remote";
/// Current wire schema version.
pub const PROTOCOL_VERSION: u32 = 1;
/// Largest number of entries in an optional `state.outputs` list.
pub const MAX_STATE_OUTPUTS: usize = 32;
/// Mandatory capture sample rate in v1.
pub const CAPTURE_SAMPLE_RATE_HZ: u32 = 48_000;
/// Mandatory capture channel count in v1.
pub const CAPTURE_CHANNELS: u16 = 1;
/// Largest capture chunk the desktop may ask for.
pub const MAX_CAPTURE_CHUNK_BYTES: u32 = 131_072;
/// Maximum sample count in one 128 KiB mono f32 chunk.
pub const MAX_CAPTURE_CHUNK_SAMPLES: u32 = 32_768;
/// Largest `phone_log` text, in UTF-8 bytes (v1.6). Below the 256 KiB frame
/// limit even when every byte needs a JSON escape.
pub const MAX_PHONE_LOG_TEXT_BYTES: usize = 131_072;

/// One NFRP message. The `body` supplies the `type` and `payload` fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// Always [`PROTOCOL_NAME`]. Validated by [`Message::parse_json`].
    pub protocol: String,
    /// Wire version, [`PROTOCOL_VERSION`].
    pub version: u32,
    /// Sender-scoped opaque message id.
    pub id: String,
    /// Typed `type` + `payload` part of the envelope.
    #[serde(flatten)]
    pub body: MessageBody,
}

/// The `type`/`payload` union. Serialized with an adjacently tagged shape:
/// `{"type": "set_volume", "payload": {"volume": 72.5}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum MessageBody {
    Hello(Hello),
    HelloAck(HelloAck),
    Auth(Auth),
    AuthOk(AuthOk),
    Ack(Ack),
    Error(ErrorPayload),
    State(State),
    SetVolume(SetVolume),
    SetMute(SetMute),
    SetCorrection(SetCorrection),
    BypassHold(BypassHold),
    BypassRelease(BypassRelease),
    ForgetDevice(ForgetDevice),
    SwitchProfile(SwitchProfile),
    SwitchOutput(SwitchOutput),
    SurveyJoin(SurveyJoin),
    SurveyLeave(SurveyLeave),
    PositionGuidance(PositionGuidance),
    CaptureRequest(CaptureRequest),
    CaptureReady(CaptureReady),
    CaptureUpload(CaptureUpload),
    CaptureResult(CaptureResult),
    SurveyEnded(SurveyEnded),
    RemoteView(RemoteView),
    RemoteAction(RemoteAction),
    MicStreamRequest(MicStreamRequest),
    MicStreamStop(MicStreamStop),
    PositionUpdate(PositionUpdate),
    MotionState(MotionState),
    PhoneLog(PhoneLog),
}

impl MessageBody {
    /// Stable wire name of this message type.
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Hello(_) => "hello",
            Self::HelloAck(_) => "hello_ack",
            Self::Auth(_) => "auth",
            Self::AuthOk(_) => "auth_ok",
            Self::Ack(_) => "ack",
            Self::Error(_) => "error",
            Self::State(_) => "state",
            Self::SetVolume(_) => "set_volume",
            Self::SetMute(_) => "set_mute",
            Self::SetCorrection(_) => "set_correction",
            Self::BypassHold(_) => "bypass_hold",
            Self::BypassRelease(_) => "bypass_release",
            Self::ForgetDevice(_) => "forget_device",
            Self::SwitchProfile(_) => "switch_profile",
            Self::SwitchOutput(_) => "switch_output",
            Self::SurveyJoin(_) => "survey_join",
            Self::SurveyLeave(_) => "survey_leave",
            Self::PositionGuidance(_) => "position_guidance",
            Self::CaptureRequest(_) => "capture_request",
            Self::CaptureReady(_) => "capture_ready",
            Self::CaptureUpload(_) => "capture_upload",
            Self::CaptureResult(_) => "capture_result",
            Self::SurveyEnded(_) => "survey_ended",
            Self::RemoteView(_) => "remote_view",
            Self::RemoteAction(_) => "remote_action",
            Self::MicStreamRequest(_) => "mic_stream_request",
            Self::MicStreamStop(_) => "mic_stream_stop",
            Self::PositionUpdate(_) => "position_update",
            Self::MotionState(_) => "motion_state",
            Self::PhoneLog(_) => "phone_log",
        }
    }
}

impl Message {
    /// Build a message with the current protocol name and version.
    pub fn new(id: impl Into<String>, body: MessageBody) -> Self {
        Self {
            protocol: PROTOCOL_NAME.to_owned(),
            version: PROTOCOL_VERSION,
            id: id.into(),
            body,
        }
    }

    /// Parse and validate one JSON message.
    pub fn parse_json(input: &str) -> Result<Self, ProtocolError> {
        let message: Self = serde_json::from_str(input)?;
        message.validate()?;
        Ok(message)
    }

    /// Serialize one compact JSON message.
    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    /// Serialize one pretty JSON message (for fixtures and diagnostics).
    pub fn to_json_pretty(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Check the protocol, version and v1 value ranges.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.protocol != PROTOCOL_NAME {
            return Err(ProtocolError::InvalidProtocol(self.protocol.clone()));
        }
        if self.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.version));
        }
        validate_message_id(&self.id)?;
        match &self.body {
            MessageBody::Hello(hello) => hello.validate(),
            MessageBody::HelloAck(ack) => ack.validate(),
            MessageBody::Auth(auth) => auth.validate(),
            MessageBody::AuthOk(ack) => ack.validate(),
            MessageBody::Ack(ack) => ack.validate(),
            MessageBody::Error(error) => error.validate(),
            MessageBody::State(state) => state.validate(),
            MessageBody::SetVolume(command) => command.validate(),
            MessageBody::SetMute(_) => Ok(()),
            MessageBody::SetCorrection(_) => Ok(()),
            MessageBody::BypassHold(_) | MessageBody::BypassRelease(_) => Ok(()),
            MessageBody::ForgetDevice(_) => Ok(()),
            MessageBody::SwitchProfile(command) => command.validate(),
            MessageBody::SwitchOutput(command) => command.validate(),
            MessageBody::SurveyJoin(join) => join.validate(),
            MessageBody::SurveyLeave(_) => Ok(()),
            MessageBody::PositionGuidance(guidance) => guidance.validate(),
            MessageBody::CaptureRequest(request) => request.validate(),
            MessageBody::CaptureReady(ready) => ready.validate(),
            MessageBody::CaptureUpload(upload) => upload.validate(),
            MessageBody::CaptureResult(result) => result.validate(),
            MessageBody::SurveyEnded(ended) => ended.validate(),
            MessageBody::RemoteView(view) => view.validate(),
            MessageBody::RemoteAction(action) => action.validate(),
            MessageBody::MicStreamRequest(request) => request.validate(),
            MessageBody::MicStreamStop(stop) => stop.validate(),
            MessageBody::PositionUpdate(update) => update.validate(),
            MessageBody::MotionState(motion) => motion.validate(),
            MessageBody::PhoneLog(log) => log.validate(),
        }
    }
}

/// Parse/serialization or contract violation.
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    /// The JSON did not match the v1 envelope or payload shape.
    #[error("invalid NFRP JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// `protocol` was not `neutrafi.remote`.
    #[error("unsupported protocol name: {0}")]
    InvalidProtocol(String),
    /// A different wire major was presented.
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u32),
    /// A field violated the v1 contract.
    #[error("invalid NFRP field: {0}")]
    Invalid(String),
}

pub(crate) fn invalid(field: &str, reason: &str) -> ProtocolError {
    ProtocolError::Invalid(format!("{field} {reason}"))
}

pub(crate) fn validate_message_id(id: &str) -> Result<(), ProtocolError> {
    if id.is_empty() || id.len() > 64 {
        return Err(invalid("id", "must be 1..=64 characters"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
    {
        return Err(invalid("id", "must use A-Z, a-z, 0-9, _ . : -"));
    }
    Ok(())
}

fn validate_token(field: &str, token: &str) -> Result<(), ProtocolError> {
    if !(16..=512).contains(&token.len()) {
        return Err(invalid(field, "must be 16..=512 characters"));
    }
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(invalid(field, "must be base64url without padding"));
    }
    Ok(())
}

fn validate_sha256(value: &str) -> Result<(), ProtocolError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(invalid(
            "sha256",
            "must be 64 lowercase hexadecimal characters",
        ));
    }
    Ok(())
}

pub(crate) fn validate_finite(
    field: &str,
    value: f64,
    min: f64,
    max: f64,
) -> Result<(), ProtocolError> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(invalid(
            field,
            &format!("must be a finite number in {min}..={max}"),
        ));
    }
    Ok(())
}

fn validate_point(id: &str, label: &str, x_m: f64, y_m: f64) -> Result<(), ProtocolError> {
    validate_message_id(id)?;
    if label.is_empty() || label.len() > 8 {
        return Err(invalid("label", "must be 1..=8 characters"));
    }
    validate_finite("xM", x_m, 0.0, 1000.0)?;
    validate_finite("yM", y_m, 0.0, 1000.0)
}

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
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.client_name.is_empty() || self.client_name.len() > 64 {
            return Err(invalid("clientName", "must be 1..=64 characters"));
        }
        if self.client_version.is_empty() || self.client_version.len() > 32 {
            return Err(invalid("clientVersion", "must be 1..=32 characters"));
        }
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
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.protocol_version));
        }
        if self.server_name.is_empty() || self.server_name.len() > 128 {
            return Err(invalid("serverName", "must be 1..=128 characters"));
        }
        if self.desktop_name.is_empty() || self.desktop_name.len() > 128 {
            return Err(invalid("desktopName", "must be 1..=128 characters"));
        }
        if self.auth_methods.is_empty() {
            return Err(invalid("authMethods", "must not be empty"));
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
    fn validate(&self) -> Result<(), ProtocolError> {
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
        Ok(())
    }
}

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
    fn validate(&self) -> Result<(), ProtocolError> {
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
        if self.desktop.name.is_empty() || self.desktop.name.len() > 128 {
            return Err(invalid("desktop.name", "must be 1..=128 characters"));
        }
        if self.desktop.app_version.is_empty() || self.desktop.app_version.len() > 32 {
            return Err(invalid("desktop.appVersion", "must be 1..=32 characters"));
        }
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
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        if self.point_count == 0 || self.point_count > 64 {
            return Err(invalid("resume.pointCount", "must be 1..=64"));
        }
        if self.point_index == 0 || self.point_index > self.point_count {
            return Err(invalid(
                "resume.pointIndex",
                "must be within 1..=pointCount",
            ));
        }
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
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.reply_to)?;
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
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.message.is_empty() || self.message.len() > 300 {
            return Err(invalid("message", "must be 1..=300 characters"));
        }
        if let Some(reply_to) = &self.reply_to {
            validate_message_id(reply_to)?;
        }
        Ok(())
    }
}

/// Authoritative desktop snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// Monotonic snapshot sequence number.
    pub seq: u64,
    /// Master volume, 0–100.
    pub volume: f64,
    /// Master mute.
    pub mute: bool,
    /// User's Correction switch.
    pub correction_enabled: bool,
    /// True only while a hold-to-bypass is active.
    pub bypassed: bool,
    /// Active profile id, when one is active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_profile_id: Option<String>,
    /// Profiles available on the desktop.
    pub profiles: Vec<ProfileSummary>,
    /// Current output, or absent when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<OutputInfo>,
    /// Switchable outputs in the desktop Outputs page order, when the desktop
    /// reports them (v1.5). Absent on older desktops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<OutputInfo>>,
    /// Safety headroom in dB; negative means the limiter is engaged.
    pub headroom_db: f64,
    /// Active survey status, when joined.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub survey: Option<SurveyStatus>,
    /// RFC 3339 desktop timestamp, for display only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

impl State {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_finite("volume", self.volume, 0.0, 100.0)?;
        validate_finite("headroomDb", self.headroom_db, -24.0, 24.0)?;
        if let Some(id) = &self.active_profile_id {
            validate_message_id(id)?;
        }
        for profile in &self.profiles {
            profile.validate()?;
        }
        if let Some(output) = &self.output {
            output.validate()?;
        }
        if let Some(outputs) = &self.outputs {
            if outputs.len() > MAX_STATE_OUTPUTS {
                return Err(invalid(
                    "outputs",
                    &format!("must have at most {MAX_STATE_OUTPUTS} entries"),
                ));
            }
            for output in outputs {
                output.validate()?;
            }
        }
        if let Some(survey) = &self.survey {
            survey.validate()?;
        }
        Ok(())
    }
}

/// Compact profile entry in [`State`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSummary {
    /// Stable profile id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Correction kind.
    pub kind: ProfileKind,
    /// Whether the profile's correction is currently enabled.
    pub correction_enabled: bool,
}

impl ProfileSummary {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.id)?;
        if self.name.is_empty() || self.name.len() > 80 {
            return Err(invalid("profiles.name", "must be 1..=80 characters"));
        }
        Ok(())
    }
}

/// Current output device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    /// Stable device id.
    pub device_id: String,
    /// Display name.
    pub name: String,
    /// Sample rate.
    pub sample_rate_hz: u32,
    /// Channel count.
    pub channels: u16,
}

impl OutputInfo {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.device_id.is_empty() || self.device_id.len() > 256 {
            return Err(invalid("output.deviceId", "must be 1..=256 characters"));
        }
        if self.name.is_empty() || self.name.len() > 128 {
            return Err(invalid("output.name", "must be 1..=128 characters"));
        }
        if !(8_000..=384_000).contains(&self.sample_rate_hz) {
            return Err(invalid("output.sampleRateHz", "must be 8000..=384000"));
        }
        if !(1..=32).contains(&self.channels) {
            return Err(invalid("output.channels", "must be 1..=32"));
        }
        Ok(())
    }
}

/// Survey status inside [`State`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyStatus {
    /// Survey id.
    pub survey_id: String,
    /// 1-based current point number.
    pub point_index: u32,
    /// Total points.
    pub point_count: u32,
    /// This phone's role.
    pub role: SurveyRole,
}

impl SurveyStatus {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        if self.point_count == 0 || self.point_index == 0 || self.point_index > self.point_count {
            return Err(invalid("pointIndex", "must be within 1..=pointCount"));
        }
        Ok(())
    }
}

/// `set_volume`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetVolume {
    /// 0–100, linear.
    pub volume: f64,
}

impl SetVolume {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_finite("volume", self.volume, 0.0, 100.0)
    }
}

/// `set_mute`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetMute {
    /// Desired mute state.
    pub mute: bool,
}

/// `set_correction`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCorrection {
    /// Desired Correction switch state.
    pub enabled: bool,
}

/// `bypass_hold`. Empty payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BypassHold {}

/// `bypass_release`. Empty payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BypassRelease {}

/// `forget_device`. Empty payload. The phone asks the desktop to remove this
/// paired phone; additive in wire v1. An older desktop answers
/// `unknown_message`, and the phone still clears its local pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgetDevice {}

/// `switch_profile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchProfile {
    /// Existing profile id.
    pub profile_id: String,
}

impl SwitchProfile {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.profile_id)
    }
}

/// `switch_output`. The desktop switches its default output on the same path
/// as choosing one in its Outputs page; additive in wire v1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchOutput {
    /// Device id from `state.outputs`.
    pub device_id: String,
}

impl SwitchOutput {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.device_id.is_empty() || self.device_id.len() > 256 {
            return Err(invalid("deviceId", "must be 1..=256 characters"));
        }
        Ok(())
    }
}

/// `phone_log` (v1.6). The phone's event log, already redacted on the phone.
/// The desktop redacts it again and keeps it next to its own app log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLog {
    /// Log text, one event per line, newest last.
    pub text: String,
}

impl PhoneLog {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.text.is_empty() || self.text.len() > MAX_PHONE_LOG_TEXT_BYTES {
            return Err(invalid("text", "must be 1..=131072 bytes"));
        }
        Ok(())
    }
}

/// `survey_join`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyJoin {
    /// Optional when the desktop has exactly one active survey.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub survey_id: Option<String>,
    /// Only `phone_mic` in v1.
    pub role: SurveyRole,
}

impl SurveyJoin {
    fn validate(&self) -> Result<(), ProtocolError> {
        if let Some(id) = &self.survey_id {
            validate_message_id(id)?;
        }
        Ok(())
    }
}

/// `survey_leave`. Empty payload. The phone leaves whichever survey it joined;
/// additive in wire v1. An older desktop answers `unknown_message`, and the
/// desktop learns of the leave when the connection closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyLeave {}

/// Server position guidance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionGuidance {
    /// Survey id.
    pub survey_id: String,
    /// 1-based current point.
    pub point_index: u32,
    /// Total points.
    pub point_count: u32,
    /// Point the phone should move to or capture.
    pub next_point: MapPoint,
    /// Top-down room map.
    pub map: SurveyMap,
    /// Current uncertainty.
    pub uncertainty: Uncertainty,
    /// Imperative movement instruction.
    pub guidance: Guidance,
    /// Live level, when the desktop already has a stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<LevelReading>,
}

impl PositionGuidance {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        if self.point_count == 0 || self.point_index == 0 || self.point_index > self.point_count {
            return Err(invalid("pointIndex", "must be within 1..=pointCount"));
        }
        self.next_point.validate()?;
        self.map.validate()?;
        validate_finite("uncertainty.radiusM", self.uncertainty.radius_m, 0.0, 10.0)?;
        if let Some(improved) = self.uncertainty.improved_pct {
            validate_finite("uncertainty.improvedPct", improved, -100.0, 100.0)?;
        }
        if self.guidance.text.is_empty() || self.guidance.text.len() > 160 {
            return Err(invalid("guidance.text", "must be 1..=160 characters"));
        }
        if let Some(deg) = self.guidance.direction_deg {
            validate_finite("guidance.directionDeg", deg, 0.0, 360.0)?;
        }
        if let Some(m) = self.guidance.distance_m {
            validate_finite("guidance.distanceM", m, 0.0, 100.0)?;
        }
        if let Some(level) = &self.level {
            validate_finite("level.dbfs", level.dbfs, -160.0, 12.0)?;
            validate_finite("level.snrDb", level.snr_db, 0.0, 120.0)?;
        }
        Ok(())
    }
}

/// Top-down room plan in metres (+x right, +y down).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyMap {
    /// Room width.
    pub width_m: f64,
    /// Room height.
    pub height_m: f64,
    /// Speaker markers.
    pub speakers: Vec<MapSpeaker>,
    /// Listening seat.
    pub seat: MapSeat,
    /// Captured/pending/current points.
    pub points: Vec<MapPoint>,
}

impl SurveyMap {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_finite("map.widthM", self.width_m, 0.1, 1000.0)?;
        validate_finite("map.heightM", self.height_m, 0.1, 1000.0)?;
        if self.speakers.len() > 64 || self.points.len() > 64 {
            return Err(invalid("map", "has more than 64 markers"));
        }
        for speaker in &self.speakers {
            speaker.validate()?;
        }
        validate_finite("map.seat.xM", self.seat.x_m, 0.0, 1000.0)?;
        validate_finite("map.seat.yM", self.seat.y_m, 0.0, 1000.0)?;
        for point in &self.points {
            point.validate()?;
        }
        Ok(())
    }
}

/// Speaker marker on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapSpeaker {
    /// Stable id.
    pub id: String,
    /// Short label (`L`, `R`, …).
    pub label: String,
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
}

impl MapSpeaker {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_point(&self.id, &self.label, self.x_m, self.y_m)
    }
}

/// Listening-seat marker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapSeat {
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
}

/// Survey point marker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapPoint {
    /// Stable point id.
    pub id: String,
    /// Short label.
    pub label: String,
    /// X position in metres.
    pub x_m: f64,
    /// Y position in metres.
    pub y_m: f64,
    /// Capture state.
    pub status: PointStatus,
    /// Position uncertainty radius, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncertainty_radius_m: Option<f64>,
}

impl MapPoint {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_point(&self.id, &self.label, self.x_m, self.y_m)?;
        if let Some(radius) = self.uncertainty_radius_m {
            validate_finite("uncertaintyRadiusM", radius, 0.0, 10.0)?;
        }
        Ok(())
    }
}

/// Uncertainty value in metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Uncertainty {
    /// Radius in metres.
    pub radius_m: f64,
    /// Improvement from the previous capture, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub improved_pct: Option<f64>,
}

/// Movement instruction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Guidance {
    /// What the user should do.
    pub action: GuidanceAction,
    /// Clockwise angle from map north, when moving.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction_deg: Option<f64>,
    /// Distance in metres, when moving.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    /// Imperative copy.
    pub text: String,
}

/// Live level reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelReading {
    /// Input level in dBFS.
    pub dbfs: f64,
    /// Signal-to-noise estimate in dB.
    pub snr_db: f64,
    /// Whether the input clips.
    pub clipping: bool,
}

/// `capture_request`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRequest {
    /// Survey id.
    pub survey_id: String,
    /// Point to capture.
    pub point_id: String,
    /// Capture duration.
    pub duration_ms: u32,
    /// Fixed 48 000 in v1.
    pub sample_rate_hz: u32,
    /// Fixed 1 in v1.
    pub channels: u16,
    /// Fixed `f32le` in v1.
    pub encoding: SampleEncoding,
    /// Per-chunk decoded byte cap.
    pub max_chunk_bytes: u32,
    /// Zero-based desktop output channels carrying the sweep; absent means channel 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_route: Option<Vec<u16>>,
}

impl CaptureRequest {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if let Some(route) = &self.output_route {
            if route.is_empty()
                || route.len() > 1024
                || route.iter().any(|&channel| channel >= 1024)
            {
                return Err(invalid(
                    "outputRoute",
                    "must contain 1..=1024 output channels in 0..=1023",
                ));
            }
        }
        if !(1_000..=30_000).contains(&self.duration_ms) {
            return Err(invalid("durationMs", "must be 1000..=30000"));
        }
        if self.sample_rate_hz != CAPTURE_SAMPLE_RATE_HZ {
            return Err(invalid("sampleRateHz", "must be 48000 in v1"));
        }
        if self.channels != CAPTURE_CHANNELS {
            return Err(invalid("channels", "must be 1 in v1"));
        }
        if !(4_096..=MAX_CAPTURE_CHUNK_BYTES).contains(&self.max_chunk_bytes) {
            return Err(invalid("maxChunkBytes", "must be 4096..=131072"));
        }
        Ok(())
    }
}

/// `capture_ready`: the phone has started recording and the desktop may play
/// the sweep. Additive in wire v1; old clients never send it, and servers that
/// do not know it answer `unknown_message` without breaking the capture flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureReady {
    /// Survey id.
    pub survey_id: String,
    /// Point id from `capture_request`.
    pub point_id: String,
    /// Phone clock timestamp, display/diagnostics only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_at_ms: Option<i64>,
}

impl CaptureReady {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if let Some(ms) = self.captured_at_ms {
            if ms < 0 {
                return Err(invalid("capturedAtMs", "must be non-negative"));
            }
        }
        Ok(())
    }
}

/// `capture_upload` chunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureUpload {
    /// Survey id.
    pub survey_id: String,
    /// Point id.
    pub point_id: String,
    /// 0-based contiguous chunk number.
    pub sequence: u64,
    /// Number of f32 samples in this chunk.
    pub sample_count: u32,
    /// Standard base64 of little-endian f32 samples.
    pub pcm_base64: String,
    /// Lowercase hex SHA-256 of the decoded bytes.
    pub sha256: String,
    /// True on the final chunk of the point.
    #[serde(rename = "final")]
    pub final_chunk: bool,
    /// Optional phone clock timestamp.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_at_ms: Option<i64>,
}

impl CaptureUpload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if self.sample_count == 0 || self.sample_count > MAX_CAPTURE_CHUNK_SAMPLES {
            return Err(invalid("sampleCount", "must be 1..=32768"));
        }
        if self.pcm_base64.is_empty() || self.pcm_base64.len() > 200_000 {
            return Err(invalid("pcmBase64", "must be 1..=200000 characters"));
        }
        validate_sha256(&self.sha256)?;
        if let Some(ms) = self.captured_at_ms {
            if ms < 0 {
                return Err(invalid("capturedAtMs", "must be non-negative"));
            }
        }
        Ok(())
    }
}

/// `capture_result`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureResult {
    /// Survey id.
    pub survey_id: String,
    /// Point id.
    pub point_id: String,
    /// Acoustic verdict.
    pub accepted: bool,
    /// Reason when rejected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Non-fatal quality warning; `accepted` may still be true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Capture metrics.
    pub metrics: CaptureMetrics,
    /// Uncertainty improvement.
    pub uncertainty: UncertaintyDelta,
    /// Optional response curve preview points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_preview: Option<Vec<ResponsePoint>>,
}

impl CaptureResult {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_message_id(&self.point_id)?;
        if let Some(warning) = &self.warning {
            if warning.is_empty() || warning.len() > 200 {
                return Err(invalid("warning", "must be 1..=200 characters"));
            }
        }
        validate_finite("metrics.snrDb", self.metrics.snr_db, 0.0, 120.0)?;
        validate_finite("metrics.driftMs", self.metrics.drift_ms, -1000.0, 1000.0)?;
        if let Some(ppm) = self.metrics.drift_ppm {
            validate_finite("metrics.driftPpm", ppm, -10_000.0, 10_000.0)?;
        }
        validate_finite(
            "metrics.positionUncertaintyM",
            self.metrics.position_uncertainty_m,
            0.0,
            10.0,
        )?;
        validate_finite(
            "uncertainty.beforeRadiusM",
            self.uncertainty.before_radius_m,
            0.0,
            10.0,
        )?;
        validate_finite(
            "uncertainty.afterRadiusM",
            self.uncertainty.after_radius_m,
            0.0,
            10.0,
        )?;
        validate_finite(
            "uncertainty.improvedPct",
            self.uncertainty.improved_pct,
            -100.0,
            100.0,
        )?;
        if let Some(points) = &self.response_preview {
            if points.len() > 64 {
                return Err(invalid("responsePreview", "must have at most 64 points"));
            }
            for point in points {
                validate_finite(
                    "responsePreview.frequencyHz",
                    point.frequency_hz,
                    1.0,
                    100_000.0,
                )?;
                validate_finite("responsePreview.splDb", point.spl_db, -160.0, 160.0)?;
            }
        }
        Ok(())
    }
}

/// Capture quality metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureMetrics {
    /// Signal-to-noise estimate.
    pub snr_db: f64,
    /// Clock drift accumulated over the capture, in milliseconds.
    pub drift_ms: f64,
    /// Clock drift estimate in parts per million, when measurable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift_ppm: Option<f64>,
    /// Position uncertainty after the capture.
    pub position_uncertainty_m: f64,
}

/// Before/after uncertainty for one capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UncertaintyDelta {
    /// Radius before the capture.
    pub before_radius_m: f64,
    /// Radius after the capture.
    pub after_radius_m: f64,
    /// Improvement in percent.
    pub improved_pct: f64,
}

/// One point in a response curve preview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponsePoint {
    /// Frequency in Hz.
    pub frequency_hz: f64,
    /// Level in dB SPL (display only).
    pub spl_db: f64,
}

/// `survey_ended`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyEnded {
    /// Survey id.
    pub survey_id: String,
    /// Why it ended.
    pub reason: SurveyEndReason,
}

impl SurveyEnded {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)
    }
}

/// Phone platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    /// iOS.
    Ios,
    /// Android.
    Android,
    /// Anything else (a desktop test client, CLI, …).
    Other,
}

/// Optional protocol capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Volume/mute/Correction/profile control.
    Control,
    /// Join a survey as a phone microphone.
    SurveyMic,
    /// The phone can act as a remote for the desktop calibration flow (v1.3).
    RemoteActions,
    /// Continuous phone-mic audio in binary frames (v1.3).
    MicStream,
    /// The phone reports when it is held still (v1.3).
    Motion,
    /// The phone may switch the desktop output (v1.5).
    SwitchOutput,
    /// The phone may send its redacted event log for the desktop log folder (v1.6).
    PhoneLog,
}

/// Deserialize a capability list, ignoring names this build does not know
/// (protocol v1.3 §1). Every other enum stays strict.
fn known_capabilities<'de, D>(deserializer: D) -> Result<Vec<Capability>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let names: Vec<String> = Vec::deserialize(deserializer)?;
    Ok(names
        .into_iter()
        .filter_map(|name| serde_json::from_value(Value::String(name)).ok())
        .collect())
}

/// How a client authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    /// One-time token from the QR code.
    PairingToken,
    /// Six-digit code shown on the desktop.
    PairingCode,
    /// Short-lived resume token.
    SessionToken,
}

/// Corpus kind of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
    /// Speaker/room correction.
    Speaker,
    /// Headphone correction.
    Headphone,
    /// No correction.
    None,
}

/// Point capture state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointStatus {
    /// Not yet captured.
    Pending,
    /// The point to capture now.
    Current,
    /// Already captured.
    Captured,
}

/// Guidance verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuidanceAction {
    /// Move to a new place.
    Move,
    /// Stay still.
    Hold,
    /// Wait for the desktop.
    Wait,
    /// Survey complete.
    Done,
}

/// Why a survey ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurveyEndReason {
    /// All points captured.
    Completed,
    /// The user cancelled.
    Cancelled,
    /// The desktop ended it.
    DesktopEnded,
}

/// Phone role in a survey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurveyRole {
    /// The phone supplies the measurement microphone.
    PhoneMic,
}

/// PCM sample encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleEncoding {
    /// 32-bit little-endian float.
    #[serde(rename = "f32le")]
    F32le,
}

/// Stable error codes (protocol §10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Protocol major mismatch.
    UnsupportedVersion,
    /// Auth required or session expired.
    NotAuthenticated,
    /// Wrong, burned or forgotten credential.
    PairingInvalid,
    /// Pairing window closed.
    PairingExpired,
    /// Too many requests.
    RateLimited,
    /// Unknown `type`.
    UnknownMessage,
    /// Malformed or out-of-range field.
    InvalidArgument,
    /// Valid request that cannot be satisfied now.
    NotAvailable,
    /// Desktop denied the action.
    PermissionDenied,
    /// No active survey.
    SurveyNotActive,
    /// Capture refused.
    CaptureRejected,
    /// Frame/upload over limit.
    MessageTooLarge,
    /// Unexpected desktop failure.
    Internal,
    /// `remote_action.revision` is older than the current view; retryable (v1.3).
    StaleView,
}
