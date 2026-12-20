//! Pure rules that turn PipeWire node properties into the platform-neutral
//! device types. No PipeWire calls here, so the rules are unit tested alone.

use crate::{OUTPUT_NODE_NAME, SINK_NODE_NAME};
use nf_measure::{InputDevice, TransportType};

/// The node properties the rules read. `devices.rs` fills it from the registry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct NodeProps {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) description: String,
    /// `Audio/Source`, as opposed to `Audio/Sink`.
    pub(super) source: bool,
    /// `audio.channels`; 0 when the node does not say.
    pub(super) channels: u32,
    /// `audio.rate` when the node reports one.
    pub(super) rate: Option<u32>,
    /// `device.bus`, for example `usb`, `bluetooth` or `pci`.
    pub(super) bus: Option<String>,
    /// `device.api`, for example `alsa` or `bluez5`.
    pub(super) api: Option<String>,
    /// `node.virtual`: a node that is not backed by hardware.
    pub(super) is_virtual: bool,
}

/// The channel count of a node: `audio.channels` when it is set, else the
/// number of names in `audio.position` (`[ FL FR ]` is 2). Null sinks report
/// only the positions.
pub(super) fn channel_count(channels: Option<&str>, position: Option<&str>) -> u32 {
    if let Some(count) = channels.and_then(|value| value.trim().parse().ok()) {
        return count;
    }
    position.map_or(0, |value| {
        value
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|name| !name.is_empty())
            .count() as u32
    })
}

/// A node that can record: a source that is not a monitor, not one of
/// Neutrafi's own nodes, and reports at least one channel.
pub(super) fn is_input(node: &NodeProps) -> bool {
    node.source
        && node.channels > 0
        && !node.name.ends_with(".monitor")
        && node.name != SINK_NODE_NAME
        && node.name != OUTPUT_NODE_NAME
}

/// The device list entry for an input node. `rate` falls back to the graph
/// clock, and 0 when neither is known. `available_sample_rates` stays empty:
/// the rates a node offers are not read yet.
pub(super) fn input_device(
    node: &NodeProps,
    default_source: Option<&str>,
    clock_rate: Option<u32>,
) -> Option<InputDevice> {
    if !is_input(node) {
        return None;
    }
    let rate = node.rate.or(clock_rate).unwrap_or(0);
    Some(InputDevice {
        uid: node.name.clone(),
        name: node.description.clone(),
        input_channels: node.channels,
        output_channels: 0,
        transport: transport(node),
        nominal_sample_rate: f64::from(rate),
        available_sample_rates: Vec::new(),
        is_default: default_source == Some(node.name.as_str()),
    })
}

/// How the device reaches the machine. USB, Bluetooth and PCI buses map to
/// their transport; a virtual node is `Virtual`; anything else is `Unknown`.
pub(super) fn transport(node: &NodeProps) -> TransportType {
    if node.is_virtual {
        return TransportType::Virtual;
    }
    match node.bus.as_deref() {
        Some("usb") => TransportType::Usb,
        Some("bluetooth") => TransportType::Bluetooth,
        Some("pci") => TransportType::BuiltIn,
        Some(_) => TransportType::Unknown,
        None if node.api.as_deref() == Some("bluez5") => TransportType::Bluetooth,
        None => TransportType::Unknown,
    }
}

#[cfg(test)]
mod tests;
