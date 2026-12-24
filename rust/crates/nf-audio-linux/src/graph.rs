//! What the engine knows about the PipeWire graph: the Audio/Sink nodes, the
//! application streams and their formats, and the two metadata objects,
//! `default` and `settings`. Pure, so the metadata parsing and the target
//! choice are unit-tested without PipeWire.

use crate::format::Kind;
use crate::routes::Routes;
use crate::volume::{Props, SinkVolume};
use crate::{LinuxAudioError, SINK_NODE_NAME};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Metadata key holding the sink the user or Neutrafi asked for, as JSON.
pub const KEY_CONFIGURED: &str = "default.configured.audio.sink";
/// Metadata key holding the sink the graph actually uses, as JSON.
pub const KEY_EFFECTIVE: &str = "default.audio.sink";
/// Per-node metadata key that pins a stream to a sink, by its serial or name.
pub const KEY_TARGET_OBJECT: &str = "target.object";
/// The older key for the same, by the sink's node id. It counts only while a
/// stream has no `target.object`. A mixer writes both.
pub const KEY_TARGET_NODE: &str = "target.node";
/// Settings metadata keys for the graph clock.
pub const KEY_CLOCK_RATE: &str = "clock.rate";
pub const KEY_CLOCK_QUANTUM: &str = "clock.quantum";

/// Used when the settings metadata has no rate or quantum yet.
pub const FALLBACK_RATE: u32 = 48_000;
pub const FALLBACK_QUANTUM: u32 = 1024;

/// Which of the two metadata objects a property belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meta {
    Default,
    Settings,
}

/// One Audio/Sink node from the registry.
#[derive(Clone, Debug, PartialEq)]
pub struct SinkEntry {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub priority: i32,
    pub rate: Option<u32>,
    /// Channels of the device, 0 until its node has said.
    pub channels: u32,
    /// The node has said that BlueZ drives it.
    pub bluetooth: bool,
    /// The registry id of the card it belongs to, and its device in the card's
    /// profile, once the node has said.
    pub card: Option<(u32, i32)>,
    /// `object.serial`: the id that `target.object` takes, as pipewire-pulse writes it.
    pub serial: Option<u64>,
    /// The channel volumes and mute the node reports, once its Props are read.
    pub volume: Option<SinkVolume>,
}

/// A registry object the engine forgot, and what kind it was.
#[derive(Debug, PartialEq)]
pub enum Removed {
    Sink(SinkEntry),
    Stream(u32),
}

/// A `target.object` value: the metadata type, then the value.
pub type Target = (String, String);

#[derive(Debug, Default)]
pub struct Graph {
    sinks: BTreeMap<u32, SinkEntry>,
    routes: BTreeMap<u32, Routes>,
    streams: BTreeSet<u32>,
    stream_names: HashMap<u32, String>,
    formats: HashMap<u32, Kind>,
    defaults: HashMap<String, String>,
    settings: HashMap<String, String>,
    targets: HashMap<u32, Target>,
    target_nodes: HashMap<u32, String>,
}

impl Graph {
    pub fn add_sink(&mut self, entry: SinkEntry) {
        self.sinks.insert(entry.id, entry);
    }

    #[cfg(test)]
    pub fn add_stream(&mut self, id: u32) {
        self.streams.insert(id);
    }

    pub fn add_stream_named(&mut self, id: u32, name: &str) {
        self.streams.insert(id);
        self.stream_names.insert(id, name.to_owned());
    }

    pub fn stream_name(&self, id: u32) -> Option<&str> {
        self.stream_names.get(&id).map(String::as_str)
    }

    pub fn streams(&self) -> impl Iterator<Item = u32> + '_ {
        self.streams.iter().copied()
    }

    pub fn has_stream(&self, id: u32) -> bool {
        self.streams.contains(&id)
    }

    /// Records the format an output port of node `id` negotiated.
    pub fn set_format(&mut self, id: u32, kind: Kind) {
        self.formats.insert(id, kind);
    }

    /// The negotiated kind of node `id`, once a port has reported one.
    pub fn format(&self, id: u32) -> Option<Kind> {
        self.formats.get(&id).copied()
    }

    /// Records what sink `id` says about itself. Returns its base name when
    /// the number of channels changed.
    pub fn note_sink_info(
        &mut self,
        id: u32,
        channels: u32,
        bluetooth: bool,
        card: Option<(u32, i32)>,
    ) -> Option<String> {
        let sink = self.sinks.get_mut(&id)?;
        sink.bluetooth = bluetooth;
        sink.card = card;
        if sink.channels == channels {
            return None;
        }
        sink.channels = channels;
        Some(base_name(&sink.name).to_owned())
    }

    /// The routes of card `id`, to update.
    pub fn routes_mut(&mut self, id: u32) -> &mut Routes {
        self.routes.entry(id).or_default()
    }

    /// Whether the sound can be heard on this sink: it is an output that is
    /// plugged in, as far as its card can tell.
    fn usable(&self, sink: &SinkEntry) -> bool {
        let routes = |(id, device)| Some((self.routes.get(&id)?, device));
        let plugged = sink.card.and_then(routes);
        is_real(sink) && plugged.is_none_or(|(routes, device)| routes.available(device))
    }

    /// Whether there is a sink with this name that is plugged in.
    pub fn has_usable(&self, name: &str) -> bool {
        self.sink(name).is_some_and(|sink| self.usable(sink))
    }

    /// Merges a Props report of sink `id` into its volume. The mute alone
    /// updates the mute of a known volume.
    pub fn note_sink_props(&mut self, id: u32, props: Props) {
        let Some(sink) = self.sinks.get_mut(&id) else {
            return;
        };
        if let Some(volumes) = props.volumes {
            let mute = props
                .mute
                .or(sink.volume.as_ref().map(|volume| volume.mute))
                .unwrap_or(false);
            sink.volume = Some(SinkVolume { volumes, mute });
        } else if let (Some(mute), Some(volume)) = (props.mute, sink.volume.as_mut()) {
            volume.mute = mute;
        }
    }

    /// Forgets an object by registry id: a sink, a stream, a card, or neither.
    pub fn remove(&mut self, id: u32) -> Option<Removed> {
        self.routes.remove(&id);
        self.formats.remove(&id);
        self.clear_stream(id);
        self.stream_names.remove(&id);
        if let Some(sink) = self.sinks.remove(&id) {
            return Some(Removed::Sink(sink));
        }
        self.streams.remove(&id).then_some(Removed::Stream(id))
    }

    /// Stores one metadata property. `None` removes it.
    pub fn set(&mut self, meta: Meta, key: &str, value: Option<&str>) {
        let map = match meta {
            Meta::Default => &mut self.defaults,
            Meta::Settings => &mut self.settings,
        };
        match value {
            Some(value) => {
                map.insert(key.to_owned(), value.to_owned());
            }
            None => {
                map.remove(key);
            }
        }
    }

    /// Stores or removes the `target.object` of one node.
    pub fn set_target(&mut self, subject: u32, target: Option<Target>) {
        match target {
            Some(target) => self.targets.insert(subject, target),
            None => self.targets.remove(&subject),
        };
    }

    pub fn target(&self, subject: u32) -> Option<&Target> {
        self.targets.get(&subject)
    }

    /// Stores or removes the `target.node` of one node.
    pub fn set_target_node(&mut self, subject: u32, target: Option<&str>) {
        match target {
            Some(target) => self.target_nodes.insert(subject, target.to_owned()),
            None => self.target_nodes.remove(&subject),
        };
    }

    /// Forgets the targets of one node, as the server does when the node goes.
    pub fn clear_stream(&mut self, id: u32) {
        self.targets.remove(&id);
        self.target_nodes.remove(&id);
    }

    /// The sink that a `target.object` value means, by serial or by name.
    pub fn sink_at(&self, target: &str) -> Option<&SinkEntry> {
        match target.trim().parse::<u64>() {
            Ok(serial) => self.sinks.values().find(|sink| sink.serial == Some(serial)),
            Err(_) => self.sink(target),
        }
    }

    /// The sink that stream `id` is pinned to, when it is in the graph.
    pub fn pinned_sink(&self, id: u32) -> Option<&SinkEntry> {
        match self.targets.get(&id) {
            Some((_, target)) => self.sink_at(target),
            None => self.target_node_sink(id),
        }
    }

    /// The sink that the older key of stream `id` names.
    pub fn target_node_sink(&self, id: u32) -> Option<&SinkEntry> {
        let node = self.target_nodes.get(&id)?;
        self.sinks.get(&node.trim().parse().ok()?)
    }

    /// Whether stream `id` is pinned to an output other than Neutrafi. A pin to a
    /// sink that is not there counts for nothing: the session manager plays such
    /// a stream on the default, which is Neutrafi.
    pub fn pinned_elsewhere(&self, id: u32) -> bool {
        self.pinned_sink(id).is_some_and(is_real)
    }

    /// Whether stream `id` has a target that means something: a sink that is there,
    /// or "-1" for the default. A crash of Neutrafi leaves the serial of a sink that
    /// is gone.
    pub fn has_live_target(&self, id: u32) -> bool {
        self.targets
            .get(&id)
            .is_some_and(|(_, value)| value.trim() == "-1" || self.sink_at(value).is_some())
    }

    /// Forgets every property of one metadata object, which went away. The
    /// default object also holds the per-node targets.
    pub fn clear(&mut self, meta: Meta) {
        match meta {
            Meta::Default => {
                self.defaults.clear();
                self.targets.clear();
                self.target_nodes.clear();
            }
            Meta::Settings => self.settings.clear(),
        }
    }

    /// The sink named by `default.configured.audio.sink`, if any. Stored
    /// across time, so its base name is what callers compare.
    pub fn configured_name(&self) -> Option<String> {
        self.defaults
            .get(KEY_CONFIGURED)
            .and_then(|value| parse_name(value))
            .map(|name| base_name(&name).to_owned())
    }

    /// The sink named by `default.audio.sink`, if any, by base name.
    pub fn effective_name(&self) -> Option<String> {
        self.defaults
            .get(KEY_EFFECTIVE)
            .and_then(|value| parse_name(value))
            .map(|name| base_name(&name).to_owned())
    }

    pub fn sink(&self, name: &str) -> Option<&SinkEntry> {
        if let Some(sink) = self.sinks.values().find(|sink| sink.name == name) {
            return Some(sink);
        }
        let wanted = base_name(name);
        if let Some(sink) = self.sinks.values().find(|sink| sink.name == wanted) {
            return Some(sink);
        }
        self.sinks
            .values()
            .find(|sink| base_name(&sink.name) == wanted)
    }

    /// The current full node name for a stored base name, when the sink is in
    /// the graph. Exact matches win over base-name matches.
    pub fn full_name(&self, name: &str) -> String {
        self.sink(name)
            .map_or_else(|| name.to_owned(), |sink| sink.name.clone())
    }

    pub fn sinks(&self) -> impl Iterator<Item = &SinkEntry> {
        self.sinks.values()
    }

    /// The `object.serial` of the Neutrafi sink, once it is in the graph.
    pub fn neutrafi_serial(&self) -> Option<u64> {
        self.sink(SINK_NODE_NAME).and_then(|sink| sink.serial)
    }

    pub fn clock_rate(&self) -> Option<u32> {
        self.settings.get(KEY_CLOCK_RATE)?.trim().parse().ok()
    }

    pub fn clock_quantum(&self) -> Option<u32> {
        self.settings.get(KEY_CLOCK_QUANTUM)?.trim().parse().ok()
    }
}

/// The name without WirePlumber's duplicate suffix: `.N` at the end, as in
/// `alsa_output.x.iec958-stereo.99` (base `alsa_output.x.iec958-stereo`).
pub fn base_name(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((base, digits))
            if !base.is_empty()
                && !digits.is_empty()
                && digits.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            base
        }
        _ => name,
    }
}

/// Reads the `name` of a `{"name":"..."}` metadata value. Empty names are none.
pub fn parse_name(value: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(value).ok()?;
    let name = json.get("name")?.as_str()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// The metadata value that names a sink: `{"name":"..."}`.
pub fn format_name(name: &str) -> String {
    serde_json::json!({ "name": name }).to_string()
}

/// True when a `target.object` value still points at Neutrafi.
pub fn points_to_neutrafi(value: &str, neutrafi_serial: Option<u64>) -> bool {
    let value = value.trim();
    base_name(value) == SINK_NODE_NAME
        || matches!((value.parse::<u64>(), neutrafi_serial), (Ok(id), Some(serial)) if id == serial)
}

/// A sink that can be an output: any Audio/Sink except Neutrafi itself.
fn is_real(sink: &SinkEntry) -> bool {
    base_name(&sink.name) != SINK_NODE_NAME
}

/// Picks the output target. `previous` (the configured default before
/// Neutrafi took over) and then the current effective default win when they
/// name a real sink that exists. Otherwise the highest `priority.session` real
/// sink; ties go to the lowest registry id. An output that is not plugged in is
/// taken only when no other is there, so that Neutrafi also starts while the
/// only monitor sleeps. `None` means no output exists.
/// The result is the stored base name; callers resolve it to the current node
/// name only when talking to PipeWire.
pub fn choose_target(graph: &Graph, previous: Option<String>) -> Option<String> {
    let preferred: Vec<String> = previous.into_iter().chain(graph.effective_name()).collect();
    let choose = |allowed: &dyn Fn(&SinkEntry) -> bool| {
        preferred
            .iter()
            .filter_map(|name| graph.sink(name))
            .find(|sink| allowed(sink))
            .or_else(|| {
                graph
                    .sinks()
                    .filter(|sink| allowed(sink))
                    .max_by(|a, b| a.priority.cmp(&b.priority).then(b.id.cmp(&a.id)))
            })
            .map(|sink| base_name(&sink.name).to_owned())
    };
    choose(&|sink| graph.usable(sink)).or_else(|| choose(&is_real))
}

/// Refuses Neutrafi's own sink as the output. The playback stream would then
/// feed the capture stream that feeds it: a loop.
pub fn check_target(name: &str) -> Result<(), LinuxAudioError> {
    if base_name(name) == SINK_NODE_NAME {
        return Err(LinuxAudioError::NoOutput);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
