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

mod scarlett2;
mod vendor;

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

// ---------------------------------------------------------------------------
// Level mapping
// ---------------------------------------------------------------------------

/// Shared perceptual taper for every dB-scaled control
/// (`-128 + 128 * sqrt(position)`):
/// `dB = min_db * (1 - sqrt(level))`. Level 0 is `min_db`, level 1 is 0 dB;
/// nothing ever maps above 0 dB.
pub fn level_to_db(level: f32, min_db: f64) -> f64 {
    let level = f64::from(level.clamp(0.0, 1.0));
    min_db * (1.0 - level.sqrt())
}

/// Inverse of [`level_to_db`], clamped to 0..1.
pub fn db_to_level(db: f64, min_db: f64) -> f32 {
    if min_db >= 0.0 {
        return if db >= 0.0 { 1.0 } else { 0.0 };
    }
    let root = (1.0 - db / min_db).clamp(0.0, 1.0);
    (root * root) as f32
}

/// How a raw 16-bit control value maps to a 0..1 level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// Audient monitor node: `raw = (int16)(-32768 + 32767 * level)`. Kept
    /// linear because the user's own tool writes the node this way.
    VendorLinear,
    /// Signed 1/256 dB (UAC Feature Unit). Tapered over `min..0 dB`; `max`
    /// above 0 dB is never used.
    Decibel { min: i16, max: i16 },
}

/// Level (0..1) to raw control value. None for a non-finite level.
/// Out-of-range levels clamp to 0..1.
pub fn encode(scale: Scale, level: f32) -> Option<i16> {
    if !level.is_finite() {
        return None;
    }
    let level = level.clamp(0.0, 1.0);
    Some(match scale {
        // Truncating cast on purpose: matches the `(int16)` the reference tool uses.
        Scale::VendorLinear => (-32768.0 + 32767.0 * f64::from(level)) as i16,
        Scale::Decibel { min, max } => {
            if level <= 0.0 {
                min
            } else {
                let db = level_to_db(level, f64::from(min) / 256.0);
                ((db * 256.0).round() as i16).max(min).min(max.min(0))
            }
        }
    })
}

/// Raw control value to level (0..1).
pub fn decode(scale: Scale, raw: i16) -> f32 {
    match scale {
        Scale::VendorLinear => ((f64::from(raw) + 32768.0) / 32767.0).clamp(0.0, 1.0) as f32,
        Scale::Decibel { min, .. } => {
            if raw <= min {
                0.0
            } else {
                db_to_level(f64::from(raw) / 256.0, f64::from(min) / 256.0)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Descriptor parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Input,
    Output,
    Feature,
    /// Mixer, selector, processing, extension, clock and other units.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub id: u8,
    pub kind: UnitKind,
    pub sources: Vec<u8>,
    /// Terminals only: `wTerminalType`.
    pub terminal_type: Option<u16>,
    /// Feature units only: channel 0 advertises a volume control.
    pub master_volume: bool,
    /// Feature units only: logical channels (1..n) that advertise volume.
    pub channel_volumes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Topology {
    pub audio_control_interface: u8,
    pub is_uac2: bool,
    /// First interface with bInterfaceClass 0xFF, alternate setting 0.
    pub vendor_interface: Option<u8>,
    pub units: Vec<Unit>,
}

/// GET RANGE result for a volume control, raw signed 1/256 dB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeRange {
    pub min: i16,
    pub max: i16,
    pub res: i16,
}

/// Parses a raw configuration descriptor. Corrupt or truncated records stop
/// the walk; they never panic or loop.
pub fn parse_topology(bytes: &[u8]) -> Topology {
    let mut topology = Topology {
        audio_control_interface: 0,
        is_uac2: false,
        vendor_interface: None,
        units: Vec::new(),
    };
    let mut saw_audio_control = false;
    let mut in_audio_control = false;
    let mut offset = 0;
    let mut records = 0;
    while offset < bytes.len() && records < MAX_RECORDS {
        let length = usize::from(bytes[offset]);
        if length < 2 || length > bytes.len() - offset {
            break;
        }
        let record = &bytes[offset..offset + length];
        records += 1;
        match record[1] {
            0x04 if length >= 9 => {
                in_audio_control = record[5] == 0x01 && record[6] == 0x01;
                if in_audio_control && !saw_audio_control {
                    saw_audio_control = true;
                    topology.audio_control_interface = record[2];
                    topology.is_uac2 = record[7] == 0x20;
                }
                if record[5] == 0xFF && record[3] == 0 && topology.vendor_interface.is_none() {
                    topology.vendor_interface = Some(record[2]);
                }
            }
            0x04 => in_audio_control = false,
            0x24 if in_audio_control && length >= 3 => {
                if let Some(unit) = parse_unit(record, topology.is_uac2) {
                    topology.units.push(unit);
                }
            }
            _ => {}
        }
        offset += length;
    }
    topology
}

fn parse_unit(record: &[u8], is_uac2: bool) -> Option<Unit> {
    let length = record.len();
    let unit = |id: u8, kind: UnitKind, sources: Vec<u8>| Unit {
        id,
        kind,
        sources,
        terminal_type: None,
        master_volume: false,
        channel_volumes: Vec::new(),
    };
    match record[2] {
        // INPUT_TERMINAL: bTerminalID@3, wTerminalType@4-5.
        0x02 if length >= 4 => Some(Unit {
            terminal_type: terminal_type(record),
            ..unit(record[3], UnitKind::Input, Vec::new())
        }),
        // OUTPUT_TERMINAL: bTerminalID@3, wTerminalType@4-5, bSourceID@7.
        0x03 if length >= 4 => Some(Unit {
            terminal_type: terminal_type(record),
            ..unit(
                record[3],
                UnitKind::Output,
                record.get(7).map(|id| vec![*id]).unwrap_or_default(),
            )
        }),
        // Mixer, selector, processing, clock selector, extension (UAC1 and UAC2).
        0x04 | 0x05 | 0x07 | 0x08 | 0x09 | 0x0B => {
            pinned(record).map(|(id, sources)| unit(id, UnitKind::Other, sources))
        }
        // CLOCK_SOURCE: no pins.
        0x0A if length >= 4 => Some(unit(record[3], UnitKind::Other, Vec::new())),
        // CLOCK_MULTIPLIER / SAMPLE_RATE_CONVERTER: bUnitID@3, bSourceID@4.
        0x0C | 0x0D if length >= 4 => Some(unit(
            record[3],
            UnitKind::Other,
            record.get(4).map(|id| vec![*id]).unwrap_or_default(),
        )),
        0x06 if length >= 4 => Some(feature_unit(record, is_uac2)),
        _ => None,
    }
}

fn terminal_type(record: &[u8]) -> Option<u16> {
    (record.len() >= 6).then(|| u16::from_le_bytes([record[4], record[5]]))
}

/// bUnitID@3, bNrInPins@4, baSourceID@5.. (sources that do not fit are dropped).
fn pinned(record: &[u8]) -> Option<(u8, Vec<u8>)> {
    if record.len() < 4 {
        return None;
    }
    let pins = record.get(4).map_or(0, |count| usize::from(*count));
    let sources = if pins > 0 && record.len() >= 5 + pins {
        record[5..5 + pins].to_vec()
    } else {
        Vec::new()
    };
    Some((record[3], sources))
}

fn feature_unit(record: &[u8], is_uac2: bool) -> Unit {
    let length = record.len();
    // (mute, volume) per entry; entry 0 is the master channel.
    let entries: Vec<(bool, bool)> = if is_uac2 {
        // UAC2: bmaControls(i) is 4 bytes at 5 + 4*i, no bControlSize.
        let count = length.saturating_sub(6) / 4;
        (0..count)
            .map(|i| {
                let at = 5 + 4 * i;
                let bits = u32::from_le_bytes([
                    record[at],
                    record[at + 1],
                    record[at + 2],
                    record[at + 3],
                ]);
                ((bits & 0b11) != 0, ((bits >> 2) & 0b11) != 0)
            })
            .collect()
    } else if length >= 7 && record[5] >= 1 {
        // UAC1: bControlSize n@5, then (ch+1) entries of n bytes at 6 + i*n.
        // Only the first byte of each entry is read: bit 0 mute, bit 1 volume.
        let size = usize::from(record[5]);
        (0..(length - 7) / size)
            .map(|i| {
                let bits = record[6 + i * size];
                ((bits & 0b01) != 0, (bits & 0b10) != 0)
            })
            .collect()
    } else {
        Vec::new()
    };
    let master_volume = entries.first().is_some_and(|entry| entry.1);
    let channel_volumes = entries
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, entry)| entry.1)
        .filter_map(|(index, _)| u8::try_from(index).ok())
        .collect();
    Unit {
        id: record[3],
        kind: UnitKind::Feature,
        sources: record.get(4).map(|id| vec![*id]).unwrap_or_default(),
        terminal_type: None,
        master_volume,
        channel_volumes,
    }
}

/// Breadth-first walk with a visited set, so cycles and fan-out terminate.
fn walk(start: Vec<u8>, next: impl Fn(u8) -> Vec<u8>) -> Vec<u8> {
    let mut pending = start;
    let mut seen = Vec::new();
    while let Some(id) = pending.pop() {
        if !seen.contains(&id) {
            seen.push(id);
            pending.extend(next(id));
        }
    }
    seen
}

impl Topology {
    fn unit(&self, id: u8) -> Option<&Unit> {
        self.units.iter().find(|unit| unit.id == id)
    }

    /// Unit IDs on the playback path: downstream of a USB-Streaming input
    /// terminal and upstream of an external output terminal. Capture paths
    /// and input-monitoring branches (microphone to speaker) are excluded.
    pub fn playback_path(&self) -> Vec<u8> {
        let terminals = |kind: UnitKind, wanted: &dyn Fn(u16) -> bool| -> Vec<u8> {
            self.units
                .iter()
                .filter(|unit| unit.kind == kind && unit.terminal_type.is_some_and(wanted))
                .map(|unit| unit.id)
                .collect()
        };
        let upstream = walk(
            terminals(UnitKind::Output, &|t| {
                EXTERNAL_OUTPUT_TERMINALS.contains(&t)
            }),
            |id| {
                self.unit(id)
                    .map(|unit| unit.sources.clone())
                    .unwrap_or_default()
            },
        );
        let downstream = walk(
            terminals(UnitKind::Input, &|t| t == USB_STREAMING_TERMINAL),
            |id| {
                self.units
                    .iter()
                    .filter(|unit| unit.sources.contains(&id))
                    .map(|unit| unit.id)
                    .collect()
            },
        );
        upstream
            .into_iter()
            .filter(|id| downstream.contains(id))
            .collect()
    }
}

/// Parses a GET RANGE response (`wNumSubRanges`, then MIN/MAX/RES triples,
/// all little-endian). Returns the envelope of all sub-ranges.
pub fn parse_range(bytes: &[u8]) -> Option<VolumeRange> {
    let count = usize::from(u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?]));
    let field = |at: usize| Some(i16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    let mut range: Option<VolumeRange> = None;
    for index in 0..count {
        let at = 2 + index * 6;
        let (min, max, res) = (field(at)?, field(at + 2)?, field(at + 4)?);
        range = Some(match range {
            None => VolumeRange { min, max, res },
            Some(seen) => VolumeRange {
                min: seen.min.min(min),
                max: seen.max.max(max),
                res: seen.res,
            },
        });
    }
    range.filter(|range| range.min < range.max)
}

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

    fn read_raw(&self, transport: &mut dyn Transport) -> Result<i16, DeviceError> {
        let mut data = [0_u8; 2];
        let length = transport.control(self.request(self.channels[0], false), &mut data)?;
        if length < data.len() {
            return Err(DeviceError::Io(
                "USB device returned a short volume reply".to_string(),
            ));
        }
        Ok(i16::from_le_bytes(data))
    }

    fn read(&self, transport: &mut dyn Transport) -> Result<f32, DeviceError> {
        Ok(decode(self.scale, self.read_raw(transport)?))
    }

    fn write(&self, transport: &mut dyn Transport, level: f32) -> Result<f32, DeviceError> {
        let raw = encode(self.scale, level)
            .ok_or_else(|| DeviceError::Invalid("volume level must be a finite number".into()))?;
        for channel in &self.channels {
            transport.control(self.request(*channel, true), &mut raw.to_le_bytes())?;
        }
        Ok(decode(self.scale, raw))
    }

    /// Range of the first channel: UAC2 RANGE, or UAC1 GET_MIN / GET_MAX.
    fn range(&self, transport: &mut dyn Transport) -> Option<VolumeRange> {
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
            return Err(DeviceError::NotSupported(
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

// ---------------------------------------------------------------------------
// Selection
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    /// Audient iD monitor node (entity 0x36, selector 0x12). Unconfirmed
    /// models must answer GET_CUR at resolve time.
    AudientId {
        confirmed: bool,
    },
    /// Audient EVO Feature Unit 0x0a, channels 1+2, -96..0 dB.
    AudientEvo {
        confirmed: bool,
    },
    /// Scarlett 1st Gen: FU 0x0a master, -128..+6 dB (capped at 0).
    Scarlett1,
    PreSonus,
    Tascam,
    Rme,
}

#[derive(Clone, Copy, Debug)]
struct Model {
    vendor_id: u16,
    product_id: u16,
    family: Family,
}

const AUDIENT: u16 = 0x2708;
const FOCUSRITE: u16 = 0x1235;
const PRESONUS: u16 = 0x194f;

const fn row(vendor_id: u16, product_id: u16, family: Family) -> Model {
    Model {
        vendor_id,
        product_id,
        family,
    }
}

/// Families matched by VID:PID (Scarlett2 models live in `scarlett2::MODELS`).
const MODELS: &[Model] = &[
    row(AUDIENT, 0x0002, Family::AudientId { confirmed: true }), // iD14
    row(AUDIENT, 0x0008, Family::AudientId { confirmed: true }), // iD14 MkII
    row(AUDIENT, 0x000d, Family::AudientId { confirmed: true }), // iD24
    row(AUDIENT, 0x0001, Family::AudientId { confirmed: false }), // iD22
    row(AUDIENT, 0x0003, Family::AudientId { confirmed: false }), // iD4
    row(AUDIENT, 0x0005, Family::AudientId { confirmed: false }), // iD44
    row(AUDIENT, 0x0009, Family::AudientId { confirmed: false }), // iD4 MkII
    row(AUDIENT, 0x000b, Family::AudientId { confirmed: false }), // iD44 MkII
    row(AUDIENT, 0x0012, Family::AudientId { confirmed: false }), // iD48
    row(AUDIENT, 0x0006, Family::AudientEvo { confirmed: true }), // EVO 4
    row(AUDIENT, 0x0007, Family::AudientEvo { confirmed: false }), // EVO 8
    row(FOCUSRITE, 0x8012, Family::Scarlett1),                   // 6i6
    row(FOCUSRITE, 0x8002, Family::Scarlett1),                   // 8i6
    row(FOCUSRITE, 0x8004, Family::Scarlett1),                   // 18i6
    row(FOCUSRITE, 0x8014, Family::Scarlett1),                   // 18i8
    row(FOCUSRITE, 0x800c, Family::Scarlett1),                   // 18i20
    row(PRESONUS, 0x010c, Family::PreSonus),                     // Studio 1810c
    row(PRESONUS, 0x010d, Family::PreSonus),                     // Studio 1824c
    row(PRESONUS, 0x0107, Family::PreSonus),                     // Studio 1824
    row(0x0644, 0x8047, Family::Tascam),                         // US-16x08
    row(0x2a39, 0x3fb0, Family::Rme),                            // Babyface Pro FS (CC)
];

/// Chooses the control for a device. Order: the family named by VID:PID
/// (with its descriptor checks and probes); else the first playback-path
/// Feature Unit with a master volume; else the first with volume on
/// channels 1 and 2. Probes are reads only. None means software volume.
pub fn resolve(
    vendor_id: u16,
    product_id: u16,
    descriptor: &[u8],
    transport: &mut dyn Transport,
) -> Option<UsbVolumeControl> {
    let topology = parse_topology(descriptor);
    family_control(vendor_id, product_id, &topology, transport)
        .or_else(|| feature_unit_control(&topology, transport))
}

fn family_control(
    vendor_id: u16,
    product_id: u16,
    topology: &Topology,
    transport: &mut dyn Transport,
) -> Option<UsbVolumeControl> {
    if vendor_id == FOCUSRITE {
        if let Some(model) = scarlett2::find_model(product_id) {
            let interface = topology.vendor_interface?;
            return Some(UsbVolumeControl::Scarlett2(scarlett2::Device::new(
                interface, model,
            )));
        }
    }
    let family = MODELS
        .iter()
        .find(|model| model.vendor_id == vendor_id && model.product_id == product_id)?
        .family;
    let has_unit = |id: u8| topology.unit(id).is_some();
    let node = |entity, selector, channels: &[u8], scale| UacNode {
        entity,
        selector,
        channels: channels.to_vec(),
        interface: topology.audio_control_interface,
        uac2: topology.is_uac2,
        scale,
    };
    let probed = |node: UacNode, confirmed: bool, transport: &mut dyn Transport| {
        (confirmed || node.read_raw(transport).is_ok()).then_some(UsbVolumeControl::Uac(node))
    };
    match family {
        Family::AudientId { confirmed } if has_unit(0x36) => {
            // Interface 0 and UAC2 CUR, exactly as the verified reference tool.
            let node = UacNode {
                interface: 0,
                uac2: true,
                ..node(0x36, 0x12, &[0], Scale::VendorLinear)
            };
            probed(node, confirmed, transport)
        }
        Family::AudientEvo { confirmed } if has_unit(0x0a) => {
            let scale = Scale::Decibel {
                min: DEFAULT_MIN_RAW,
                max: 0,
            };
            probed(
                node(0x0a, FU_VOLUME_SELECTOR, &[1, 2], scale),
                confirmed,
                transport,
            )
        }
        // Hard-coded: the kernel notes descriptor discovery is not feasible.
        Family::Scarlett1 => {
            let scale = Scale::Decibel {
                min: i16::MIN,
                max: 6 * 256,
            };
            Some(UsbVolumeControl::Uac(node(
                0x0a,
                FU_VOLUME_SELECTOR,
                &[0],
                scale,
            )))
        }
        Family::PreSonus => Some(UsbVolumeControl::PreSonus),
        Family::Tascam => Some(UsbVolumeControl::Tascam),
        Family::Rme => Some(UsbVolumeControl::Rme),
        Family::AudientId { .. } | Family::AudientEvo { .. } => None,
    }
}

fn feature_unit_control(
    topology: &Topology,
    transport: &mut dyn Transport,
) -> Option<UsbVolumeControl> {
    let path = topology.playback_path();
    let mut features: Vec<&Unit> = topology
        .units
        .iter()
        .filter(|unit| unit.kind == UnitKind::Feature && path.contains(&unit.id))
        .collect();
    features.sort_by_key(|unit| unit.id);
    let masters = features
        .iter()
        .filter(|unit| unit.master_volume)
        .map(|unit| (unit.id, vec![0]));
    let pairs = features
        .iter()
        .filter(|unit| {
            !unit.master_volume
                && unit.channel_volumes.contains(&1)
                && unit.channel_volumes.contains(&2)
        })
        .map(|unit| (unit.id, vec![1, 2]));
    masters
        .chain(pairs)
        .find_map(|(entity, channels): (u8, Vec<u8>)| {
            let mut node = UacNode {
                entity,
                selector: FU_VOLUME_SELECTOR,
                channels,
                interface: topology.audio_control_interface,
                uac2: topology.is_uac2,
                scale: Scale::Decibel {
                    min: DEFAULT_MIN_RAW,
                    max: 0,
                },
            };
            match node.range(transport) {
                Some(range) if range.min < 0 => {
                    node.scale = Scale::Decibel {
                        min: range.min,
                        max: range.max,
                    }
                }
                // No usable range: keep -96..0 dB only if the node answers GET_CUR.
                _ => {
                    node.read_raw(transport).ok()?;
                }
            }
            Some(UsbVolumeControl::Uac(node))
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    fn env_cases(default: u32) -> u32 {
        std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    fn mutated_descriptor(seed: Vec<u8>) -> impl Strategy<Value = Vec<u8>> {
        (
            any::<usize>(),
            any::<u8>(),
            any::<bool>(),
            prop::collection::vec(any::<u8>(), 0..=8),
        )
            .prop_map(move |(at, byte, truncate, extra)| {
                let mut bytes = seed.clone();
                if !bytes.is_empty() {
                    let index = at % bytes.len();
                    bytes[index] ^= byte;
                }
                if truncate {
                    let cut = at % (bytes.len() + 1);
                    bytes.truncate(cut);
                }
                let index = at % (bytes.len() + 1);
                bytes.splice(index..index, extra);
                bytes
            })
    }

    /// Audient iD14 MKII configuration descriptor: UAC2, AC interface 0,
    /// Feature Unit 12 (no master, channels 1..4 volume), Extension Unit 54
    /// (0x36) = monitor node, wExtensionCode 0x0001.
    fn id14_descriptor() -> Vec<u8> {
        let mut records: Vec<Vec<u8>> = vec![
            vec![9, 0x02, 0x00, 0x00, 5, 1, 0, 0x80, 0x32],
            vec![8, 0x0B, 0, 3, 0x01, 0x01, 0x20, 0],
            vec![9, 0x04, 0, 0, 0, 0x01, 0x01, 0x20, 0],
            vec![9, 0x24, 0x01, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00],
            vec![13, 0x24, 0x02, 1, 0x01, 0x01, 0, 1, 2, 0x03, 0x00, 0, 0],
            vec![13, 0x24, 0x02, 2, 0x02, 0x01, 0, 1, 2, 0x03, 0x00, 0, 0],
            vec![13, 0x24, 0x04, 60, 2, 1, 2, 0, 0, 2, 0x03, 0x00, 0],
            vec![
                14, 0x24, 0x09, 55, 1, 60, 0x02, 0x00, 2, 0x03, 0x00, 1, 0, 0,
            ],
            vec![
                14, 0x24, 0x09, 54, 1, 55, 0x01, 0x00, 2, 0x03, 0x00, 1, 0, 0,
            ],
            vec![
                26, 0x24, 0x06, 12, 54, 0, 0, 0, 0, 0x0C, 0, 0, 0, 0x0C, 0, 0, 0, 0x0C, 0, 0, 0,
                0x0C, 0, 0, 0, 0,
            ],
            vec![14, 0x24, 0x06, 10, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![12, 0x24, 0x03, 20, 0x01, 0x03, 0, 10, 0, 0, 0, 0],
            vec![9, 0x04, 1, 0, 0, 0x01, 0x02, 0x20, 0],
            vec![9, 0x04, 3, 0, 1, 0x03, 0x00, 0x00, 0],
            vec![7, 0x05, 0x81, 0x03, 8, 0, 10],
            vec![9, 0x04, 4, 0, 0, 0xFE, 0x01, 0x01, 0],
        ];
        let mut blob: Vec<u8> = records.drain(..).flatten().collect();
        let total = blob.len() as u16;
        blob[2..4].copy_from_slice(&total.to_le_bytes());
        blob
    }

    /// UAC1 AC interface. Playback: USB-Streaming input 3 -> Feature Unit 7
    /// (bControlSize 2: master mute+volume, channel 1 volume) -> Speaker 9.
    /// Capture: microphone 4 -> Feature Unit 6 (master volume) -> USB-Streaming
    /// output 5. FU 6 has the lower ID and must never be chosen.
    fn uac1_descriptor() -> Vec<u8> {
        let mut blob: Vec<u8> = vec![9, 0x02, 0x00, 0x00, 2, 1, 0, 0x80, 0x32];
        blob.extend([9, 0x04, 0, 0, 0, 0x01, 0x01, 0x00, 0x00]);
        blob.extend([9, 0x24, 0x01, 0x00, 0x01, 0x09, 0x00, 0x00, 0x00]);
        blob.extend([12, 0x24, 0x02, 3, 0x01, 0x01, 0, 2, 3, 0, 0, 0]);
        blob.extend([12, 0x24, 0x03, 9, 0x01, 0x03, 0, 7, 0, 0, 0, 0]);
        blob.extend([
            13, 0x24, 0x06, 7, 3, 2, 0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
        ]);
        blob.extend([12, 0x24, 0x02, 4, 0x01, 0x02, 0, 1, 0, 0, 0, 0]);
        blob.extend([9, 0x24, 0x06, 6, 4, 1, 0x03, 0x02, 0]);
        blob.extend([9, 0x24, 0x03, 5, 0x01, 0x01, 0, 6, 0]);
        blob
    }

    /// Scripted transport: `handler` answers each request; every request,
    /// the data it carried and every sleep are recorded.
    pub struct MockTransport<S> {
        pub state: S,
        handler: fn(&mut S, &ControlRequest, &mut [u8]) -> Result<usize, DeviceError>,
        pub requests: Vec<ControlRequest>,
        pub payloads: Vec<Vec<u8>>,
        pub sleeps: Vec<Duration>,
    }

    impl<S> MockTransport<S> {
        pub fn new(
            state: S,
            handler: fn(&mut S, &ControlRequest, &mut [u8]) -> Result<usize, DeviceError>,
        ) -> Self {
            Self {
                state,
                handler,
                requests: Vec::new(),
                payloads: Vec::new(),
                sleeps: Vec::new(),
            }
        }

        fn writes(&self) -> Vec<(ControlRequest, Vec<u8>)> {
            self.requests
                .iter()
                .zip(&self.payloads)
                .filter(|(request, _)| request.bm_request_type & 0x80 == 0)
                .map(|(request, data)| (*request, data.clone()))
                .collect()
        }
    }

    impl<S> Transport for MockTransport<S> {
        fn control(
            &mut self,
            request: ControlRequest,
            data: &mut [u8],
        ) -> Result<usize, DeviceError> {
            self.requests.push(request);
            self.payloads.push(data.to_vec());
            (self.handler)(&mut self.state, &request, data)
        }

        fn sleep(&mut self, duration: Duration) {
            self.sleeps.push(duration);
        }
    }

    /// A UAC device: answers GET_CUR with `cur` (and stores SET_CUR there),
    /// RANGE/MIN/MAX from `range`. None means the request stalls.
    #[derive(Default)]
    pub struct Uac {
        pub cur: Option<i16>,
        pub range: Option<(i16, i16)>,
        /// SET_CUR is accepted but ignored (a device that does not apply it).
        pub ignore_set: bool,
    }

    fn stall() -> DeviceError {
        DeviceError::Io("stalled".to_string())
    }

    fn uac_handler(
        uac: &mut Uac,
        request: &ControlRequest,
        data: &mut [u8],
    ) -> Result<usize, DeviceError> {
        let put = |data: &mut [u8], value: i16| {
            data[..2].copy_from_slice(&value.to_le_bytes());
            Ok(2)
        };
        match (request.bm_request_type, request.b_request) {
            (0x21, 0x01) => {
                uac.cur.ok_or_else(stall)?;
                if !uac.ignore_set {
                    uac.cur = Some(i16::from_le_bytes([data[0], data[1]]));
                }
                Ok(2)
            }
            (0xA1, 0x01) | (0xA1, 0x81) => put(data, uac.cur.ok_or_else(stall)?),
            (0xA1, 0x82) => put(data, uac.range.ok_or_else(stall)?.0),
            (0xA1, 0x83) => put(data, uac.range.ok_or_else(stall)?.1),
            (0xA1, 0x02) => {
                let (min, max) = uac.range.ok_or_else(stall)?;
                let mut reply = vec![1, 0];
                reply.extend(min.to_le_bytes());
                reply.extend(max.to_le_bytes());
                reply.extend(256_i16.to_le_bytes());
                data[..8].copy_from_slice(&reply);
                Ok(8)
            }
            _ => Err(stall()),
        }
    }

    fn uac(cur: Option<i16>, range: Option<(i16, i16)>) -> MockTransport<Uac> {
        MockTransport::new(
            Uac {
                cur,
                range,
                ignore_set: false,
            },
            uac_handler,
        )
    }

    /// Accepts every write, stalls every read.
    fn write_only() -> MockTransport<()> {
        MockTransport::new((), |_, request, data| {
            if request.bm_request_type & 0x80 != 0 {
                Err(stall())
            } else {
                Ok(data.len())
            }
        })
    }

    fn uac_control(control: &Option<UsbVolumeControl>) -> &UacNode {
        match control {
            Some(UsbVolumeControl::Uac(node)) => node,
            other => panic!("expected a UAC control, got {other:?}"),
        }
    }

    #[test]
    fn uac2_topology_finds_units_and_feature_volumes() {
        let topology = parse_topology(&id14_descriptor());
        assert!(topology.is_uac2);
        assert_eq!(topology.audio_control_interface, 0);
        assert_eq!(topology.units.len(), 8);

        let fu12 = topology.units.iter().find(|u| u.id == 12).unwrap();
        assert_eq!(fu12.kind, UnitKind::Feature);
        assert_eq!(fu12.sources, vec![54]);
        assert!(!fu12.master_volume);
        assert_eq!(fu12.channel_volumes, vec![1, 2, 3, 4]);

        let fu10 = topology.units.iter().find(|u| u.id == 10).unwrap();
        assert!(!fu10.master_volume);
        assert!(fu10.channel_volumes.is_empty());

        let xu54 = topology.units.iter().find(|u| u.id == 54).unwrap();
        assert_eq!(xu54.kind, UnitKind::Other);
        assert_eq!(xu54.sources, vec![55]);
    }

    #[test]
    fn terminals_and_pinned_units_are_classified() {
        let topology = parse_topology(&id14_descriptor());
        let find = |id| topology.units.iter().find(|u| u.id == id).unwrap();
        assert_eq!(find(1).kind, UnitKind::Input);
        assert_eq!(find(1).terminal_type, Some(0x0101));
        assert_eq!(find(20).kind, UnitKind::Output);
        assert_eq!(find(20).terminal_type, Some(0x0301));
        assert_eq!(find(20).sources, vec![10]);
        assert_eq!(find(60).kind, UnitKind::Other);
        assert_eq!(find(60).sources, vec![1, 2]);
    }

    #[test]
    fn uac1_feature_unit_reads_master_and_channel_bits() {
        let topology = parse_topology(&uac1_descriptor());
        assert!(!topology.is_uac2);
        let fu = topology.units.iter().find(|u| u.id == 7).unwrap();
        assert_eq!(fu.kind, UnitKind::Feature);
        assert_eq!(fu.sources, vec![3]);
        assert!(fu.master_volume);
        assert_eq!(fu.channel_volumes, vec![1]);
    }

    #[test]
    fn truncated_and_corrupt_descriptors_stop_without_panicking() {
        // Record overruns the blob.
        let overrun = [9, 0x02, 0x40, 0x00, 5, 1, 0, 0x80, 0x32, 9, 0x04];
        assert!(parse_topology(&overrun).units.is_empty());
        // Zero and one-byte lengths stop the walk.
        assert!(parse_topology(&[0, 0x24, 0x06, 10]).units.is_empty());
        assert!(parse_topology(&[1, 0x04, 9, 0x04, 0, 0, 0, 1, 1, 0x20, 0])
            .units
            .is_empty());
        // Feature unit cut short after its AC header.
        let cut = [9, 0x04, 0, 0, 0, 0x01, 0x01, 0x20, 0, 6, 0x24, 0x06, 10, 12];
        assert!(parse_topology(&cut).units.is_empty());
        // Flood of tiny records is capped.
        let flood: Vec<u8> = std::iter::repeat_n([2, 0xFF], 4096).flatten().collect();
        assert!(parse_topology(&flood).units.is_empty());
        // Empty input.
        assert!(parse_topology(&[]).units.is_empty());
    }

    #[test]
    fn range_parses_subranges_and_rejects_empty_or_flat() {
        // One sub-range: min -10240, max 0, res 256 (little-endian).
        let one = [1, 0, 0x00, 0xD8, 0x00, 0x00, 0x00, 0x01];
        assert_eq!(
            parse_range(&one),
            Some(VolumeRange {
                min: -10240,
                max: 0,
                res: 256
            })
        );
        // Two sub-ranges: envelope spans both (min -10240, max 16).
        let two = [
            2, 0, 0x00, 0xD8, 0x00, 0x00, 0x00, 0x01, 0x00, 0xE0, 0x10, 0x00, 0x00, 0x01,
        ];
        assert_eq!(
            parse_range(&two).map(|r| (r.min, r.max)),
            Some((-10240, 16))
        );
        assert_eq!(parse_range(&[0, 0]), None);
        assert_eq!(parse_range(&[1, 0, 0, 0]), None);
        assert_eq!(parse_range(&[1, 0, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn vendor_linear_mapping_round_trips_clamps_and_uses_little_endian() {
        let scale = Scale::VendorLinear;
        assert_eq!(encode(scale, 0.0), Some(-32768));
        assert_eq!(encode(scale, 1.0), Some(-1));
        assert_eq!(encode(scale, 0.5), Some(-16384));
        assert_eq!(encode(scale, -3.0), Some(-32768));
        assert_eq!(encode(scale, 9.0), Some(-1));
        assert_eq!(encode(scale, f32::NAN), None);
        assert_eq!(encode(scale, f32::INFINITY), None);
        assert_eq!(decode(scale, -32768), 0.0);
        assert_eq!(decode(scale, -1), 1.0);
        assert!((decode(scale, -16384) - 0.5).abs() < 0.0001);
        // Little-endian on the wire: -16384 = 0xC000 -> [0x00, 0xC0].
        assert_eq!((-16384_i16).to_le_bytes(), [0x00, 0xC0]);
        for raw in (-32768_i32..=-1).step_by(97) {
            let raw = raw as i16;
            let back = encode(scale, decode(scale, raw)).unwrap();
            assert!(
                (i32::from(back) - i32::from(raw)).abs() <= 1,
                "raw {raw} -> {back}"
            );
        }
    }

    #[test]
    fn playback_path_excludes_capture_and_survives_cycles() {
        let uac1 = parse_topology(&uac1_descriptor());
        let path = uac1.playback_path();
        assert!(path.contains(&7) && path.contains(&3) && path.contains(&9));
        assert!(!path.contains(&6), "capture FU on path: {path:?}");

        let mut topology = parse_topology(&id14_descriptor());
        let path = topology.playback_path();
        assert!(path.contains(&12) && path.contains(&54) && path.contains(&60));
        assert!(path.contains(&20) && path.contains(&10));
        // Cycle 12 -> 54 -> 12.
        for unit in &mut topology.units {
            if unit.id == 54 {
                unit.sources = vec![55, 12];
            }
        }
        assert!(topology.playback_path().contains(&10));
    }

    #[test]
    fn vendor_interface_is_first_class_ff_altsetting_0() {
        let mut blob = id14_descriptor();
        assert_eq!(parse_topology(&blob).vendor_interface, None);
        blob.extend([9, 0x04, 5, 1, 0, 0xFF, 0, 0, 0]); // alt 1: ignored
        blob.extend([9, 0x04, 6, 0, 0, 0xFF, 0, 0, 0]);
        blob.extend([9, 0x04, 7, 0, 0, 0xFF, 0, 0, 0]);
        assert_eq!(parse_topology(&blob).vendor_interface, Some(6));
    }

    #[test]
    fn uac_requests_pack_selector_channel_entity_and_interface() {
        let node = UacNode {
            entity: 0x36,
            selector: 0x12,
            channels: vec![0],
            interface: 0,
            uac2: true,
            scale: Scale::VendorLinear,
        };
        let set = node.request(0, true);
        assert_eq!(
            (
                set.bm_request_type,
                set.b_request,
                set.w_value,
                set.w_index,
                set.w_length
            ),
            (0x21, 0x01, 0x1200, 0x3600, 2)
        );
        let get = node.request(0, false);
        assert_eq!((get.bm_request_type, get.b_request), (0xA1, 0x01));
        // UAC1 GET_CUR is 0x81; SET_CUR stays 0x01.
        let uac1 = UacNode {
            uac2: false,
            entity: 0x0A,
            selector: FU_VOLUME_SELECTOR,
            interface: 2,
            ..node
        };
        assert_eq!(uac1.request(2, false).b_request, 0x81);
        assert_eq!(uac1.request(2, true).b_request, 0x01);
        assert_eq!(uac1.request(2, true).w_value, 0x0202);
        assert_eq!(uac1.request(2, true).w_index, 0x0A02);
        let range = range_request(0x0C, 0x02, 1, 0);
        assert_eq!((range.bm_request_type, range.b_request), (0xA1, 0x02));
        assert_eq!(range.w_value, 0x0201);
    }

    #[test]
    fn taper_matches_the_reference_slider_and_never_exceeds_0_db() {
        assert_eq!(level_to_db(0.0, -128.0), -128.0);
        assert_eq!(level_to_db(1.0, -128.0), 0.0);
        assert_eq!(level_to_db(4.0, -128.0), 0.0);
        // -128 + 128 * sqrt(0.25) = -64.
        assert!((level_to_db(0.25, -128.0) + 64.0).abs() < 1e-9);
        assert!((level_to_db(0.5, -96.0) + 28.118).abs() < 0.001);
        assert_eq!(db_to_level(-128.0, -128.0), 0.0);
        assert_eq!(db_to_level(-200.0, -128.0), 0.0);
        assert_eq!(db_to_level(0.0, -128.0), 1.0);
        assert_eq!(db_to_level(6.0, -128.0), 1.0);
        for step in 0..=100 {
            let level = step as f32 / 100.0;
            let back = db_to_level(level_to_db(level, -96.0), -96.0);
            assert!((back - level).abs() < 1e-5, "{level} -> {back}");
        }
    }

    #[test]
    fn decibel_scale_tapers_and_caps_at_0_db() {
        let scale = Scale::Decibel {
            min: DEFAULT_MIN_RAW,
            max: 0,
        };
        assert_eq!(encode(scale, 0.0), Some(-24576));
        assert_eq!(encode(scale, 1.0), Some(0));
        // 0.5 -> -28.118 dB -> -7198 (1/256 dB).
        assert_eq!(encode(scale, 0.5), Some(-7198));
        assert!((decode(scale, -7198) - 0.5).abs() < 0.001);
        assert_eq!(decode(scale, -24576), 0.0);
        assert_eq!(decode(scale, i16::MIN), 0.0);
        // Device allows +6 dB (Scarlett 1st Gen): unity still writes 0 dB.
        let scarlett = Scale::Decibel {
            min: i16::MIN,
            max: 6 * 256,
        };
        assert_eq!(encode(scarlett, 1.0), Some(0));
        assert_eq!(encode(scarlett, 0.0), Some(i16::MIN));
        assert_eq!(decode(scarlett, 6 * 256), 1.0);
        // Device max below 0 dB caps unity there.
        let capped = Scale::Decibel {
            min: -10240,
            max: -256,
        };
        assert_eq!(encode(capped, 1.0), Some(-256));
        assert_eq!(encode(capped, f32::NAN), None);
    }

    #[test]
    fn selection_table_matches_each_family() {
        let id14 = id14_descriptor();
        let mut scarlett2_blob = id14.clone();
        scarlett2_blob.extend([9, 0x04, 5, 0, 0, 0xFF, 0, 0, 0]);
        let cases: &[(u16, u16, &[u8], &str)] = &[
            (0x2708, 0x0008, &id14, "Uac(36/12 [0] VendorLinear)"),
            (0x2708, 0x0002, &id14, "Uac(36/12 [0] VendorLinear)"),
            (0x2708, 0x000d, &id14, "Uac(36/12 [0] VendorLinear)"),
            (0x1235, 0x8012, &id14, "Uac(0a/02 [0] Decibel)"),
            (0x1235, 0x800c, &id14, "Uac(0a/02 [0] Decibel)"),
            (
                0x1235,
                0x8215,
                &scarlett2_blob,
                "Scarlett2(5 Scarlett 18i20 Gen3)",
            ),
            (
                0x1235,
                0x821a,
                &scarlett2_blob,
                "Scarlett2(5 Scarlett 4i4 Gen4)",
            ),
            (0x194f, 0x010c, &id14, "PreSonus"),
            (0x194f, 0x010d, &id14, "PreSonus"),
            (0x194f, 0x0107, &id14, "PreSonus"),
            (0x0644, 0x8047, &id14, "Tascam"),
            (0x2a39, 0x3fb0, &id14, "Rme"),
        ];
        for (vid, pid, blob, want) in cases {
            let mut transport = write_only();
            let got = match resolve(*vid, *pid, blob, &mut transport) {
                Some(UsbVolumeControl::Uac(node)) => format!(
                    "Uac({:02x}/{:02x} {:?} {})",
                    node.entity,
                    node.selector,
                    node.channels,
                    if node.scale == Scale::VendorLinear {
                        "VendorLinear"
                    } else {
                        "Decibel"
                    }
                ),
                Some(UsbVolumeControl::Scarlett2(device)) => {
                    format!("Scarlett2({} {})", device.interface, device.model.name)
                }
                Some(other) => format!("{other:?}"),
                None => "None".to_string(),
            };
            assert_eq!(&got, want, "{vid:04x}:{pid:04x}");
            assert!(
                transport.writes().is_empty(),
                "resolve wrote to {vid:04x}:{pid:04x}"
            );
        }
        // Scarlett2 without a vendor interface, Gen4 FCP and Solo/2i2: no Scarlett2 control.
        for pid in [0x8215_u16, 0x821b, 0x8211, 0x8210] {
            let control = resolve(0x1235, pid, &uac1_descriptor(), &mut write_only());
            assert!(
                !matches!(control, Some(UsbVolumeControl::Scarlett2(_))),
                "{pid:04x}"
            );
        }
    }

    #[test]
    fn audient_unconfirmed_models_need_a_get_cur_answer() {
        let blob = id14_descriptor();
        // iD4 (unconfirmed): node answers -> vendor node.
        let mut answers = uac(Some(-100), None);
        let control = resolve(0x2708, 0x0003, &blob, &mut answers);
        assert_eq!(uac_control(&control).entity, 0x36);
        assert_eq!(answers.requests[0].w_index, 0x3600);
        // Node silent -> falls through to the generic per-channel FU 12.
        let mut silent = MockTransport::new(Uac::default(), |state, request, data| {
            if request.w_index == 0x3600 {
                return Err(stall());
            }
            state.cur = Some(-512);
            uac_handler(state, request, data)
        });
        let control = resolve(0x2708, 0x0003, &blob, &mut silent);
        assert_eq!(uac_control(&control).entity, 12);
        // Confirmed models resolve without any transfer.
        let mut none = write_only();
        assert!(resolve(0x2708, 0x0008, &blob, &mut none).is_some());
        assert!(none.requests.is_empty());
        // Descriptor without entity 0x36 never gets the vendor node.
        let control = resolve(
            0x2708,
            0x0008,
            &uac1_descriptor(),
            &mut uac(Some(0), Some((-10240, 0))),
        );
        assert_eq!(uac_control(&control).entity, 7);
    }

    /// UAC2 AC interface with FU 0x0a (channels 1 and 2 volume, no master)
    /// between USB-Streaming input 1 and Speaker 3, like the EVO 4.
    fn evo_descriptor() -> Vec<u8> {
        let mut blob: Vec<u8> = vec![9, 0x02, 0x00, 0x00, 2, 1, 0, 0x80, 0x32];
        blob.extend([9, 0x04, 0, 0, 0, 0x01, 0x01, 0x20, 0]);
        blob.extend([9, 0x24, 0x01, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00]);
        blob.extend([
            17, 0x24, 0x02, 1, 0x01, 0x01, 0, 9, 2, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        blob.extend([
            18, 0x24, 0x06, 0x0a, 1, 0, 0, 0, 0, 0x0C, 0, 0, 0, 0x0C, 0, 0, 0, 0,
        ]);
        blob.extend([12, 0x24, 0x03, 3, 0x01, 0x03, 0, 0x0a, 9, 0, 0, 0]);
        blob
    }

    #[test]
    fn evo_4_uses_fu_0a_channels_1_and_2_over_minus_96_db() {
        let topology = parse_topology(&evo_descriptor());
        let fu = topology.unit(0x0a).unwrap();
        assert_eq!(fu.channel_volumes, vec![1, 2]);
        assert!(!fu.master_volume);
        let control = resolve(0x2708, 0x0006, &evo_descriptor(), &mut write_only());
        let node = uac_control(&control);
        assert_eq!((node.entity, node.interface, node.uac2), (0x0a, 0, true));
        assert_eq!(node.channels, vec![1, 2]);
        assert_eq!(node.request(1, true).w_index, 0x0A00);
        assert_eq!(node.request(2, true).w_value, 0x0202);
        assert_eq!(
            node.scale,
            Scale::Decibel {
                min: -96 * 256,
                max: 0
            }
        );
        // EVO 8 (unconfirmed): enabled only when GET_CUR on ch 1 answers.
        let mut answers = uac(Some(-2560), None);
        assert!(matches!(
            resolve(0x2708, 0x0007, &evo_descriptor(), &mut answers),
            Some(UsbVolumeControl::Uac(_))
        ));
        let mut silent = uac(None, None);
        assert!(resolve(0x2708, 0x0007, &evo_descriptor(), &mut silent).is_none());
    }

    #[test]
    fn generic_master_fu_uses_uac1_min_max() {
        let mut transport = uac(Some(-2560), Some((-10240, 512)));
        let control = resolve(0x1234, 0x5678, &uac1_descriptor(), &mut transport);
        let node = uac_control(&control);
        assert_eq!((node.entity, node.channels.as_slice()), (7, &[0_u8][..]));
        assert!(!node.uac2);
        assert_eq!(
            node.scale,
            Scale::Decibel {
                min: -10240,
                max: 512
            }
        );
        let codes: Vec<u8> = transport.requests.iter().map(|r| r.b_request).collect();
        assert_eq!(codes, vec![0x82, 0x83]);
        assert!(transport.requests.iter().all(|r| r.w_index == 0x0700));
    }

    #[test]
    fn generic_per_channel_fu_reads_range_on_channel_1() {
        let mut transport = uac(Some(-512), Some((-12800, 0)));
        let control = resolve(0x1234, 0x5678, &id14_descriptor(), &mut transport);
        let node = uac_control(&control);
        assert_eq!((node.entity, node.channels.clone()), (12, vec![1, 2]));
        assert_eq!(transport.requests[0].w_value, 0x0201);
        assert_eq!(transport.requests[0].b_request, 0x02);
        assert_eq!(
            node.scale,
            Scale::Decibel {
                min: -12800,
                max: 0
            }
        );
    }

    #[test]
    fn generic_fu_without_range_needs_get_cur_and_defaults_to_minus_96() {
        let mut transport = uac(Some(-512), None);
        let control = resolve(0x1234, 0x5678, &id14_descriptor(), &mut transport);
        assert_eq!(
            uac_control(&control).scale,
            Scale::Decibel {
                min: DEFAULT_MIN_RAW,
                max: 0
            }
        );
        assert!(resolve(0x1234, 0x5678, &id14_descriptor(), &mut uac(None, None)).is_none());
        assert!(resolve(0x1234, 0x5678, &uac1_descriptor(), &mut uac(None, None)).is_none());
    }

    fn per_channel_session() -> ControlSession {
        ControlSession::new(UsbVolumeControl::Uac(UacNode {
            entity: 0x0a,
            selector: FU_VOLUME_SELECTOR,
            channels: vec![1, 2],
            interface: 0,
            uac2: true,
            scale: Scale::Decibel {
                min: DEFAULT_MIN_RAW,
                max: 0,
            },
        }))
    }

    #[test]
    fn readable_write_reads_first_writes_each_channel_then_reads_back() {
        let mut session = per_channel_session();
        let mut transport = uac(Some(-24576), None);
        let held = session.set_level(&mut transport, 0.5).unwrap();
        assert!((held - 0.5).abs() < 0.001);
        let kinds: Vec<(u8, u16)> = transport
            .requests
            .iter()
            .map(|r| (r.bm_request_type, r.w_value))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (0xA1, 0x0201),
                (0x21, 0x0201),
                (0x21, 0x0202),
                (0xA1, 0x0201)
            ]
        );
        assert_eq!(transport.payloads[1], (-7198_i16).to_le_bytes());
        assert_eq!(transport.payloads[2], (-7198_i16).to_le_bytes());
        // Out-of-range levels clamp; NaN is refused before any transfer.
        session.set_level(&mut transport, 3.0).unwrap();
        assert_eq!(transport.state.cur, Some(0));
        let count = transport.requests.len();
        assert!(session.set_level(&mut transport, f32::NAN).is_err());
        assert_eq!(transport.requests.len(), count);
    }

    #[test]
    fn readable_write_refuses_when_the_first_read_fails() {
        let mut session = per_channel_session();
        let mut transport = uac(None, None);
        assert!(session.set_level(&mut transport, 0.5).is_err());
        assert!(transport.writes().is_empty());
    }

    #[test]
    fn readable_write_reports_a_value_that_did_not_stick() {
        let mut session = per_channel_session();
        let mut transport = uac(Some(-24576), None);
        transport.state.ignore_set = true;
        let error = session.set_level(&mut transport, 0.8).unwrap_err();
        assert!(error.to_string().contains("kept"), "{error}");
    }

    #[test]
    fn write_only_devices_start_silent_and_report_the_last_write() {
        for control in [
            UsbVolumeControl::PreSonus,
            UsbVolumeControl::Tascam,
            UsbVolumeControl::Rme,
        ] {
            let mut session = ControlSession::new(control);
            let mut transport = write_only();
            assert!(!session.control.readback());
            assert!(session.writable());
            // Before any write: 0.0, never unity, and no transfer.
            assert_eq!(session.level(&mut transport).unwrap(), 0.0);
            assert!(transport.requests.is_empty());
            // A first "volume up" step from the safe start is quiet.
            let held = session.set_level(&mut transport, 0.05).unwrap();
            assert!(level_to_db(held, -96.0) < -70.0);
            assert_eq!(session.level(&mut transport).unwrap(), held);
            let held = session.set_level(&mut transport, 0.7).unwrap();
            assert_eq!(session.level(&mut transport).unwrap(), held);
            // No GET is ever sent to a write-only device.
            assert!(transport.requests.iter().all(|r| r.bm_request_type == 0x40));
        }
    }

    #[test]
    fn write_only_transfers_are_byte_exact() {
        let mut presonus = write_only();
        UsbVolumeControl::PreSonus
            .write(&mut presonus, 1.0)
            .unwrap();
        assert_eq!(presonus.requests.len(), 2);
        assert_eq!(presonus.payloads[0][20..28], [0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(presonus.payloads[1][20..28], [1, 0, 0, 0, 0, 0, 0, 1]);
        UsbVolumeControl::PreSonus
            .write(&mut presonus, 0.0)
            .unwrap();
        assert_eq!(presonus.payloads[2][24..28], [0, 0, 0, 0]);

        let mut tascam = write_only();
        let held = UsbVolumeControl::Tascam.write(&mut tascam, 0.0).unwrap();
        assert_eq!(held, 0.0);
        assert_eq!(tascam.payloads[0][8], 0x81);
        assert_eq!(tascam.requests[0].b_request, 0x1D);

        let mut rme = write_only();
        UsbVolumeControl::Rme.write(&mut rme, 1.0).unwrap();
        let pairs: Vec<(u16, u16, u16)> = rme
            .requests
            .iter()
            .map(|r| (r.w_value, r.w_index, r.w_length))
            .collect();
        assert_eq!(pairs, vec![(0x2000, 992, 0), (0x2000, 993, 0)]);
        assert!(rme.payloads.iter().all(Vec::is_empty));
    }

    #[test]
    fn write_only_failure_keeps_the_previous_level() {
        let mut session = ControlSession::new(UsbVolumeControl::Rme);
        let mut ok = write_only();
        let held = session.set_level(&mut ok, 0.3).unwrap();
        let mut failing = MockTransport::new((), |_, _, _| Err(stall()));
        assert!(session.set_level(&mut failing, 0.9).is_err());
        assert_eq!(session.level(&mut failing).unwrap(), held);
    }

    #[test]
    fn tascam_writes_are_paced_20_ms_apart() {
        let mut session = ControlSession::new(UsbVolumeControl::Tascam);
        let mut transport = write_only();
        session.set_level(&mut transport, 0.2).unwrap();
        assert!(transport.sleeps.is_empty());
        session.set_level(&mut transport, 0.3).unwrap();
        assert_eq!(transport.sleeps.len(), 1);
        assert!(transport.sleeps[0] <= Duration::from_millis(20));
        assert!(transport.sleeps[0] > Duration::ZERO);
        let now = Instant::now();
        assert_eq!(pace(None, now, Duration::from_millis(20)), Duration::ZERO);
        assert_eq!(
            pace(
                Some(now),
                now + Duration::from_millis(5),
                Duration::from_millis(20)
            ),
            Duration::from_millis(15)
        );
        assert_eq!(
            pace(
                Some(now),
                now + Duration::from_millis(50),
                Duration::from_millis(20)
            ),
            Duration::ZERO
        );
        // Other controls are not paced.
        assert_eq!(UsbVolumeControl::Rme.write_interval(), Duration::ZERO);
    }

    #[test]
    fn read_only_scarlett_gen4_refuses_writes_without_transfers() {
        let model = scarlett2::find_model(0x821a).unwrap();
        let mut session = ControlSession::new(UsbVolumeControl::Scarlett2(scarlett2::Device::new(
            0, model,
        )));
        assert!(!session.writable());
        let mut transport = write_only();
        let error = session.set_level(&mut transport, 0.5).unwrap_err();
        assert!(error.is_unsupported());
        assert!(transport.requests.is_empty());
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn descriptor_parsers_never_panic_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let topology = parse_topology(&bytes);
            let _ = topology.playback_path();
            let _ = parse_range(&bytes);
        }

        #[test]
        fn descriptor_parsers_never_panic_on_mutated_descriptors(bytes in mutated_descriptor(id14_descriptor())) {
            let topology = parse_topology(&bytes);
            let _ = topology.playback_path();
            let _ = parse_range(&bytes);
        }

        #[test]
        fn descriptor_parsers_never_panic_on_mutated_uac1_descriptors(bytes in mutated_descriptor(uac1_descriptor())) {
            let topology = parse_topology(&bytes);
            let _ = topology.playback_path();
            let _ = parse_range(&bytes);
        }
    }
}
