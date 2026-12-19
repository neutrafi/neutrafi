//! USB hardware volume: descriptor parsing, per-family control selection,
//! request layout, level mapping and the session that reads and writes a
//! device. Pure logic over a [`Transport`], so it builds and tests on every
//! OS. The macOS transport lives in `macos/usb.rs`.
//!
//! Safety: only controls returned by [`resolve`] are ever written. Reads
//! (GET_CUR, GET RANGE, vendor GETs) may be used to probe; writes go only to
//! the node a family names. Readable controls are read before every write
//! and read back after it. Write-only controls start at level 0 (silent) in
//! each session, so the first change can only produce a quiet level.

mod control;
mod descriptor;
mod level;
mod scarlett2;
mod select;
mod vendor;
pub use control::{UacNode, UsbVolumeControl};
// Used only by the macOS transport (macos/usb.rs).
#[cfg_attr(not(target_os = "macos"), allow(unused_imports))]
pub use control::ControlSession;
pub use descriptor::{parse_range, parse_topology, Topology, Unit, UnitKind, VolumeRange};
pub use level::{db_to_level, decode, encode, level_to_db, Scale};
#[cfg_attr(not(target_os = "macos"), allow(unused_imports))]
pub use select::resolve;

use crate::types::DeviceError;
use std::time::{Duration, Instant};

/// UAC2 CUR request; also UAC1 SET_CUR.
pub const REQUEST_CUR: u8 = 0x01;
/// UAC2 RANGE request.
pub const REQUEST_RANGE: u8 = 0x02;
/// UAC1 GET_CUR / GET_MIN / GET_MAX.
pub const UAC1_GET_CUR: u8 = 0x81;
pub const UAC1_GET_MIN: u8 = 0x82;
pub const UAC1_GET_MAX: u8 = 0x83;
/// bmRequestType for a class-specific SET to an interface recipient.
pub const REQUEST_TYPE_SET: u8 = 0x21;
/// bmRequestType for a class-specific GET from an interface recipient.
pub const REQUEST_TYPE_GET: u8 = 0xA1;
/// Feature Unit volume control selector (channel 0 is the master).
pub const FU_VOLUME_SELECTOR: u8 = 0x02;

/// Fallback Feature Unit range when the device answers no range request:
/// -96..0 dB in 1/256 dB.
pub const DEFAULT_MIN_RAW: i16 = -96 * 256;

/// Upper bound on records walked in one configuration blob.
const MAX_RECORDS: usize = 1024;
/// External output terminal types (Speaker 0x0301 .. Loudspeaker, etc.).
const EXTERNAL_OUTPUT_TERMINALS: std::ops::RangeInclusive<u16> = 0x0300..=0x03FF;
/// USB-Streaming terminal: where playback enters the device.
const USB_STREAMING_TERMINAL: u16 = 0x0101;

/// One control transfer on the default control pipe. The transport sends
/// `data.len()` as wLength; builders keep `w_length` equal to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlRequest {
    pub bm_request_type: u8,
    pub b_request: u8,
    pub w_value: u16,
    pub w_index: u16,
    pub w_length: u16,
}

/// Default-pipe access to one device. The macOS implementation never seizes
/// the device or claims an interface.
pub trait Transport {
    /// One control transfer. Returns the bytes transferred.
    fn control(&mut self, request: ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError>;
    fn sleep(&mut self, duration: Duration);
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod tests_control;

#[cfg(test)]
#[path = "usb_volume/tests/control_more.rs"]
mod control_more;
