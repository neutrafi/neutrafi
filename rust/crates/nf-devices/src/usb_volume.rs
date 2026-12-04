//! USB Audio Class (UAC1/UAC2) volume control: descriptor parsing, control
//! selection, request layout and level mapping. Pure logic, no I/O, so it
//! builds and tests on every OS. The macOS transport lives in `macos/usb.rs`.
//!
//! Safety: `select_control` only returns nodes the device advertises or the
//! vendor table names. Reads (GET_CUR, GET_RANGE) are always allowed; the
//! caller issues SET_CUR only for a control returned here.

/// UAC class request: CUR (UAC1 SET/GET_CUR, UAC2 CUR).
pub const REQUEST_CUR: u8 = 0x01;
/// UAC2 class request: RANGE (UAC1 uses the same code for GET_MIN/MAX/RES).
pub const REQUEST_RANGE: u8 = 0x02;
/// bmRequestType for a class-specific SET to an interface recipient.
pub const REQUEST_TYPE_SET: u8 = 0x21;
/// bmRequestType for a class-specific GET from an interface recipient.
pub const REQUEST_TYPE_GET: u8 = 0xA1;
/// Feature Unit volume control selector (channel 0 is the master).
pub const FU_VOLUME_SELECTOR: u8 = 0x02;

/// Upper bound on records walked in one configuration blob.
const MAX_RECORDS: usize = 1024;
/// External output terminal types (Speaker 0x0301 .. Loudspeaker, etc.).
const EXTERNAL_OUTPUT_TERMINALS: std::ops::RangeInclusive<u16> = 0x0300..=0x03FF;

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
    pub units: Vec<Unit>,
}

/// GET RANGE result for a volume control, raw signed 1/256 dB or node units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeRange {
    pub min: i16,
    pub max: i16,
    pub res: i16,
}

/// How a raw 16-bit control value maps to a 0..1 level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// Vendor node: `raw = (int16)(-32768 + 32767 * level)`.
    VendorLinear,
    /// Standard Feature Unit volume: amplitude in dB (`20 * log10(level)`,
    /// 1/256 dB steps), clamped to the device's GET RANGE.
    Decibel { min: i16, max: i16 },
}

/// One control node chosen for reading and writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeControl {
    pub entity: u8,
    pub selector: u8,
    pub channel: u8,
    pub interface: u8,
    pub scale: Scale,
}

/// A device-specific node verified on hardware. Add a row only after a
/// hardware check on the exact model; never infer from a similar product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VendorNode {
    pub vendor_id: u16,
    pub product_id: u16,
    pub entity: u8,
    pub selector: u8,
    pub channel: u8,
    pub interface: u8,
}

/// Audient iD14 (MKI and MKII) monitor level. Verified on hardware: the
/// front knob moves this node, and it answers on AudioControl interface 0.
pub const VENDOR_NODES: &[VendorNode] = &[
    VendorNode {
        vendor_id: 0x2708,
        product_id: 0x0008,
        entity: 0x36,
        selector: 0x12,
        channel: 0,
        interface: 0,
    },
    VendorNode {
        vendor_id: 0x2708,
        product_id: 0x0002,
        entity: 0x36,
        selector: 0x12,
        channel: 0,
        interface: 0,
    },
];

/// One control transfer on the default control pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlRequest {
    pub bm_request_type: u8,
    pub b_request: u8,
    pub w_value: u16,
    pub w_index: u16,
    pub w_length: u16,
}

/// Parses a raw configuration descriptor. Corrupt or truncated records stop
/// the walk; they never panic or loop.
pub fn parse_topology(bytes: &[u8]) -> Topology {
    let mut topology = Topology {
        audio_control_interface: 0,
        is_uac2: false,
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

impl Topology {
    /// Unit IDs upstream of an external output terminal (the playback path).
    /// Walks `sources` with a visited set, so cycles and fan-out terminate.
    pub fn playback_path(&self) -> Vec<u8> {
        let mut pending: Vec<u8> = self
            .units
            .iter()
            .filter(|unit| {
                unit.kind == UnitKind::Output
                    && unit
                        .terminal_type
                        .is_some_and(|t| EXTERNAL_OUTPUT_TERMINALS.contains(&t))
            })
            .map(|unit| unit.id)
            .collect();
        let mut seen = Vec::new();
        while let Some(id) = pending.pop() {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            if let Some(unit) = self.units.iter().find(|unit| unit.id == id) {
                pending.extend(unit.sources.iter().copied());
            }
        }
        seen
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

/// Chooses the control to use. Order: the vendor table entry for this exact
/// VID:PID whose entity exists in the descriptor; else the first Feature Unit
/// on the playback path that advertises channel-0 volume and reports a range
/// (`feature_range` is called for those units only).
pub fn select_control(
    vendor_id: Option<u16>,
    product_id: Option<u16>,
    topology: &Topology,
    feature_range: impl Fn(u8) -> Option<VolumeRange>,
) -> Option<VolumeControl> {
    if let (Some(vendor_id), Some(product_id)) = (vendor_id, product_id) {
        let node = VENDOR_NODES
            .iter()
            .find(|node| node.vendor_id == vendor_id && node.product_id == product_id);
        if let Some(node) =
            node.filter(|node| topology.units.iter().any(|unit| unit.id == node.entity))
        {
            return Some(VolumeControl {
                entity: node.entity,
                selector: node.selector,
                channel: node.channel,
                interface: node.interface,
                scale: Scale::VendorLinear,
            });
        }
    }
    let path = topology.playback_path();
    let mut candidates: Vec<u8> = topology
        .units
        .iter()
        .filter(|unit| {
            unit.kind == UnitKind::Feature && unit.master_volume && path.contains(&unit.id)
        })
        .map(|unit| unit.id)
        .collect();
    candidates.sort_unstable();
    candidates.into_iter().find_map(|entity| {
        let range = feature_range(entity)?;
        Some(VolumeControl {
            entity,
            selector: FU_VOLUME_SELECTOR,
            channel: 0,
            interface: topology.audio_control_interface,
            scale: Scale::Decibel {
                min: range.min,
                max: range.max,
            },
        })
    })
}

/// Level (0..1) to raw control value. None for a non-finite level.
/// Out-of-range levels clamp to 0..1.
pub fn encode(scale: Scale, level: f32) -> Option<i16> {
    if !level.is_finite() {
        return None;
    }
    let level = f64::from(level.clamp(0.0, 1.0));
    Some(match scale {
        // Truncating cast on purpose: matches the `(int16)` the reference tool uses.
        Scale::VendorLinear => (-32768.0 + 32767.0 * level) as i16,
        Scale::Decibel { min, max } => {
            if level <= 0.0 {
                min
            } else {
                let decibels = 20.0 * level.log10();
                ((decibels * 256.0).round() as i16).clamp(min, max)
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
                10f64.powf(f64::from(raw) / 256.0 / 20.0).clamp(0.0, 1.0) as f32
            }
        }
    }
}

/// GET_CUR (`write == false`) or SET_CUR (`write == true`) for a control.
/// wValue = selector << 8 | channel; wIndex = entity << 8 | interface.
pub fn current_request(control: &VolumeControl, write: bool) -> ControlRequest {
    ControlRequest {
        bm_request_type: if write {
            REQUEST_TYPE_SET
        } else {
            REQUEST_TYPE_GET
        },
        b_request: REQUEST_CUR,
        w_value: (u16::from(control.selector) << 8) | u16::from(control.channel),
        w_index: (u16::from(control.entity) << 8) | u16::from(control.interface),
        w_length: 2,
    }
}

/// GET RANGE for one node, used to map a Feature Unit's dB span.
pub fn range_request(entity: u8, selector: u8, interface: u8) -> ControlRequest {
    ControlRequest {
        bm_request_type: REQUEST_TYPE_GET,
        b_request: REQUEST_RANGE,
        w_value: (u16::from(selector) << 8),
        w_index: (u16::from(entity) << 8) | u16::from(interface),
        w_length: 64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// UAC1 AC interface, Feature Unit 7 with bControlSize 2: master mute+volume,
    /// channel 1 volume, channel 2 nothing; output terminal 9 (Speaker) from 7.
    fn uac1_descriptor() -> Vec<u8> {
        let mut blob: Vec<u8> = vec![9, 0x02, 0x00, 0x00, 2, 1, 0, 0x80, 0x32];
        blob.extend([9, 0x04, 0, 0, 0, 0x01, 0x01, 0x00, 0x00]);
        blob.extend([9, 0x24, 0x01, 0x00, 0x01, 0x09, 0x00, 0x00, 0x00]);
        blob.extend([12, 0x24, 0x03, 9, 0x01, 0x03, 0, 7, 0, 0, 0, 0]);
        blob.extend([
            13, 0x24, 0x06, 7, 3, 2, 0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
        ]);
        blob
    }

    fn range(min: i16, max: i16) -> VolumeRange {
        VolumeRange { min, max, res: 1 }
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
    fn playback_path_excludes_capture_only_units_and_survives_cycles() {
        let mut topology = parse_topology(&id14_descriptor());
        let path = topology.playback_path();
        assert!(path.contains(&12) && path.contains(&54) && path.contains(&60));
        assert!(path.contains(&20));

        // Cycle: unit 10 sourced from 12, 12 sourced from 10.
        for unit in &mut topology.units {
            if unit.id == 12 {
                unit.sources = vec![10];
            }
        }
        assert!(topology.playback_path().contains(&10));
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
    fn current_request_packs_selector_channel_entity_and_interface() {
        let control = VolumeControl {
            entity: 0x36,
            selector: 0x12,
            channel: 0,
            interface: 0,
            scale: Scale::VendorLinear,
        };
        let set = current_request(&control, true);
        assert_eq!(set.bm_request_type, 0x21);
        assert_eq!(set.b_request, 0x01);
        assert_eq!(set.w_value, 0x1200);
        assert_eq!(set.w_index, 0x3600);
        assert_eq!(set.w_length, 2);
        let get = current_request(&control, false);
        assert_eq!(get.bm_request_type, 0xA1);

        let channel = VolumeControl {
            channel: 3,
            interface: 2,
            entity: 0x0C,
            ..control
        };
        let req = current_request(&channel, true);
        assert_eq!(req.w_value, 0x1203);
        assert_eq!(req.w_index, 0x0C02);

        let range = range_request(0x0C, 0x02, 0);
        assert_eq!((range.bm_request_type, range.b_request), (0xA1, 0x02));
        assert_eq!(range.w_value, 0x0200);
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
    fn decibel_mapping_is_amplitude_and_clamps_to_device_range() {
        let scale = Scale::Decibel {
            min: -32767,
            max: 0,
        };
        assert_eq!(encode(scale, 0.0), Some(-32767));
        assert_eq!(encode(scale, 1.0), Some(0));
        assert_eq!(encode(scale, 0.5), Some(-1541));
        assert!((decode(scale, -1541) - 0.5).abs() < 0.005);
        assert_eq!(decode(scale, -32767), 0.0);
        // A device max below 0 dB caps unity.
        let capped = Scale::Decibel {
            min: -10240,
            max: -256,
        };
        assert_eq!(encode(capped, 1.0), Some(-256));
        assert_eq!(encode(capped, 0.0001), Some(-10240));
    }

    #[test]
    fn select_prefers_vendor_node_when_entity_exists() {
        let topology = parse_topology(&id14_descriptor());
        let control = select_control(Some(0x2708), Some(0x0008), &topology, |_| None).unwrap();
        assert_eq!(
            control,
            VolumeControl {
                entity: 0x36,
                selector: 0x12,
                channel: 0,
                interface: 0,
                scale: Scale::VendorLinear,
            }
        );
        // The MKI PID is in the table too.
        assert_eq!(
            select_control(Some(0x2708), Some(0x0002), &topology, |_| None).map(|c| c.entity),
            Some(0x36)
        );
    }

    #[test]
    fn select_ignores_vendor_node_when_descriptor_lacks_entity() {
        let mut topology = parse_topology(&id14_descriptor());
        topology.units.retain(|unit| unit.id != 0x36);
        assert_eq!(
            select_control(Some(0x2708), Some(0x0008), &topology, |_| None),
            None
        );
    }

    #[test]
    fn select_falls_back_to_feature_unit_master_on_playback_path() {
        let topology = parse_topology(&uac1_descriptor());
        // Unit 7 has master volume and feeds Speaker 9 (external output).
        let control = select_control(Some(0x1234), Some(0x5678), &topology, |entity| {
            assert_eq!(entity, 7);
            Some(range(-10240, 0))
        })
        .unwrap();
        assert_eq!(control.entity, 7);
        assert_eq!(control.selector, FU_VOLUME_SELECTOR);
        assert_eq!(control.channel, 0);
        assert_eq!(control.interface, 0);
        assert_eq!(
            control.scale,
            Scale::Decibel {
                min: -10240,
                max: 0
            }
        );
    }

    #[test]
    fn select_returns_none_without_master_or_range() {
        // iD14 Feature Unit 12 has no master: standard path finds nothing.
        let topology = parse_topology(&id14_descriptor());
        assert_eq!(
            select_control(Some(0x1234), Some(0x5678), &topology, |_| Some(range(0, 1))),
            None
        );
        // Master exists but GET RANGE failed: nothing to map against.
        let uac1 = parse_topology(&uac1_descriptor());
        assert_eq!(select_control(None, None, &uac1, |_| None), None);
    }
}
