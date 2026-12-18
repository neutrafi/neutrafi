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

/// Protocol state for one device: interface, model and the sequence counter.
#[derive(Clone, Debug)]
pub struct Device {
    pub interface: u8,
    pub model: Model,
    seq: u16,
    initialised: bool,
}

impl Device {
    pub fn new(interface: u8, model: Model) -> Self {
        Self {
            interface,
            model,
            seq: 0,
            initialised: false,
        }
    }

    /// Step 0, 20 ms pause, INIT_1, INIT_2. Runs once per session.
    pub fn init(&mut self, transport: &mut dyn Transport) -> Result<(), DeviceError> {
        if self.initialised {
            return Ok(());
        }
        let mut step0 = [0_u8; STEP_0_LENGTH];
        transport.control(
            request(0xA1, REQUEST_INIT, self.interface, STEP_0_LENGTH),
            &mut step0,
        )?;
        transport.sleep(Duration::from_millis(20));
        self.seq = 1;
        self.transact(transport, CMD_INIT_1, &[], 0)?;
        self.seq = 1;
        self.transact(transport, CMD_INIT_2, &[], INIT_2_RESPONSE)?;
        self.initialised = true;
        Ok(())
    }

    /// TX then RX. The RX is retried on a transfer error, a short reply or a
    /// cmd/seq mismatch; the TX is never repeated.
    pub fn transact(
        &mut self,
        transport: &mut dyn Transport,
        cmd: u32,
        payload: &[u8],
        expected: usize,
    ) -> Result<Vec<u8>, DeviceError> {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let mut tx = encode(cmd, seq, payload);
        let tx_len = tx.len();
        transport.control(request(0x21, REQUEST_TX, self.interface, tx_len), &mut tx)?;
        let mut last = String::from("no reply");
        for delay in std::iter::once(0).chain(RX_BACKOFF_MS) {
            if delay > 0 {
                transport.sleep(Duration::from_millis(delay));
            }
            let mut rx = vec![0_u8; HEADER_LEN + expected];
            let rx_len = rx.len();
            match transport.control(request(0xA1, REQUEST_RX, self.interface, rx_len), &mut rx) {
                Ok(length) => match validate(&rx[..length.min(rx_len)], cmd, seq, expected) {
                    Ok(body) => return Ok(body.to_vec()),
                    Err(error) if error.retryable() => last = format!("{error:?} reply"),
                    Err(error) => {
                        return Err(io(format!(
                            "Scarlett2 command 0x{cmd:08x} failed: {error:?}"
                        )))
                    }
                },
                Err(error) => last = error.to_string(),
            }
        }
        Err(io(format!(
            "Scarlett2 command 0x{cmd:08x} got no valid reply: {last}"
        )))
    }

    fn get(
        &mut self,
        transport: &mut dyn Transport,
        offset: u32,
        size: usize,
    ) -> Result<Vec<u8>, DeviceError> {
        let payload = get_data_payload(offset, size as u32);
        self.transact(transport, CMD_GET_DATA, &payload, size)
    }

    /// SET_DATA then DATA_CMD(activate). Refuses anything outside the
    /// volume block of the main pair.
    fn set(
        &mut self,
        transport: &mut dyn Transport,
        offset: u32,
        bytes: &[u8],
        activate: u32,
    ) -> Result<(), DeviceError> {
        let end = offset + bytes.len() as u32;
        if self.model.read_only || end > WRITE_CEILING {
            return Err(DeviceError::Invalid(format!(
                "refusing Scarlett2 write at 0x{offset:02x}"
            )));
        }
        self.transact(transport, CMD_SET_DATA, &set_data_payload(offset, bytes), 0)?;
        self.transact(transport, CMD_DATA_CMD, &activate.to_le_bytes(), 0)?;
        Ok(())
    }

    fn s16(bytes: &[u8], index: usize) -> Result<i16, DeviceError> {
        bytes
            .get(index * 2..index * 2 + 2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| io("Scarlett2 reply too short".to_string()))
    }

    /// SW/HW switch bytes of the main pair (1 = HW knob, 0 = SW).
    fn main_pair_hw(&mut self, transport: &mut dyn Transport) -> Result<[bool; 2], DeviceError> {
        if !self.model.sw_hw_switch {
            return Ok([false; 2]);
        }
        let switch = self.get(transport, SW_HW_SWITCH, usize::from(self.model.outputs))?;
        Ok([switch[0] != 0, switch[1] != 0])
    }

    /// Current main-pair level in integer dB.
    pub fn read_db(&mut self, transport: &mut dyn Transport) -> Result<i16, DeviceError> {
        self.init(transport)?;
        if self.model.read_only {
            return Self::s16(&self.get(transport, GEN4_MASTER_VOLUME, 2)?, 0);
        }
        if self.main_pair_hw(transport)?.iter().any(|hw| *hw) {
            return Self::s16(&self.get(transport, MASTER_VOLUME, 2)?, 0);
        }
        let outputs = usize::from(self.model.outputs);
        Self::s16(&self.get(transport, LINE_OUT_VOLUME, 2 * outputs)?, 0)
    }

    /// Writes `db` to Monitor L/R (indices 0 and 1). Outputs in HW mode are
    /// first moved to SW mode without a level jump, as the kernel's
    /// `scarlett2_sw_hw_change` does.
    pub fn write_db(&mut self, transport: &mut dyn Transport, db: i16) -> Result<(), DeviceError> {
        self.init(transport)?;
        if self.model.read_only {
            return Err(DeviceError::NotSupported(format!(
                "{} exposes its monitor level as read-only",
                self.model.name
            )));
        }
        let hw = self.main_pair_hw(transport)?;
        if hw.iter().any(|hw| *hw) {
            let locked = |name: &str| {
                io(format!(
                    "{name} keeps Monitor L/R on the hardware knob (speaker switching); \
                     turn speaker switching off or switch the outputs to software control \
                     in Focusrite Control"
                ))
            };
            if self.model.speaker_switching
                && self.get(transport, MONITOR_OTHER_ENABLE, 1)?[0] & 1 != 0
            {
                return Err(locked(self.model.name));
            }
            // Kernel `scarlett2_sw_hw_change`: line-out = master, mute = the
            // mute button, then switch to SW. The level does not jump.
            let master = Self::s16(&self.get(transport, MASTER_VOLUME, 2)?, 0)?.clamp(-127, 0);
            let mute = u8::from(self.get(transport, DIM_MUTE, 2)?[0] != 0);
            for index in (0..2_u32).filter(|i| hw[*i as usize]) {
                self.set(
                    transport,
                    LINE_OUT_VOLUME + 2 * index,
                    &master.to_le_bytes(),
                    ACTIVATE_VOLUME,
                )?;
                self.set(transport, MUTE + index, &[mute], ACTIVATE_MUTE)?;
                self.set(transport, SW_HW_SWITCH + index, &[0], ACTIVATE_SW_HW)?;
            }
            if self.main_pair_hw(transport)?.iter().any(|hw| *hw) {
                return Err(locked(self.model.name));
            }
        }
        let db = db.clamp(MIN_DB as i16, 0);
        for index in 0..2_u32 {
            self.set(
                transport,
                LINE_OUT_VOLUME + 2 * index,
                &db.to_le_bytes(),
                ACTIVATE_VOLUME,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::usb_volume::tests::MockTransport;

    /// Builds a valid response packet.
    pub fn reply(cmd: u32, seq: u16, payload: &[u8]) -> Vec<u8> {
        encode(cmd, seq, payload)
    }

    #[test]
    fn worked_example_monitor_left_minus_20_db() {
        let payload = set_data_payload(LINE_OUT_VOLUME, &(-20_i16).to_le_bytes());
        assert_eq!(payload, [0x34, 0, 0, 0, 0x02, 0, 0, 0, 0xec, 0xff]);
        let seq = 7;
        let packet = encode(CMD_SET_DATA, seq, &payload);
        assert_eq!(
            &packet[..HEADER_LEN],
            &[0x01, 0x00, 0x80, 0x00, 0x0a, 0x00, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(&packet[HEADER_LEN..], &payload[..]);
        let activate = encode(CMD_DATA_CMD, seq + 1, &1_u32.to_le_bytes());
        assert_eq!(
            activate,
            [0x02, 0x00, 0x80, 0x00, 0x04, 0x00, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]
        );
    }

    #[test]
    fn validator_accepts_echo_and_rejects_each_fault() {
        let ok = reply(CMD_GET_DATA, 5, &[1, 2]);
        assert_eq!(validate(&ok, CMD_GET_DATA, 5, 2), Ok(&[1_u8, 2][..]));
        assert_eq!(
            validate(&ok[..17], CMD_GET_DATA, 5, 2),
            Err(PacketError::Short)
        );
        assert_eq!(
            validate(&ok, CMD_SET_DATA, 5, 2),
            Err(PacketError::Mismatch)
        );
        assert_eq!(
            validate(&ok, CMD_GET_DATA, 6, 2),
            Err(PacketError::Mismatch)
        );
        assert_eq!(validate(&ok, CMD_GET_DATA, 5, 1), Err(PacketError::Size));
        let mut error = ok.clone();
        error[8] = 9;
        assert_eq!(
            validate(&error, CMD_GET_DATA, 5, 2),
            Err(PacketError::Device(9))
        );
        let mut pad = ok.clone();
        pad[12] = 1;
        assert_eq!(
            validate(&pad, CMD_GET_DATA, 5, 2),
            Err(PacketError::Device(1))
        );
        // Init: a seq-1 request may come back as seq 0, but only seq 1.
        let zero = reply(CMD_INIT_1, 0, &[]);
        assert!(validate(&zero, CMD_INIT_1, 1, 0).is_ok());
        assert_eq!(
            validate(&zero, CMD_INIT_1, 2, 0),
            Err(PacketError::Mismatch)
        );
        assert!(PacketError::Mismatch.retryable() && PacketError::Short.retryable());
        assert!(!PacketError::Size.retryable() && !PacketError::Device(1).retryable());
    }

    #[test]
    fn level_db_tapers_over_integer_db() {
        assert_eq!(level_db(0.0), -127);
        assert_eq!(level_db(1.0), 0);
        assert_eq!(level_db(7.0), 0);
        assert_eq!(db_level(-127), 0.0);
        assert_eq!(db_level(0), 1.0);
        for db in -127..=0 {
            assert_eq!(level_db(db_level(db)), db);
        }
    }

    /// Simulated Scarlett2 config memory behind the mock transport.
    pub struct Sim {
        pub memory: Vec<u8>,
        pub pending: Option<Vec<u8>>,
        /// Number of RX attempts that return a stale packet before the real one.
        pub stale: usize,
        pub sticky_hw: bool,
        pub commands: Vec<(u32, Vec<u8>)>,
    }

    impl Sim {
        pub fn new() -> Self {
            Self {
                memory: vec![0; 0x100],
                pending: None,
                stale: 0,
                sticky_hw: false,
                commands: Vec::new(),
            }
        }

        pub fn handle(
            &mut self,
            request: &ControlRequest,
            data: &mut [u8],
        ) -> Result<usize, DeviceError> {
            match (request.bm_request_type, request.b_request) {
                (0xA1, 0) => Ok(data.len()),
                (0x21, 2) => {
                    let cmd = u32::from_le_bytes(data[0..4].try_into().unwrap());
                    let seq = u16::from_le_bytes([data[6], data[7]]);
                    let payload = data[HEADER_LEN..].to_vec();
                    self.commands.push((cmd, payload.clone()));
                    let body = match cmd {
                        CMD_INIT_2 => vec![0; INIT_2_RESPONSE],
                        CMD_GET_DATA => {
                            let offset =
                                u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                            let size =
                                u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
                            self.memory[offset..offset + size].to_vec()
                        }
                        CMD_SET_DATA => {
                            let offset =
                                u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                            let bytes = &payload[8..];
                            let locked = self.sticky_hw && offset == SW_HW_SWITCH as usize;
                            if !locked {
                                self.memory[offset..offset + bytes.len()].copy_from_slice(bytes);
                            }
                            Vec::new()
                        }
                        _ => Vec::new(),
                    };
                    let reply_seq = if cmd == CMD_INIT_1 { 0 } else { seq };
                    self.pending = Some(reply(cmd, reply_seq, &body));
                    Ok(data.len())
                }
                (0xA1, 3) => {
                    if self.stale > 0 {
                        self.stale -= 1;
                        let stale = reply(0xdead, 0, &vec![0; data.len() - HEADER_LEN]);
                        data.copy_from_slice(&stale);
                        return Ok(data.len());
                    }
                    let pending = self.pending.take().expect("RX without TX");
                    data[..pending.len()].copy_from_slice(&pending);
                    Ok(pending.len())
                }
                other => panic!("unexpected request {other:?}"),
            }
        }
    }

    fn sim_transport(sim: Sim) -> MockTransport<Sim> {
        MockTransport::new(sim, |sim, request, data| sim.handle(request, data))
    }

    fn set_offsets(sim: &Sim) -> Vec<u32> {
        sim.commands
            .iter()
            .filter(|(cmd, _)| *cmd == CMD_SET_DATA)
            .map(|(_, payload)| u32::from_le_bytes(payload[0..4].try_into().unwrap()))
            .collect()
    }

    #[test]
    fn init_sends_step0_pause_init1_init2_with_seq_one() {
        let mut transport = sim_transport(Sim::new());
        let mut device = Device::new(3, find_model(0x8203).unwrap());
        device.init(&mut transport).unwrap();
        let requests = &transport.requests;
        assert_eq!(
            (
                requests[0].bm_request_type,
                requests[0].b_request,
                requests[0].w_length
            ),
            (0xA1, 0, 24)
        );
        assert!(requests.iter().all(|r| r.w_index == 3 && r.w_value == 0));
        assert_eq!(transport.sleeps[0], Duration::from_millis(20));
        // INIT_1 and INIT_2 both go out with seq 1.
        let tx = requests.iter().filter(|r| r.b_request == 2).count();
        assert_eq!(tx, 2);
        assert_eq!(transport.payloads[1][6], 1);
        assert_eq!(transport.payloads[3][6], 1);
        assert_eq!(transport.payloads[3][0], 0x02);
        // RX wLength = header + expected reply (84 for INIT_2).
        assert_eq!(requests[4].w_length, 16 + 84);
        // A second init is a no-op.
        let count = transport.requests.len();
        device.init(&mut transport).unwrap();
        assert_eq!(transport.requests.len(), count);
    }

    #[test]
    fn rx_retries_on_stale_reply_with_backoff() {
        let mut sim = Sim::new();
        sim.memory[0x34..0x36].copy_from_slice(&(-30_i16).to_le_bytes());
        let mut transport = sim_transport(sim);
        let mut device = Device::new(0, find_model(0x8203).unwrap());
        device.init(&mut transport).unwrap();
        transport.state.stale = 3;
        transport.sleeps.clear();
        assert_eq!(device.read_db(&mut transport).unwrap(), -30);
        assert_eq!(
            transport.sleeps,
            vec![
                Duration::from_millis(5),
                Duration::from_millis(10),
                Duration::from_millis(20)
            ]
        );
    }

    #[test]
    fn rx_gives_up_after_the_backoff_budget() {
        let mut transport = sim_transport(Sim::new());
        let mut device = Device::new(0, find_model(0x8203).unwrap());
        device.init(&mut transport).unwrap();
        transport.state.stale = 100;
        transport.sleeps.clear();
        assert!(device.read_db(&mut transport).is_err());
        let total: Duration = transport.sleeps.iter().sum();
        assert!(total <= Duration::from_millis(500), "{total:?}");
        assert_eq!(transport.sleeps.len(), RX_BACKOFF_MS.len());
    }

    #[test]
    fn rx_device_error_is_final() {
        let mut transport = MockTransport::new(Sim::new(), |sim, request, data| {
            let length = sim.handle(request, data)?;
            if request.b_request == 3 {
                data[8] = 1; // error field
            }
            Ok(length)
        });
        let mut device = Device::new(0, find_model(0x8203).unwrap());
        assert!(device.init(&mut transport).is_err());
        assert!(transport.sleeps.len() == 1, "only the 20 ms init pause");
    }

    #[test]
    fn no_switch_model_reads_and_writes_line_out_only() {
        let mut sim = Sim::new();
        sim.memory[0x34..0x36].copy_from_slice(&(-10_i16).to_le_bytes());
        let mut transport = sim_transport(sim);
        let mut device = Device::new(0, find_model(0x8212).unwrap());
        assert_eq!(device.read_db(&mut transport).unwrap(), -10);
        device.write_db(&mut transport, -20).unwrap();
        assert_eq!(set_offsets(&transport.state), vec![0x34, 0x36]);
        assert_eq!(
            &transport.state.memory[0x34..0x38],
            &[0xec, 0xff, 0xec, 0xff]
        );
        // Index 2 untouched.
        assert_eq!(&transport.state.memory[0x38..0x3a], &[0, 0]);
        // Each SET_DATA is followed by DATA_CMD activate 1.
        let data_cmds: Vec<&Vec<u8>> = transport
            .state
            .commands
            .iter()
            .filter(|(cmd, _)| *cmd == CMD_DATA_CMD)
            .map(|(_, p)| p)
            .collect();
        assert_eq!(data_cmds, vec![&vec![1, 0, 0, 0], &vec![1, 0, 0, 0]]);
        assert_eq!(device.read_db(&mut transport).unwrap(), -20);
    }

    #[test]
    fn hw_mode_reads_master_and_switches_to_sw_without_a_jump() {
        let mut sim = Sim::new();
        let n = 10;
        sim.memory[0x66..0x66 + n].fill(1); // all outputs on the knob
        sim.memory[0x76..0x78].copy_from_slice(&(-25_i16).to_le_bytes());
        sim.memory[0x31] = 1; // mute button pressed
        sim.memory[0x32] = 0; // dim off
        sim.memory[0x34..0x36].copy_from_slice(&(-60_i16).to_le_bytes());
        let mut transport = sim_transport(sim);
        let mut device = Device::new(0, find_model(0x8215).unwrap());
        assert_eq!(device.read_db(&mut transport).unwrap(), -25);
        device.write_db(&mut transport, -12).unwrap();
        let state = &transport.state;
        // Line out 0 = master first (no jump), mute kept, switch to SW, then index 1, then levels.
        assert_eq!(
            set_offsets(state),
            vec![0x34, 0x5c, 0x66, 0x36, 0x5d, 0x67, 0x34, 0x36]
        );
        let activates: Vec<u8> = state
            .commands
            .iter()
            .filter(|(cmd, _)| *cmd == CMD_DATA_CMD)
            .map(|(_, p)| p[0])
            .collect();
        assert_eq!(activates, vec![1, 1, 3, 1, 1, 3, 1, 1]);
        let first_volume = state
            .commands
            .iter()
            .find(|(cmd, _)| *cmd == CMD_SET_DATA)
            .map(|(_, p)| i16::from_le_bytes([p[8], p[9]]));
        assert_eq!(first_volume, Some(-25));
        assert_eq!(
            &state.memory[0x5c..0x5e],
            &[1, 1],
            "mute follows the mute button"
        );
        assert_eq!(&state.memory[0x66..0x68], &[0, 0]);
        assert_eq!(state.memory[0x68], 1, "output 3 stays on HW");
        assert!(set_offsets(state).iter().all(|offset| *offset < 0x90));
        assert_eq!(device.read_db(&mut transport).unwrap(), -12);
    }

    #[test]
    fn locked_hw_switch_errors_before_writing_a_level() {
        let mut sim = Sim::new();
        sim.memory[0x66..0x68].fill(1);
        sim.sticky_hw = true;
        let mut transport = sim_transport(sim);
        let mut device = Device::new(0, find_model(0x8214).unwrap());
        let error = device.write_db(&mut transport, -6).unwrap_err();
        assert!(error.to_string().contains("Focusrite Control"), "{error}");
        // Only the no-jump switch writes went out; the -6 dB level was not written.
        let has_minus_six = transport
            .state
            .commands
            .iter()
            .filter(|(cmd, p)| *cmd == CMD_SET_DATA && p[0] == 0x34)
            .any(|(_, p)| i16::from_le_bytes([p[8], p[9]]) == -6);
        assert!(!has_minus_six);
    }

    #[test]
    fn speaker_switching_on_blocks_the_switch_without_any_write() {
        let mut sim = Sim::new();
        sim.memory[0x66..0x68].fill(1);
        sim.memory[0xa0] = 1;
        let mut transport = sim_transport(sim);
        let mut device = Device::new(0, find_model(0x8215).unwrap());
        assert!(device.write_db(&mut transport, -6).is_err());
        assert!(set_offsets(&transport.state).is_empty());
        // Models without speaker switching never read 0xa0.
        let mut sim = Sim::new();
        sim.memory[0x66..0x68].fill(1);
        sim.memory[0xa0] = 1;
        let mut transport = sim_transport(sim);
        let mut device = Device::new(0, find_model(0x8201).unwrap());
        device.write_db(&mut transport, -6).unwrap();
    }

    #[test]
    fn gen4_4i4_is_read_only() {
        let mut sim = Sim::new();
        sim.memory[0x32..0x34].copy_from_slice(&(-40_i16).to_le_bytes());
        let mut transport = sim_transport(sim);
        let mut device = Device::new(0, find_model(0x821a).unwrap());
        assert_eq!(device.read_db(&mut transport).unwrap(), -40);
        assert!(device.write_db(&mut transport, -10).is_err());
        assert!(set_offsets(&transport.state).is_empty());
    }

    #[test]
    fn writes_above_the_volume_block_are_refused() {
        let mut transport = sim_transport(Sim::new());
        let mut device = Device::new(0, find_model(0x8201).unwrap());
        device.init(&mut transport).unwrap();
        assert!(device.set(&mut transport, 0x9c, &[1], 1).is_err());
        assert!(device.set(&mut transport, 0x8f, &[0, 0], 1).is_err());
        assert!(set_offsets(&transport.state).is_empty());
    }
}
