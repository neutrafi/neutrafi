use super::{
    validate_message_id, Ack, Auth, AuthOk, BypassHold, BypassRelease, CaptureReady,
    CaptureRequest, CaptureResult, CaptureUpload, ErrorPayload, ForgetDevice, Hello, HelloAck,
    MicStreamRequest, MicStreamStop, MotionState, PairingCommitment, PairingConfirm, PairingNonce,
    PairingReveal, PhoneLog, PositionGuidance, PositionUpdate, ProtocolError, RemoteAction,
    RemoteView, SetMute, SetNeutrafi, SetVolume, State, SurveyEnded, SurveyJoin, SurveyLeave,
    SwitchOutput, SwitchProfile, PROTOCOL_NAME, PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};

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
    PairingCommitment(PairingCommitment),
    PairingNonce(PairingNonce),
    PairingReveal(PairingReveal),
    PairingConfirm(PairingConfirm),
    AuthOk(AuthOk),
    Ack(Ack),
    Error(ErrorPayload),
    State(State),
    SetVolume(SetVolume),
    SetMute(SetMute),
    SetNeutrafi(SetNeutrafi),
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
            Self::PairingCommitment(_) => "pairing_commitment",
            Self::PairingNonce(_) => "pairing_nonce",
            Self::PairingReveal(_) => "pairing_reveal",
            Self::PairingConfirm(_) => "pairing_confirm",
            Self::AuthOk(_) => "auth_ok",
            Self::Ack(_) => "ack",
            Self::Error(_) => "error",
            Self::State(_) => "state",
            Self::SetVolume(_) => "set_volume",
            Self::SetMute(_) => "set_mute",
            Self::SetNeutrafi(_) => "set_neutrafi",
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
            MessageBody::PairingCommitment(commitment) => commitment.validate(),
            MessageBody::PairingNonce(nonce) => nonce.validate(),
            MessageBody::PairingReveal(reveal) => reveal.validate(),
            MessageBody::PairingConfirm(_) => Ok(()),
            MessageBody::AuthOk(ack) => ack.validate(),
            MessageBody::Ack(ack) => ack.validate(),
            MessageBody::Error(error) => error.validate(),
            MessageBody::State(state) => state.validate(),
            MessageBody::SetVolume(command) => command.validate(),
            MessageBody::SetMute(_) => Ok(()),
            MessageBody::SetNeutrafi(_) => Ok(()),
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
