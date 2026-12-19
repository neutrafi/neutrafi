//! Focusrite Scarlett2 protocol (Scarlett Gen2/Gen3 with a mixer, Clarett
//! USB, Clarett+, and the read-only Gen4 4i4 master). Follows the Linux
//! kernel's `mixer_scarlett2.c`.
//!
//! Every request goes through the default control pipe with wIndex = the
//! vendor-specific (class 0xFF) interface number. No interface is claimed,
//! so the interrupt endpoint that carries the kernel's ACKs is not read;
//! instead the RX is retried with a short backoff (as kernel 5.4 did).
//!
//! Writes are limited to the volume block: line-out volume, mute and the
//! SW/HW switch of the main pair (indices 0 and 1). CONFIG_SAVE (DATA_CMD 6)
//! is never sent, so nothing is written to the device's NVRAM, and no offset
//! at or above 0x90 (phantom power, MSD mode, ...) is ever written.
//!
//! IMPORTANT: on models with a SW/HW switch (18i20 Gen2, 18i8/18i20 Gen3,
//! Clarett USB/Clarett+), the first write switches Monitor L/R from HW to SW
//! control. After that the front monitor knob no longer controls Monitor L/R
//! until the outputs are switched back to HW in Focusrite Control.

use super::{db_to_level, level_to_db, ControlRequest, Transport};
mod device;
#[cfg(test)]
mod tests;

pub use device::Device;

use crate::types::DeviceError;
use std::time::Duration;

pub const HEADER_LEN: usize = 16;

pub const CMD_INIT_1: u32 = 0x0000_0000;
pub const CMD_INIT_2: u32 = 0x0000_0002;
pub const CMD_GET_DATA: u32 = 0x0080_0000;
pub const CMD_SET_DATA: u32 = 0x0080_0001;
pub const CMD_DATA_CMD: u32 = 0x0080_0002;

const INIT_2_RESPONSE: usize = 84;
const STEP_0_LENGTH: usize = 24;

const REQUEST_TX: u8 = 2;
const REQUEST_RX: u8 = 3;
const REQUEST_INIT: u8 = 0;

/// Dim/mute buttons: [0] = mute button, [1] = dim button (gen2b/gen3c/clarett).
const DIM_MUTE: u32 = 0x31;
const LINE_OUT_VOLUME: u32 = 0x34;
const MUTE: u32 = 0x5c;
const SW_HW_SWITCH: u32 = 0x66;
const MASTER_VOLUME: u32 = 0x76;
const GEN4_MASTER_VOLUME: u32 = 0x32;
/// Gen3 18i8/18i20 MONITOR_OTHER_ENABLE (bit 0): speaker switching on. Read only.
const MONITOR_OTHER_ENABLE: u32 = 0xa0;
/// Hard ceiling for any SET_DATA: offsets at or above this hold phantom
/// power, MSD mode and other settings this module must never touch.
const WRITE_CEILING: u32 = 0x90;

const ACTIVATE_VOLUME: u32 = 1;
const ACTIVATE_MUTE: u32 = 1;
const ACTIVATE_SW_HW: u32 = 3;

/// Integer-dB range of line-out and master volume.
pub const MIN_DB: f64 = -127.0;

/// RX retry delays after the first attempt (about 500 ms in total).
pub const RX_BACKOFF_MS: [u64; 8] = [5, 10, 20, 50, 100, 100, 100, 100];

/// One Scarlett2 model. `outputs` is the number of analogue line outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub product_id: u16,
    pub name: &'static str,
    pub outputs: u8,
    /// gen2b / gen3c / clarett config: outputs have a SW/HW switch.
    pub sw_hw_switch: bool,
    /// Gen4 4i4: only the knob position (offset 0x32) is readable.
    pub read_only: bool,
    /// Gen3 18i8/18i20: speaker switching locks lines 1-4 to the knob.
    pub speaker_switching: bool,
}

const fn model(product_id: u16, name: &'static str, outputs: u8, sw_hw_switch: bool) -> Model {
    Model {
        product_id,
        name,
        outputs,
        sw_hw_switch,
        read_only: false,
        speaker_switching: false,
    }
}

const fn with_speaker_switching(model: Model) -> Model {
    Model {
        speaker_switching: true,
        ..model
    }
}

/// Focusrite VID 0x1235.
pub const MODELS: &[Model] = &[
    model(0x8203, "Scarlett 6i6 Gen2", 4, false),
    model(0x8204, "Scarlett 18i8 Gen2", 6, false),
    model(0x8201, "Scarlett 18i20 Gen2", 10, true),
    model(0x8212, "Scarlett 4i4 Gen3", 4, false),
    model(0x8213, "Scarlett 8i6 Gen3", 4, false),
    with_speaker_switching(model(0x8214, "Scarlett 18i8 Gen3", 8, true)),
    with_speaker_switching(model(0x8215, "Scarlett 18i20 Gen3", 10, true)),
    model(0x8206, "Clarett 2Pre USB", 4, true),
    model(0x8207, "Clarett 4Pre USB", 6, true),
    model(0x8208, "Clarett 8Pre USB", 10, true),
    model(0x820a, "Clarett+ 2Pre", 4, true),
    model(0x820b, "Clarett+ 4Pre", 6, true),
    model(0x820c, "Clarett+ 8Pre", 10, true),
    Model {
        product_id: 0x821a,
        name: "Scarlett 4i4 Gen4",
        outputs: 4,
        sw_hw_switch: false,
        read_only: true,
        speaker_switching: false,
    },
];

pub fn find_model(product_id: u16) -> Option<Model> {
    MODELS
        .iter()
        .copied()
        .find(|model| model.product_id == product_id)
}

/// Builds one packet: `u32 cmd | u16 size | u16 seq | u32 error | u32 pad`
/// (little-endian), then the payload.
pub fn encode(cmd: u32, seq: u16, payload: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(HEADER_LEN + payload.len());
    packet.extend_from_slice(&cmd.to_le_bytes());
    packet.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    packet.extend_from_slice(&seq.to_le_bytes());
    packet.extend_from_slice(&[0; 8]);
    packet.extend_from_slice(payload);
    packet
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketError {
    /// Fewer bytes than header + expected payload.
    Short,
    /// A response to another request (stale or not ready yet).
    Mismatch,
    /// Header size differs from the expected response length.
    Size,
    /// The device reported an error or a non-zero pad.
    Device(u32),
}

impl PacketError {
    /// Mismatch and short replies may resolve on a later RX; the rest are final.
    pub fn retryable(self) -> bool {
        matches!(self, Self::Short | Self::Mismatch)
    }
}

/// Checks a response against the request and returns its payload. A seq-1
/// request may be answered with seq 0 (the init steps).
pub fn validate(
    response: &[u8],
    cmd: u32,
    seq: u16,
    expected: usize,
) -> Result<&[u8], PacketError> {
    if response.len() < HEADER_LEN + expected {
        return Err(PacketError::Short);
    }
    let u32_at = |at: usize| {
        u32::from_le_bytes([
            response[at],
            response[at + 1],
            response[at + 2],
            response[at + 3],
        ])
    };
    let u16_at = |at: usize| u16::from_le_bytes([response[at], response[at + 1]]);
    let resp_seq = u16_at(6);
    if u32_at(0) != cmd || (resp_seq != seq && !(seq == 1 && resp_seq == 0)) {
        return Err(PacketError::Mismatch);
    }
    if usize::from(u16_at(4)) != expected || response.len() != HEADER_LEN + expected {
        return Err(PacketError::Size);
    }
    if u32_at(8) != 0 {
        return Err(PacketError::Device(u32_at(8)));
    }
    if u32_at(12) != 0 {
        return Err(PacketError::Device(u32_at(12)));
    }
    Ok(&response[HEADER_LEN..])
}

pub fn get_data_payload(offset: u32, size: u32) -> Vec<u8> {
    [offset.to_le_bytes(), size.to_le_bytes()].concat()
}

pub fn set_data_payload(offset: u32, bytes: &[u8]) -> Vec<u8> {
    let mut payload = get_data_payload(offset, bytes.len() as u32);
    payload.extend_from_slice(bytes);
    payload
}

/// Integer dB for a level (taper over -127..0 dB).
pub fn level_db(level: f32) -> i16 {
    level_to_db(level, MIN_DB).round().clamp(MIN_DB, 0.0) as i16
}

pub fn db_level(db: i16) -> f32 {
    db_to_level(f64::from(db), MIN_DB)
}

fn request(bm_request_type: u8, b_request: u8, interface: u8, length: usize) -> ControlRequest {
    ControlRequest {
        bm_request_type,
        b_request,
        w_value: 0,
        w_index: u16::from(interface),
        w_length: length as u16,
    }
}

fn io(message: String) -> DeviceError {
    DeviceError::Io(message)
}

#[cfg(test)]
#[path = "scarlett2/tests/constructors.rs"]
mod constructors;
