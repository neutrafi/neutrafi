//! Protocol v1.3 additions: phone remote (`remote_actions`), mic streaming
//! (`mic_stream`) and motion (`motion`). See
//! `docs/protocol/drafts/V1_3_REMOTE_AND_STREAM.md`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{invalid, validate_finite, validate_message_id, ProtocolError, SampleEncoding};

/// Sample rate of a mic stream.
pub const MIC_STREAM_SAMPLE_RATE_HZ: u32 = 48_000;
/// Smallest samples per binary frame (10 ms).
pub const MIN_MIC_FRAME_SAMPLES: u32 = 480;
/// Largest samples per binary frame (100 ms).
pub const MAX_MIC_FRAME_SAMPLES: u32 = 4_800;
/// Longest stream a phone keeps open, in seconds.
pub const MAX_MIC_STREAM_SECONDS: u32 = 900;
/// Magic bytes at the start of a mic binary frame.
pub const MIC_FRAME_MAGIC: [u8; 4] = *b"OVS1";
/// Header length of a mic binary frame in bytes.
pub const MIC_FRAME_HEADER_LEN: usize = 32;
/// Most actions one `remote_view` may list.
pub const MAX_REMOTE_ACTIONS: usize = 16;

/// Survey step the desktop is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteViewId {
    SetupConfirm,
    Speakers,
    Levels,
    Area,
    Measure,
    Results,
    Target,
    Strength,
    Listen,
    Apply,
    Done,
    Error,
}

/// Action the phone may send in `remote_action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteActionId {
    ConfirmSetup,
    ChooseArea,
    StartCapture,
    Retry,
    Skip,
    StopHere,
    /// Move on from `target` or `strength`, like Continue on the Mac.
    Continue,
    RemoveSpot,
    PickTarget,
    FineTune,
    SetAddon,
    SetStrength,
    AbSelect,
    BlindAnswer,
    KeepPrevious,
    Apply,
}

/// `remote_view` (server → client event).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteView {
    pub survey_id: String,
    /// Increases with every view change; actions carry it back.
    pub revision: u64,
    pub view: RemoteViewId,
    /// Actions the desktop accepts now.
    pub actions: Vec<RemoteActionId>,
    /// View-specific data; shapes are fixed with the phone screens.
    pub data: Value,
}

impl RemoteView {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        if self.actions.len() > MAX_REMOTE_ACTIONS {
            return Err(invalid("actions", "must have at most 16 entries"));
        }
        for (index, action) in self.actions.iter().enumerate() {
            if self.actions[..index].contains(action) {
                return Err(invalid("actions", "must not repeat an action"));
            }
        }
        if !self.data.is_object() {
            return Err(invalid("data", "must be an object"));
        }
        Ok(())
    }
}

/// `remote_action` (client → server request).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAction {
    pub survey_id: String,
    /// The `remote_view.revision` the user acted on.
    pub revision: u64,
    pub action: RemoteActionId,
    /// Action-specific value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

fn string_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

impl RemoteAction {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        let value = self.value.as_ref();
        let needs_value = !matches!(
            self.action,
            RemoteActionId::ConfirmSetup
                | RemoteActionId::StartCapture
                | RemoteActionId::Retry
                | RemoteActionId::Skip
                | RemoteActionId::StopHere
                | RemoteActionId::Continue
                | RemoteActionId::KeepPrevious
                | RemoteActionId::Apply
        );
        let Some(value) = value else {
            return if needs_value {
                Err(invalid("value", "is required for this action"))
            } else {
                Ok(())
            };
        };
        if !needs_value {
            return Err(invalid("value", "must be absent for this action"));
        }
        if !value.is_object() {
            return Err(invalid("value", "must be an object"));
        }
        match self.action {
            RemoteActionId::ChooseArea => match string_field(value, "area") {
                Some("seat" | "sofa") => Ok(()),
                _ => Err(invalid("value.area", "must be \"seat\" or \"sofa\"")),
            },
            RemoteActionId::RemoveSpot => {
                validate_message_id(string_field(value, "pointId").unwrap_or(""))
            }
            RemoteActionId::PickTarget => {
                validate_message_id(string_field(value, "targetId").unwrap_or(""))
            }
            RemoteActionId::FineTune => {
                let bass = value.get("bassDb").and_then(Value::as_f64);
                let treble = value.get("trebleDb").and_then(Value::as_f64);
                match (bass, treble) {
                    (Some(bass), Some(treble)) => {
                        validate_finite("value.bassDb", bass, -6.0, 6.0)?;
                        validate_finite("value.trebleDb", treble, -6.0, 6.0)
                    }
                    _ => Err(invalid("value", "needs numbers bassDb and trebleDb")),
                }
            }
            RemoteActionId::SetAddon => {
                let addon_ok = matches!(string_field(value, "addon"), Some("night" | "dialogue"));
                let enabled_ok = value.get("enabled").is_some_and(Value::is_boolean);
                if addon_ok && enabled_ok {
                    Ok(())
                } else {
                    Err(invalid(
                        "value",
                        "needs addon night|dialogue and boolean enabled",
                    ))
                }
            }
            RemoteActionId::SetStrength => match string_field(value, "strength") {
                Some("gentle" | "normal" | "strong") => Ok(()),
                _ => Err(invalid(
                    "value.strength",
                    "must be gentle, normal or strong",
                )),
            },
            RemoteActionId::AbSelect => match string_field(value, "side") {
                Some("a" | "b") => Ok(()),
                _ => Err(invalid("value.side", "must be \"a\" or \"b\"")),
            },
            RemoteActionId::BlindAnswer => {
                validate_message_id(string_field(value, "trialId").unwrap_or(""))?;
                match string_field(value, "answer") {
                    Some("x" | "y") => Ok(()),
                    _ => Err(invalid("value.answer", "must be \"x\" or \"y\"")),
                }
            }
            _ => Ok(()),
        }
    }
}

/// Why the desktop opened a mic stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamPurpose {
    /// Locating clicks.
    Locate,
    /// Level check.
    Level,
}

/// `mic_stream_request` (server → client event).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicStreamRequest {
    pub survey_id: String,
    /// 1..=65535, unique per connection; tags binary frames.
    pub stream_no: u32,
    pub purpose: StreamPurpose,
    /// Exactly 48000.
    pub sample_rate_hz: u32,
    /// Exactly `f32le`, mono.
    pub encoding: SampleEncoding,
    /// 480..=4800 samples per binary frame.
    pub frame_samples: u32,
    /// 1..=900; the phone stops by itself after this.
    pub max_seconds: u32,
}

fn validate_stream_no(stream_no: u32) -> Result<(), ProtocolError> {
    if !(1..=65_535).contains(&stream_no) {
        return Err(invalid("streamNo", "must be 1..=65535"));
    }
    Ok(())
}

impl MicStreamRequest {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_stream_no(self.stream_no)?;
        if self.sample_rate_hz != MIC_STREAM_SAMPLE_RATE_HZ {
            return Err(invalid("sampleRateHz", "must be 48000"));
        }
        if !(MIN_MIC_FRAME_SAMPLES..=MAX_MIC_FRAME_SAMPLES).contains(&self.frame_samples) {
            return Err(invalid("frameSamples", "must be 480..=4800"));
        }
        if !(1..=MAX_MIC_STREAM_SECONDS).contains(&self.max_seconds) {
            return Err(invalid("maxSeconds", "must be 1..=900"));
        }
        Ok(())
    }
}

/// `mic_stream_stop` (either direction).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicStreamStop {
    pub survey_id: String,
    pub stream_no: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl MicStreamStop {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_stream_no(self.stream_no)?;
        if let Some(reason) = &self.reason {
            if reason.is_empty() || reason.len() > 64 {
                return Err(invalid("reason", "must be 1..=64 characters"));
            }
        }
        Ok(())
    }
}

/// Tracking state of the live dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tracking {
    Ok,
    Searching,
    Lost,
}

/// Locating band in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocateBand {
    A,
    B,
    C,
}

/// `position_update` (server → client event). Guides the user only; the
/// desktop never weights or selects captures by position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionUpdate {
    pub survey_id: String,
    pub x_m: f64,
    pub y_m: f64,
    /// 1-sigma radius in metres.
    pub uncertainty_m: f64,
    pub tracking: Tracking,
    pub still: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<LocateBand>,
}

impl PositionUpdate {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)?;
        validate_finite("xM", self.x_m, 0.0, 1000.0)?;
        validate_finite("yM", self.y_m, 0.0, 1000.0)?;
        validate_finite("uncertaintyM", self.uncertainty_m, 0.0, 100.0)
    }
}

/// `motion_state` (client → server event).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionState {
    pub survey_id: String,
    /// Motion magnitude stayed under the threshold for about 1 s.
    pub still: bool,
}

impl MotionState {
    pub(crate) fn validate(&self) -> Result<(), ProtocolError> {
        validate_message_id(&self.survey_id)
    }
}

/// One binary mic frame ("OVS1").
#[derive(Debug, Clone, PartialEq)]
pub struct MicFrame {
    pub stream_no: u32,
    /// Last frame of the stream.
    pub final_frame: bool,
    /// Index of the first sample since the stream began.
    pub first_sample: u64,
    /// Phone clock in Unix milliseconds; diagnostics only, never timing.
    pub captured_at_unix_ms: i64,
    pub samples: Vec<f32>,
}

impl MicFrame {
    /// Encode as little-endian bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(MIC_FRAME_HEADER_LEN + self.samples.len() * 4);
        bytes.extend_from_slice(&MIC_FRAME_MAGIC);
        bytes.extend_from_slice(&(MIC_FRAME_HEADER_LEN as u32).to_le_bytes());
        bytes.extend_from_slice(&self.stream_no.to_le_bytes());
        bytes.extend_from_slice(&u32::from(self.final_frame).to_le_bytes());
        bytes.extend_from_slice(&self.first_sample.to_le_bytes());
        bytes.extend_from_slice(&self.captured_at_unix_ms.to_le_bytes());
        for sample in &self.samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        bytes
    }

    /// Decode and check a frame: magic, header length, flags, stream number,
    /// whole finite samples, at most 4800 of them, and at least one unless
    /// it is the final frame.
    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        if bytes.len() < MIC_FRAME_HEADER_LEN {
            return Err(invalid("frame", "is shorter than its header"));
        }
        if bytes[0..4] != MIC_FRAME_MAGIC {
            return Err(invalid("frame", "must start with OVS1"));
        }
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let wide = |at: usize| {
            let mut buf = [0u8; 8];
            buf.copy_from_slice(&bytes[at..at + 8]);
            buf
        };
        if word(4) as usize != MIC_FRAME_HEADER_LEN {
            return Err(invalid("frame", "header length must be 32"));
        }
        let stream_no = word(8);
        validate_stream_no(stream_no)?;
        let flags = word(12);
        if flags & !1 != 0 {
            return Err(invalid("frame", "uses unknown flag bits"));
        }
        let final_frame = flags & 1 == 1;
        let first_sample = u64::from_le_bytes(wide(16));
        let captured_at_unix_ms = i64::from_le_bytes(wide(24));
        let payload = &bytes[MIC_FRAME_HEADER_LEN..];
        if !payload.len().is_multiple_of(4) {
            return Err(invalid("frame", "payload is not whole f32 samples"));
        }
        let count = payload.len() / 4;
        if count > MAX_MIC_FRAME_SAMPLES as usize {
            return Err(invalid("frame", "has more than 4800 samples"));
        }
        if first_sample.checked_add(count as u64).is_none() {
            return Err(invalid("frame", "sample index overflows"));
        }
        if count == 0 && !final_frame {
            return Err(invalid("frame", "is empty but not final"));
        }
        let mut samples = Vec::with_capacity(count);
        for chunk in payload.as_chunks::<4>().0 {
            let sample = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            if !sample.is_finite() {
                return Err(invalid("frame", "has a non-finite sample"));
            }
            samples.push(sample);
        }
        Ok(Self {
            stream_no,
            final_frame,
            first_sample,
            captured_at_unix_ms,
            samples,
        })
    }

    /// Sample index the next frame must start at.
    pub fn next_first_sample(&self) -> u64 {
        self.first_sample.saturating_add(self.samples.len() as u64)
    }
}
