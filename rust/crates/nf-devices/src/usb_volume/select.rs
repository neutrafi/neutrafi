use super::parse_topology;
use super::scarlett2;
use super::Scale;
use super::Topology;
use super::Transport;
use super::UacNode;
use super::Unit;
use super::UnitKind;
use super::UsbVolumeControl;
use super::DEFAULT_MIN_RAW;
use super::FU_VOLUME_SELECTOR;
// ---------------------------------------------------------------------------
// Selection
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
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
pub(super) struct Model {
    vendor_id: u16,
    product_id: u16,
    family: Family,
}

pub(super) const AUDIENT: u16 = 0x2708;
pub(super) const FOCUSRITE: u16 = 0x1235;
pub(super) const PRESONUS: u16 = 0x194f;

pub(super) const fn row(vendor_id: u16, product_id: u16, family: Family) -> Model {
    Model {
        vendor_id,
        product_id,
        family,
    }
}

/// Families matched by VID:PID (Scarlett2 models live in `scarlett2::MODELS`).
pub(super) const MODELS: &[Model] = &[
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

pub(super) fn family_control(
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

pub(super) fn feature_unit_control(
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
#[path = "select/tests/rows.rs"]
mod rows;
