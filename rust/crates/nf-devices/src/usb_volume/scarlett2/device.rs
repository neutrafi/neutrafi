//! Protocol state and transactions for one Scarlett2 device.

use super::encode;
use super::get_data_payload;
use super::io;
use super::request;
use super::set_data_payload;
use super::validate;
use super::DeviceError;
use super::Duration;
use super::Model;
use super::Transport;
use super::ACTIVATE_MUTE;
use super::ACTIVATE_SW_HW;
use super::ACTIVATE_VOLUME;
use super::CMD_DATA_CMD;
use super::CMD_GET_DATA;
use super::CMD_INIT_1;
use super::CMD_INIT_2;
use super::CMD_SET_DATA;
use super::DIM_MUTE;
use super::GEN4_MASTER_VOLUME;
use super::HEADER_LEN;
use super::INIT_2_RESPONSE;
use super::LINE_OUT_VOLUME;
use super::MASTER_VOLUME;
use super::MIN_DB;
use super::MONITOR_OTHER_ENABLE;
use super::MUTE;
use super::REQUEST_INIT;
use super::REQUEST_RX;
use super::REQUEST_TX;
use super::RX_BACKOFF_MS;
use super::STEP_0_LENGTH;
use super::SW_HW_SWITCH;
use super::WRITE_CEILING;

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

    pub(super) fn get(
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
    pub(super) fn set(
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
            return Err(DeviceError::Unsupported(format!(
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
