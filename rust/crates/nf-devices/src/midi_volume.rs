//! Hardware volume over class-compliant USB MIDI, for interfaces whose main
//! output level is a MIDI-controlled setting rather than a USB Audio Class
//! feature unit. Pure logic only: the device table, message encoders, the
//! UCX II register decoder and endpoint matching. The CoreMIDI transport
//! lives in `macos/midi.rs`.
//!
//! Not included, for lack of verified protocol data: RME Fireface UFX II and
//! 802 FS (probably the same register protocol as the UCX II, but their
//! register maps are unverified) and Behringer XR18.

/// How a device's main output level is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// RME ADI-2 series SysEx, set-only. `device` is the model byte.
    /// Source: github.com/JendaT/rme-adi2-pro-volume (`db_to_sysex_bytes`,
    /// `send_volume`); RME forum viewtopic.php?id=41189.
    RmeAdi2 { device: u8 },
    /// RME Fireface UCX II class-compliant register protocol.
    /// Source: github.com/michaelforney/oscmix (`oscmix.c` setreg and
    /// handleregs, `device_ffucxii.c`); oscmix wiki "Protocol".
    RmeUcxII,
    /// Behringer Flow 8 main bus fader: channel 8, CC 7. Set-only.
    Flow8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub name: &'static str,
    pub protocol: Protocol,
    /// 0-based ordinal of the MIDI port (destination and source) that carries
    /// the control protocol.
    pub port: usize,
    /// Setup the user must do on the device; appended to error text.
    pub hint: &'static str,
}

const RME_ADI2_HINT: &str = "enable MIDI Control in the device's setup menu, then try again";

/// Only these devices are ever sent MIDI. Matched by USB vendor/product ID.
pub const DEVICES: &[MidiDevice] = &[
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd2,
        name: "RME ADI-2 Pro",
        protocol: Protocol::RmeAdi2 { device: 0x72 },
        port: 0,
        hint: RME_ADI2_HINT,
    },
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd3,
        name: "RME ADI-2 DAC",
        protocol: Protocol::RmeAdi2 { device: 0x71 },
        port: 0,
        hint: RME_ADI2_HINT,
    },
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd4,
        name: "RME ADI-2/4 Pro SE",
        protocol: Protocol::RmeAdi2 { device: 0x73 },
        port: 0,
        hint: RME_ADI2_HINT,
    },
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd9,
        name: "RME Fireface UCX II",
        protocol: Protocol::RmeUcxII,
        // oscmix opens ALSA rawmidi subdevice `,1` ("port 1" counted from 0),
        // i.e. the second port; the first port is the DIN MIDI jack.
        port: 1,
        hint: "put the interface in class-compliant mode",
    },
    MidiDevice {
        vendor_id: 0x1397,
        product_id: 0x050c,
        name: "Behringer Flow 8",
        protocol: Protocol::Flow8,
        port: 0,
        hint: "check that the mixer's USB MIDI port is connected",
    },
];

pub fn lookup(vendor_id: u16, product_id: u16) -> Option<&'static MidiDevice> {
    DEVICES
        .iter()
        .find(|device| device.vendor_id == vendor_id && device.product_id == product_id)
}

/// Perceptual taper: dB = min_db * (1 - level)^2. Level clamps to 0..1, so
/// the result is never above 0 dB. `None` for a non-finite level.
pub fn level_to_db(level: f32, min_db: f64) -> Option<f64> {
    if !level.is_finite() {
        return None;
    }
    let level = f64::from(level.clamp(0.0, 1.0));
    Some(min_db * (1.0 - level).powi(2))
}

/// Inverse of [`level_to_db`]. Values above 0 dB read as 1.0.
pub fn db_to_level(db: f64, min_db: f64) -> f32 {
    if db >= 0.0 {
        return 1.0;
    }
    (1.0 - (db / min_db).clamp(0.0, 1.0).sqrt()) as f32
}

pub const ADI2_MIN_DB: f64 = -114.0;
/// Line out (the main output) parameter: address 3, index 12.
pub const ADI2_LINE_OUT: (u8, u8) = (3, 12);

/// ADI-2 parameter write: `F0 00 20 0D <dev> 02 b0 b1 b2 F7`, where the
/// 21-bit word `addr(4) << 17 | index(5) << 12 | value(12)` goes out as three
/// 7-bit bytes, most significant first. `tenths` is the level in 0.1 dB.
pub fn adi2_sysex(device: u8, addr: u8, index: u8, tenths: i16) -> [u8; 10] {
    let word = (u32::from(addr & 0x0F) << 17)
        | (u32::from(index & 0x1F) << 12)
        | (u32::from(tenths as u16) & 0x0FFF);
    [
        0xF0,
        0x00,
        0x20,
        0x0D,
        device,
        0x02,
        (word >> 14) as u8 & 0x7F,
        (word >> 7) as u8 & 0x7F,
        word as u8 & 0x7F,
        0xF7,
    ]
}

pub const UCX2_MIN_DB: f64 = -65.0;
/// Register value meaning -inf.
pub const UCX2_MUTE: i16 = -650;
/// Line out n volume is `0x0500 + 0x40 * (n - 1)`.
pub const UCX2_LINE_OUT_1: u16 = 0x0500;
pub const UCX2_LINE_OUT_2: u16 = 0x0540;
/// Writing 0x67CD here makes the device send a full register dump.
pub const UCX2_REFRESH: (u16, u16) = (0x3E04, 0x67CD);

/// UCX II register write: `F0 00 20 0D 10 00 <5 bytes> F7`. The word is
/// `reg << 16 | val` with bit 31 set so the total popcount is odd, sent as
/// five 7-bit groups, least significant first.
pub fn ucx2_sysex(reg: u16, val: u16) -> [u8; 12] {
    let reg = reg & 0x7FFF;
    let mut word = (u32::from(reg) << 16) | u32::from(val);
    if (reg.count_ones() + val.count_ones()).is_multiple_of(2) {
        word |= 1 << 31;
    }
    let mut out = [0xF0, 0x00, 0x20, 0x0D, 0x10, 0x00, 0, 0, 0, 0, 0, 0xF7];
    for (i, byte) in out[6..11].iter_mut().enumerate() {
        *byte = (word >> (7 * i)) as u8 & 0x7F;
    }
    out
}

/// Register updates in one complete UCX II SysEx frame (F0..F7). Empty for
/// anything that is not a sub-ID 0 register frame. Like oscmix, the parity
/// bit is not checked on receive.
pub fn ucx2_registers(frame: &[u8]) -> Vec<(u16, i16)> {
    let Some(data) = frame
        .strip_prefix(&[0xF0, 0x00, 0x20, 0x0D, 0x10, 0x00])
        .and_then(|rest| rest.strip_suffix(&[0xF7]))
    else {
        return Vec::new();
    };
    if !data.len().is_multiple_of(5) {
        return Vec::new();
    }
    data.as_chunks::<5>()
        .0
        .iter()
        .map(|b| {
            let word = u32::from(b[0] & 0x7F)
                | u32::from(b[1] & 0x7F) << 7
                | u32::from(b[2] & 0x7F) << 14
                | u32::from(b[3] & 0x7F) << 21
                | u32::from(b[4] & 0x0F) << 28;
            (((word >> 16) & 0x7FFF) as u16, word as u16 as i16)
        })
        .collect()
}

/// Level for a UCX II line-out register value (0.1 dB, -650 = -inf).
pub fn ucx2_level(value: i16) -> f32 {
    if value <= UCX2_MUTE {
        0.0
    } else {
        db_to_level(f64::from(value) / 10.0, UCX2_MIN_DB)
    }
}

pub const FLOW8_MIN_DB: f64 = -70.0;
/// CC value at 0 dB, assuming 1..127 is linear in dB over -70..+10 dB.
/// Behringer does not document the taper; this keeps the top at ~0 dB.
pub const FLOW8_ZERO_DB: u8 = 111;

/// Flow 8 main bus CC value: 0 = off, else 1..=111.
pub fn flow8_value(level: f32) -> Option<u8> {
    let db = level_to_db(level, FLOW8_MIN_DB)?;
    if level <= 0.0 {
        return Some(0);
    }
    let value = 1.0 + (db - FLOW8_MIN_DB) * 126.0 / 80.0;
    Some(value.round().clamp(1.0, f64::from(FLOW8_ZERO_DB)) as u8)
}

/// Every message to send for a level. `None` for a non-finite level.
/// The UCX II main pair is assumed to be outputs 1 and 2 (register 0x3050
/// selects it; reading that register is not implemented).
pub fn messages(protocol: Protocol, level: f32) -> Option<Vec<Vec<u8>>> {
    match protocol {
        Protocol::RmeAdi2 { device } => {
            let db = level_to_db(level, ADI2_MIN_DB)?;
            let tenths = (db * 10.0).round().clamp(ADI2_MIN_DB * 10.0, 0.0) as i16;
            let (addr, index) = ADI2_LINE_OUT;
            Some(vec![adi2_sysex(device, addr, index, tenths).to_vec()])
        }
        Protocol::RmeUcxII => {
            let db = level_to_db(level, UCX2_MIN_DB)?;
            let tenths = if level <= 0.0 {
                UCX2_MUTE
            } else {
                (db * 10.0).round().clamp(f64::from(UCX2_MUTE), 0.0) as i16
            };
            Some(
                [UCX2_LINE_OUT_1, UCX2_LINE_OUT_2]
                    .iter()
                    .map(|&reg| ucx2_sysex(reg, tenths as u16).to_vec())
                    .collect(),
            )
        }
        Protocol::Flow8 => Some(vec![vec![0xB7, 0x07, flow8_value(level)?]]),
    }
}

/// Reassembles SysEx frames from a MIDI byte stream that may split them
/// across packets. Real-time bytes inside a frame are skipped; any other
/// status byte aborts the frame.
#[derive(Debug, Default)]
pub struct SysexAssembler {
    buf: Vec<u8>,
    active: bool,
}

const SYSEX_MAX: usize = 64 * 1024;

impl SysexAssembler {
    pub fn push(&mut self, bytes: &[u8], mut done: impl FnMut(&[u8])) {
        for &byte in bytes {
            match byte {
                0xF0 => {
                    self.buf.clear();
                    self.buf.push(byte);
                    self.active = true;
                }
                0xF7 if self.active => {
                    self.buf.push(byte);
                    done(&self.buf);
                    self.active = false;
                }
                0xF8..=0xFF => {}
                0x80..=0xF7 => self.active = false,
                _ if self.active && self.buf.len() < SYSEX_MAX => self.buf.push(byte),
                _ => self.active = false,
            }
        }
    }
}

/// One CoreMIDI endpoint, flattened with its owning device's USB properties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiEndpoint {
    /// Enumeration index of the owning MIDI device.
    pub device: u32,
    pub location: Option<u32>,
    /// `vendor << 16 | product`.
    pub vendor_product: Option<u32>,
    pub entity: u32,
    pub index: u32,
    pub is_source: bool,
    pub name: String,
    pub unique_id: i32,
}

/// CoreAudio USB UIDs carry the location ID as bare hex in the field before
/// the last one: `AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2` is
/// location 0x01124000.
pub fn uid_location(uid: &str) -> Option<u32> {
    let fields: Vec<&str> = uid.split(':').collect();
    if fields.len() < 4 {
        return None;
    }
    u32::from_str_radix(fields[fields.len() - 2], 16).ok()
}

/// The MIDI device of the same USB device: same location ID, and a vendor/
/// product that, when present, agrees. Without any location match, a device
/// with no location property is accepted only if it is the single MIDI
/// device with this vendor/product.
fn match_device(location: u32, vendor_product: u32, endpoints: &[MidiEndpoint]) -> Option<u32> {
    if let Some(found) = endpoints
        .iter()
        .find(|endpoint| endpoint.location == Some(location))
    {
        return found
            .vendor_product
            .is_none_or(|value| value == vendor_product)
            .then_some(found.device);
    }
    let mut candidates = endpoints
        .iter()
        .filter(|endpoint| {
            endpoint.location.is_none() && endpoint.vendor_product == Some(vendor_product)
        })
        .map(|endpoint| endpoint.device);
    let first = candidates.next()?;
    candidates.all(|device| device == first).then_some(first)
}

/// The control port of a device: the endpoint named "... Port N" (N = port + 1)
/// if any, else the `port`-th endpoint in (entity, index) order.
fn pick_port(
    device: u32,
    is_source: bool,
    port: usize,
    endpoints: &[MidiEndpoint],
) -> Option<&MidiEndpoint> {
    let mut ports: Vec<&MidiEndpoint> = endpoints
        .iter()
        .filter(|endpoint| endpoint.device == device && endpoint.is_source == is_source)
        .collect();
    ports.sort_by_key(|endpoint| (endpoint.entity, endpoint.index));
    let label = format!("port {}", port + 1);
    ports
        .iter()
        .find(|endpoint| endpoint.name.to_lowercase().ends_with(&label))
        .or_else(|| ports.get(port))
        .copied()
}

/// Destination (required) and source (for readback) for a table device.
pub fn select_endpoints<'a>(
    location: u32,
    model: &MidiDevice,
    endpoints: &'a [MidiEndpoint],
) -> Option<(&'a MidiEndpoint, Option<&'a MidiEndpoint>)> {
    let vendor_product = u32::from(model.vendor_id) << 16 | u32::from(model.product_id);
    let device = match_device(location, vendor_product, endpoints)?;
    let destination = pick_port(device, false, model.port, endpoints)?;
    Some((destination, pick_port(device, true, model.port, endpoints)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn adi2_pro_line_out_minus_30_db_matches_reference() {
        let (addr, index) = ADI2_LINE_OUT;
        assert_eq!(
            hex(&adi2_sysex(0x72, addr, index, -300)),
            "F0 00 20 0D 72 02 1B 1D 54 F7"
        );
        // Same through the level mapping: level for -30 dB on the taper.
        let level = db_to_level(-30.0, ADI2_MIN_DB);
        let sent = messages(Protocol::RmeAdi2 { device: 0x72 }, level).unwrap();
        assert_eq!(hex(&sent[0]), "F0 00 20 0D 72 02 1B 1D 54 F7");
    }

    #[test]
    fn adi2_range_is_minus_114_to_0_db() {
        let protocol = Protocol::RmeAdi2 { device: 0x71 };
        let top = messages(protocol, 2.0).unwrap();
        assert_eq!(hex(&top[0]), hex(&adi2_sysex(0x71, 3, 12, 0)));
        let bottom = messages(protocol, -1.0).unwrap();
        assert_eq!(hex(&bottom[0]), hex(&adi2_sysex(0x71, 3, 12, -1140)));
        assert!(messages(protocol, f32::NAN).is_none());
    }

    #[test]
    fn ucx2_register_writes_match_oscmix_vectors() {
        assert_eq!(
            hex(&ucx2_sysex(0x0500, 0)),
            "F0 00 20 0D 10 00 00 00 00 28 08 F7"
        );
        assert_eq!(
            hex(&ucx2_sysex(0x0500, 0xFF38)),
            "F0 00 20 0D 10 00 38 7E 03 28 00 F7"
        );
        let (reg, val) = UCX2_REFRESH;
        assert_eq!(
            hex(&ucx2_sysex(reg, val)),
            "F0 00 20 0D 10 00 4D 4F 11 70 0B F7"
        );
    }

    #[test]
    fn ucx2_parity_makes_total_popcount_odd() {
        for (reg, val) in [
            (0x0500, 0),
            (0x0500, 0xFF38),
            (0x3E04, 0x67CD),
            (1, 1),
            (1, 0),
        ] {
            let frame = ucx2_sysex(reg, val);
            let mut word = 0_u32;
            for (i, b) in frame[6..11].iter().enumerate() {
                word |= u32::from(*b) << (7 * i);
            }
            assert_eq!(word.count_ones() % 2, 1, "reg {reg:#x} val {val:#x}");
        }
    }

    #[test]
    fn ucx2_packing_round_trips() {
        for (reg, val) in [
            (0x0500_u16, 0_i16),
            (0x0500, -200),
            (0x0540, -650),
            (0x3E04, 0x67CD),
            (0x7FFF, i16::MIN),
            (0, -1),
        ] {
            let frame = ucx2_sysex(reg, val as u16);
            assert!(frame[1..11].iter().all(|b| *b < 0x80));
            assert_eq!(ucx2_registers(&frame), vec![(reg, val)]);
        }
        // Several words in one frame, as in a dump.
        let mut frame = vec![0xF0, 0x00, 0x20, 0x0D, 0x10, 0x00];
        frame.extend_from_slice(&ucx2_sysex(0x0500, 0xFF38)[6..11]);
        frame.extend_from_slice(&ucx2_sysex(0x0540, 0)[6..11]);
        frame.push(0xF7);
        assert_eq!(ucx2_registers(&frame), vec![(0x0500, -200), (0x0540, 0)]);
    }

    #[test]
    fn ucx2_decoder_ignores_other_frames() {
        assert!(ucx2_registers(&adi2_sysex(0x72, 3, 12, 0)).is_empty());
        // Sub-ID 1 is not register data.
        assert!(ucx2_registers(&[0xF0, 0, 0x20, 0x0D, 0x10, 0x01, 0, 0, 0, 0, 0, 0xF7]).is_empty());
        // Truncated word.
        assert!(ucx2_registers(&[0xF0, 0, 0x20, 0x0D, 0x10, 0x00, 0, 0, 0xF7]).is_empty());
    }

    #[test]
    fn ucx2_messages_set_outputs_1_and_2_and_mute_at_zero() {
        let sent = messages(Protocol::RmeUcxII, 1.0).unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(hex(&sent[0]), "F0 00 20 0D 10 00 00 00 00 28 08 F7");
        assert_eq!(ucx2_registers(&sent[1]), vec![(0x0540, 0)]);
        let silent = messages(Protocol::RmeUcxII, 0.0).unwrap();
        assert_eq!(ucx2_registers(&silent[0]), vec![(0x0500, UCX2_MUTE)]);
        let level = db_to_level(-20.0, UCX2_MIN_DB);
        let sent = messages(Protocol::RmeUcxII, level).unwrap();
        assert_eq!(hex(&sent[0]), "F0 00 20 0D 10 00 38 7E 03 28 00 F7");
        assert!((ucx2_level(-200) - level).abs() < 1e-4);
        assert_eq!(ucx2_level(UCX2_MUTE), 0.0);
        assert_eq!(ucx2_level(60), 1.0);
    }

    #[test]
    fn flow8_cc_never_exceeds_0_db_point() {
        assert_eq!(flow8_value(0.0), Some(0));
        assert_eq!(flow8_value(-3.0), Some(0));
        assert_eq!(flow8_value(1.0), Some(FLOW8_ZERO_DB));
        assert_eq!(flow8_value(9.0), Some(FLOW8_ZERO_DB));
        assert_eq!(flow8_value(0.001), Some(1));
        assert_eq!(flow8_value(f32::INFINITY), None);
        let mut last = 0;
        for step in 0..=100 {
            let value = flow8_value(step as f32 / 100.0).unwrap();
            assert!(value >= last && value <= FLOW8_ZERO_DB);
            last = value;
        }
        assert_eq!(
            messages(Protocol::Flow8, 1.0).unwrap(),
            vec![vec![0xB7, 0x07, 111]]
        );
    }

    #[test]
    fn taper_is_monotonic_and_capped_at_0_db() {
        assert_eq!(level_to_db(1.0, -114.0), Some(0.0));
        assert_eq!(level_to_db(5.0, -114.0), Some(0.0));
        assert_eq!(level_to_db(0.0, -114.0), Some(-114.0));
        assert_eq!(level_to_db(0.5, -100.0), Some(-25.0));
        for level in [0.0_f32, 0.1, 0.5, 0.9, 1.0] {
            let db = level_to_db(level, -65.0).unwrap();
            assert!((db_to_level(db, -65.0) - level).abs() < 1e-5);
        }
    }

    #[test]
    fn assembler_rebuilds_split_frames_and_drops_interrupted_ones() {
        let frame = ucx2_sysex(0x0500, 0xFF38);
        let mut assembler = SysexAssembler::default();
        let mut seen = Vec::new();
        // Split, with a clock byte inside, after a stray note-on.
        assembler.push(&[0x90, 0x40, 0x7F], |f| seen.push(f.to_vec()));
        assembler.push(&frame[..4], |f| seen.push(f.to_vec()));
        assembler.push(&[0xF8], |f| seen.push(f.to_vec()));
        assembler.push(&frame[4..], |f| seen.push(f.to_vec()));
        assert_eq!(seen, vec![frame.to_vec()]);
        // A status byte mid-frame aborts it.
        seen.clear();
        assembler.push(&[0xF0, 0x00, 0x20, 0x90, 0x01, 0xF7], |f| {
            seen.push(f.to_vec())
        });
        assert!(seen.is_empty());
    }

    fn endpoint(
        device: u32,
        location: Option<u32>,
        vendor_product: Option<u32>,
        is_source: bool,
        index: u32,
        name: &str,
    ) -> MidiEndpoint {
        MidiEndpoint {
            device,
            location,
            vendor_product,
            entity: 0,
            index,
            is_source,
            name: name.to_string(),
            unique_id: (device * 100 + index + if is_source { 50 } else { 0 }) as i32,
        }
    }

    fn ucx2() -> &'static MidiDevice {
        lookup(0x2a39, 0x3fd9).unwrap()
    }

    #[test]
    fn table_lookup_only_knows_listed_devices() {
        assert_eq!(lookup(0x2a39, 0x3fd2).unwrap().name, "RME ADI-2 Pro");
        assert!(lookup(0x2708, 0x0008).is_none()); // Audient iD14
        assert!(lookup(0x2a39, 0x0000).is_none());
    }

    #[test]
    fn matching_uses_location_and_picks_the_control_port() {
        let vp = Some(0x2a39_3fd9);
        let endpoints = vec![
            endpoint(
                0,
                Some(0x0110_0000),
                Some(0x1111_2222),
                false,
                0,
                "Other Port 1",
            ),
            endpoint(1, Some(0x0112_4000), vp, false, 0, "Fireface UCX II Port 1"),
            endpoint(1, Some(0x0112_4000), vp, false, 1, "Fireface UCX II Port 2"),
            endpoint(1, Some(0x0112_4000), vp, true, 0, "Fireface UCX II Port 1"),
            endpoint(1, Some(0x0112_4000), vp, true, 1, "Fireface UCX II Port 2"),
        ];
        let (dest, source) = select_endpoints(0x0112_4000, ucx2(), &endpoints).unwrap();
        assert_eq!(dest.name, "Fireface UCX II Port 2");
        assert!(!dest.is_source);
        assert_eq!(source.unwrap().name, "Fireface UCX II Port 2");
        assert!(source.unwrap().is_source);
        // No device at this location.
        assert!(select_endpoints(0x0220_0000, ucx2(), &endpoints).is_none());
    }

    #[test]
    fn matching_rejects_location_match_with_other_vendor_product() {
        let endpoints = vec![endpoint(
            0,
            Some(0x0112_4000),
            Some(0x1397_050c),
            false,
            0,
            "Port 1",
        )];
        assert!(select_endpoints(0x0112_4000, ucx2(), &endpoints).is_none());
    }

    #[test]
    fn matching_falls_back_to_unique_vendor_product_without_location() {
        let flow8 = lookup(0x1397, 0x050c).unwrap();
        let vp = Some(0x1397_050c);
        let single = vec![endpoint(3, None, vp, false, 0, "FLOW 8")];
        let (dest, source) = select_endpoints(0x0114_0000, flow8, &single).unwrap();
        assert_eq!(dest.name, "FLOW 8");
        assert!(source.is_none());
        // Two identical mixers and no location: ambiguous, never guess.
        let two = vec![
            endpoint(3, None, vp, false, 0, "FLOW 8"),
            endpoint(4, None, vp, false, 0, "FLOW 8"),
        ];
        assert!(select_endpoints(0x0114_0000, flow8, &two).is_none());
    }

    #[test]
    fn port_falls_back_to_ordinal_when_names_have_no_port_label() {
        let vp = Some(0x2a39_3fd9);
        let endpoints = vec![
            endpoint(0, Some(1), vp, false, 1, "MIDI B"),
            endpoint(0, Some(1), vp, false, 0, "MIDI A"),
        ];
        let (dest, _) = select_endpoints(1, ucx2(), &endpoints).unwrap();
        assert_eq!(dest.name, "MIDI B");
        let single = vec![endpoint(0, Some(1), vp, false, 0, "MIDI A")];
        assert!(select_endpoints(1, ucx2(), &single).is_none());
    }

    #[test]
    fn uid_location_reads_bare_hex() {
        assert_eq!(
            uid_location("AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2"),
            Some(0x0112_4000)
        );
        assert_eq!(uid_location("BuiltInSpeakerDevice"), None);
        assert_eq!(uid_location("AppleUSBAudioEngine:x:y:zz:1"), None);
    }
}
