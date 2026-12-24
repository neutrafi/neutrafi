use super::db_to_level;
use super::decode;
use super::encode;
use super::parse_range;
use super::ControlRequest;
use super::DeviceError;
use super::Duration;
use super::Instant;
use super::Scale;
use super::Transport;
use super::VolumeRange;
use super::REQUEST_CUR;
use super::REQUEST_RANGE;
use super::REQUEST_TYPE_GET;
use super::REQUEST_TYPE_SET;
use super::UAC1_GET_CUR;
use super::UAC1_GET_MAX;
use super::UAC1_GET_MIN;
use super::{scarlett2, vendor};
// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

/// A UAC class node (Feature Unit volume or Audient extension node). Every
/// channel in `channels` gets the same value; the first one is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UacNode {
    pub entity: u8,
    pub selector: u8,
    pub channels: Vec<u8>,
    pub interface: u8,
    /// UAC2 uses CUR (0x01) for GET; UAC1 uses GET_CUR (0x81).
    pub uac2: bool,
    pub scale: Scale,
}

impl UacNode {
    /// GET_CUR (`write == false`) or SET_CUR (`write == true`) for one channel.
    /// wValue = selector << 8 | channel; wIndex = entity << 8 | interface.
    pub fn request(&self, channel: u8, write: bool) -> ControlRequest {
        let (bm_request_type, b_request) = match (write, self.uac2) {
            (true, _) => (REQUEST_TYPE_SET, REQUEST_CUR),
            (false, true) => (REQUEST_TYPE_GET, REQUEST_CUR),
            (false, false) => (REQUEST_TYPE_GET, UAC1_GET_CUR),
        };
        ControlRequest {
            bm_request_type,
            b_request,
            w_value: (u16::from(self.selector) << 8) | u16::from(channel),
            w_index: (u16::from(self.entity) << 8) | u16::from(self.interface),
            w_length: 2,
        }
    }

    pub(super) fn read_raw(&self, transport: &mut dyn Transport) -> Result<i16, DeviceError> {
        let mut data = [0_u8; 2];
        let length = transport.control(self.request(self.channels[0], false), &mut data)?;
        if length < data.len() {
            return Err(DeviceError::Io(
                "USB device returned a short volume reply".to_string(),
            ));
        }
        Ok(i16::from_le_bytes(data))
    }

    pub(super) fn read(&self, transport: &mut dyn Transport) -> Result<f32, DeviceError> {
        Ok(decode(self.scale, self.read_raw(transport)?))
    }

    pub(super) fn write(
        &self,
        transport: &mut dyn Transport,
        level: f32,
    ) -> Result<f32, DeviceError> {
        let raw = encode(self.scale, level)
            .ok_or_else(|| DeviceError::Invalid("volume level must be a finite number".into()))?;
        for channel in &self.channels {
            transport.control(self.request(*channel, true), &mut raw.to_le_bytes())?;
        }
        Ok(decode(self.scale, raw))
    }

    /// Range of the first channel: UAC2 RANGE, or UAC1 GET_MIN / GET_MAX.
    pub(super) fn range(&self, transport: &mut dyn Transport) -> Option<VolumeRange> {
        let channel = self.channels[0];
        if self.uac2 {
            let mut data = [0_u8; 64];
            let request = range_request(self.entity, self.selector, channel, self.interface);
            let length = transport.control(request, &mut data).ok()?;
            return parse_range(&data[..length.min(data.len())]);
        }
        let mut get = |b_request: u8| {
            let mut data = [0_u8; 2];
            let request = ControlRequest {
                b_request,
                ..self.request(channel, false)
            };
            let length = transport.control(request, &mut data).ok()?;
            (length == 2).then(|| i16::from_le_bytes(data))
        };
        let (min, max) = (get(UAC1_GET_MIN)?, get(UAC1_GET_MAX)?);
        (min < max).then_some(VolumeRange { min, max, res: 1 })
    }
}

/// UAC2 GET RANGE for one node and channel.
pub fn range_request(entity: u8, selector: u8, channel: u8, interface: u8) -> ControlRequest {
    ControlRequest {
        bm_request_type: REQUEST_TYPE_GET,
        b_request: REQUEST_RANGE,
        w_value: (u16::from(selector) << 8) | u16::from(channel),
        w_index: (u16::from(entity) << 8) | u16::from(interface),
        w_length: 64,
    }
}

/// One hardware volume control, by protocol.
#[derive(Clone, Debug)]
pub enum UsbVolumeControl {
    /// UAC Feature Unit (master or per-channel) or Audient monitor node.
    Uac(UacNode),
    /// Focusrite Scarlett2 config memory (Monitor L/R line-out volume).
    Scarlett2(scarlett2::Device),
    /// PreSonus Studio 1810c/1824c/1824 main pair. Write-only.
    PreSonus,
    /// TASCAM US-16x08 master. Write-only, paced 20 ms.
    Tascam,
    /// RME Babyface Pro FS (class-compliant) AN1/AN2 gain. Write-only.
    Rme,
}

impl UsbVolumeControl {
    /// True when the device answers a GET for the level. Readable controls
    /// are read before each write and read back after it.
    pub fn readback(&self) -> bool {
        matches!(self, Self::Uac(_) | Self::Scarlett2(_))
    }

    pub fn writable(&self) -> bool {
        !matches!(self, Self::Scarlett2(device) if device.model.read_only)
    }

    /// Minimum gap between writes to one device.
    pub fn write_interval(&self) -> Duration {
        match self {
            Self::Tascam => Duration::from_millis(20),
            _ => Duration::ZERO,
        }
    }

    /// The level, or None for a write-only control.
    pub fn read(&mut self, transport: &mut dyn Transport) -> Result<Option<f32>, DeviceError> {
        match self {
            Self::Uac(node) => node.read(transport).map(Some),
            Self::Scarlett2(device) => device
                .read_db(transport)
                .map(|db| Some(scarlett2::db_level(db))),
            Self::PreSonus | Self::Tascam | Self::Rme => Ok(None),
        }
    }

    /// Writes a 0..1 level. Returns the level the device should now hold
    /// (after the control's quantisation).
    pub fn write(&mut self, transport: &mut dyn Transport, level: f32) -> Result<f32, DeviceError> {
        let level = level.clamp(0.0, 1.0);
        match self {
            Self::Uac(node) => node.write(transport, level),
            Self::Scarlett2(device) => {
                let db = scarlett2::level_db(level);
                device.write_db(transport, db)?;
                Ok(scarlett2::db_level(db))
            }
            Self::PreSonus => {
                let gain = vendor::presonus_raw(level);
                for side in 0..2 {
                    let mut packet = vendor::presonus_packet(side, gain);
                    transport.control(vendor::presonus_request(), &mut packet)?;
                }
                Ok(level)
            }
            Self::Tascam => {
                let db = vendor::tascam_db(level);
                let mut packet = vendor::tascam_packet(db);
                transport.control(vendor::tascam_request(), &mut packet)?;
                Ok(db_to_level(f64::from(db), vendor::TASCAM_MIN_DB))
            }
            Self::Rme => {
                let gain = vendor::rme_raw(level);
                for index in vendor::RME_MAIN_PAIR {
                    transport.control(vendor::rme_request(index, gain), &mut [])?;
                }
                Ok(level)
            }
        }
    }
}

/// A resolved control plus per-device session state: the last written level
/// (the only level a write-only device has) and write pacing.
#[derive(Debug)]
pub struct ControlSession {
    pub control: UsbVolumeControl,
    last_level: Option<f32>,
    last_write: Option<Instant>,
}

impl ControlSession {
    pub fn new(control: UsbVolumeControl) -> Self {
        Self {
            control,
            last_level: None,
            last_write: None,
        }
    }

    pub fn writable(&self) -> bool {
        self.control.writable()
    }

    /// The device level. Write-only devices report the last level written in
    /// this session, or 0.0 before the first write: never unity, so the
    /// first relative change can only produce a quiet level.
    pub fn level(&mut self, transport: &mut dyn Transport) -> Result<f32, DeviceError> {
        Ok(match self.control.read(transport)? {
            Some(level) => level,
            None => self.last_level.unwrap_or(0.0),
        })
    }

    /// Whether [`level`](Self::level) is one the device holds: it can be read, or
    /// was written in this session.
    pub fn knows_level(&self) -> bool {
        self.control.readback() || self.last_level.is_some()
    }

    /// Writes a level and returns the level now held. Readable controls must
    /// answer a read first and are verified by read-back. Any transfer error
    /// is returned; no other control is tried.
    pub fn set_level(
        &mut self,
        transport: &mut dyn Transport,
        level: f32,
    ) -> Result<f32, DeviceError> {
        if !level.is_finite() {
            return Err(DeviceError::Invalid(
                "volume level must be a finite number".to_string(),
            ));
        }
        if !self.writable() {
            return Err(DeviceError::Unsupported(
                "this device's monitor level is read-only over USB".to_string(),
            ));
        }
        let level = level.clamp(0.0, 1.0);
        let readback = self.control.readback();
        if readback {
            self.control.read(transport)?;
        }
        let wait = pace(
            self.last_write,
            Instant::now(),
            self.control.write_interval(),
        );
        if !wait.is_zero() {
            transport.sleep(wait);
        }
        let result = self.control.write(transport, level);
        self.last_write = Some(Instant::now());
        let expected = result?;
        let held = if readback {
            let observed = self.control.read(transport)?.unwrap_or(expected);
            if (observed - expected).abs() > 0.02_f32.max(expected * 0.02) {
                return Err(DeviceError::Io(format!(
                    "USB device kept {:.1}% after a write to {:.1}%",
                    observed * 100.0,
                    expected * 100.0
                )));
            }
            observed
        } else {
            expected
        };
        self.last_level = Some(held);
        Ok(held)
    }
}

/// How long to wait before the next write so writes stay `interval` apart.
pub fn pace(last: Option<Instant>, now: Instant, interval: Duration) -> Duration {
    last.map_or(Duration::ZERO, |last| {
        interval.saturating_sub(now.saturating_duration_since(last))
    })
}
