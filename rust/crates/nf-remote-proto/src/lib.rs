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
/// Largest number of entries in `state.profiles`.
pub const MAX_STATE_PROFILES: usize = 128;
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

mod capture;
mod commands;
mod enums;
mod error;
mod message;
mod session;
mod state;
mod survey;

pub use capture::*;
pub use commands::*;
pub use enums::*;
pub use error::*;
pub use message::*;
pub use session::*;
pub use state::*;
pub use survey::*;
