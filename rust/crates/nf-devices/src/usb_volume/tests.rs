use super::*;
use proptest::prelude::*;

pub(super) fn mutated_descriptor(seed: Vec<u8>) -> impl Strategy<Value = Vec<u8>> {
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
pub(super) fn id14_descriptor() -> Vec<u8> {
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
            26, 0x24, 0x06, 12, 54, 0, 0, 0, 0, 0x0C, 0, 0, 0, 0x0C, 0, 0, 0, 0x0C, 0, 0, 0, 0x0C,
            0, 0, 0, 0,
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
pub(super) fn uac1_descriptor() -> Vec<u8> {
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

    pub(super) fn writes(&self) -> Vec<(ControlRequest, Vec<u8>)> {
        self.requests
            .iter()
            .zip(&self.payloads)
            .filter(|(request, _)| request.bm_request_type & 0x80 == 0)
            .map(|(request, data)| (*request, data.clone()))
            .collect()
    }
}

impl<S> Transport for MockTransport<S> {
    fn control(&mut self, request: ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError> {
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

pub(super) fn stall() -> DeviceError {
    DeviceError::Io("stalled".to_string())
}

pub(super) fn uac_handler(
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

pub(super) fn uac(cur: Option<i16>, range: Option<(i16, i16)>) -> MockTransport<Uac> {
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
pub(super) fn write_only() -> MockTransport<()> {
    MockTransport::new((), |_, request, data| {
        if request.bm_request_type & 0x80 != 0 {
            Err(stall())
        } else {
            Ok(data.len())
        }
    })
}

pub(super) fn uac_control(control: &Option<UsbVolumeControl>) -> &UacNode {
    match control {
        Some(UsbVolumeControl::Uac(node)) => node,
        other => panic!("expected a UAC control, got {other:?}"),
    }
}

#[test]
pub(super) fn uac2_topology_finds_units_and_feature_volumes() {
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
pub(super) fn terminals_and_pinned_units_are_classified() {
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
pub(super) fn uac1_feature_unit_reads_master_and_channel_bits() {
    let topology = parse_topology(&uac1_descriptor());
    assert!(!topology.is_uac2);
    let fu = topology.units.iter().find(|u| u.id == 7).unwrap();
    assert_eq!(fu.kind, UnitKind::Feature);
    assert_eq!(fu.sources, vec![3]);
    assert!(fu.master_volume);
    assert_eq!(fu.channel_volumes, vec![1]);
}

#[test]
pub(super) fn truncated_and_corrupt_descriptors_stop_without_panicking() {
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
pub(super) fn range_parses_subranges_and_rejects_empty_or_flat() {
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
pub(super) fn vendor_linear_mapping_round_trips_clamps_and_uses_little_endian() {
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
pub(super) fn playback_path_excludes_capture_and_survives_cycles() {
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
pub(super) fn vendor_interface_is_first_class_ff_altsetting_0() {
    let mut blob = id14_descriptor();
    assert_eq!(parse_topology(&blob).vendor_interface, None);
    blob.extend([9, 0x04, 5, 1, 0, 0xFF, 0, 0, 0]); // alt 1: ignored
    blob.extend([9, 0x04, 6, 0, 0, 0xFF, 0, 0, 0]);
    blob.extend([9, 0x04, 7, 0, 0, 0xFF, 0, 0, 0]);
    assert_eq!(parse_topology(&blob).vendor_interface, Some(6));
}

mod descriptor_units;
mod level_edges;
