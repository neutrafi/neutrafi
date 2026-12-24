//! Device queries. Each call opens its own short PipeWire connection on the
//! calling thread, reads the nodes and the default metadata, and closes it.
//! Nothing is cached, so a device plugged in later shows up on the next call.

use super::backend;
use super::live;
use super::map::{self, NodeProps};
use crate::graph::{base_name, parse_name, KEY_CLOCK_RATE, KEY_EFFECTIVE};
use crate::SINK_NODE_NAME;
use nf_measure::{InputDevice, MeasureError};
use pipewire::context::ContextRc;
use pipewire::core::{CoreRc, PW_ID_CORE};
use pipewire::main_loop::MainLoopRc;
use pipewire::metadata::{Metadata, MetadataListener};
use pipewire::node::{Node, NodeChangeMask, NodeListener};
use pipewire::registry::{GlobalObject, RegistryRc};
use pipewire::spa::utils::dict::DictRef;
use pipewire::types::ObjectType;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// Metadata key of the source the graph uses by default.
const KEY_DEFAULT_SOURCE: &str = "default.audio.source";
/// Most sync rounds one listing may take. A round is a round trip to the
/// server, so this bounds the work, not the time.
const MAX_SYNC_ROUNDS: u32 = 1000;

/// Everything one query reads from the graph.
#[derive(Debug, Default)]
pub(super) struct Listing {
    pub(super) nodes: Vec<NodeProps>,
    /// The sink the graph uses. It is Neutrafi's own sink while live runs.
    pub(super) default_sink: Option<String>,
    pub(super) default_source: Option<String>,
    pub(super) clock_rate: Option<u32>,
}

/// Node proxies and their info listeners, plus the metadata proxies. They must
/// live until the query ends, so they are kept here.
#[derive(Default)]
struct Keep {
    nodes: Vec<(Node, NodeListener)>,
    metadata: Vec<(Metadata, MetadataListener)>,
}

#[derive(Default)]
struct Collected {
    nodes: BTreeMap<u32, NodeProps>,
    /// Node proxies bound, and the ones whose info has arrived.
    bound: HashSet<u32>,
    described: HashSet<u32>,
    /// Info and property events received so far.
    events: u64,
    defaults: HashMap<String, String>,
    settings: HashMap<String, String>,
}

impl Collected {
    /// Bound nodes whose info has not arrived yet.
    fn missing(&self) -> usize {
        self.bound.difference(&self.described).count()
    }
}

/// Reads the graph once.
pub(super) fn list() -> Result<Listing, MeasureError> {
    crate::conn::init();
    let ml = MainLoopRc::new(None).map_err(backend)?;
    let context = ContextRc::new(&ml, None).map_err(backend)?;
    let core = context.connect_rc(None).map_err(backend)?;
    let registry = core.get_registry_rc().map_err(backend)?;
    let collected = Rc::new(RefCell::new(Collected::default()));
    let keep = Rc::new(RefCell::new(Keep::default()));
    let _listener = {
        let (reg, collected, keep) = (registry.clone(), collected.clone(), keep.clone());
        registry
            .add_listener_local()
            .global(move |global| on_global(&reg, &collected, &keep, global))
            .register()
    };
    settle_all(&core, &ml, &collected)?;
    let collected = collected.borrow();
    Ok(Listing {
        nodes: collected.nodes.values().cloned().collect(),
        default_sink: collected
            .defaults
            .get(KEY_EFFECTIVE)
            .and_then(|v| parse_name(v)),
        default_source: collected
            .defaults
            .get(KEY_DEFAULT_SOURCE)
            .and_then(|v| parse_name(v)),
        clock_rate: collected
            .settings
            .get(KEY_CLOCK_RATE)
            .and_then(|v| v.trim().parse().ok()),
    })
}

fn on_global(
    registry: &RegistryRc,
    collected: &Rc<RefCell<Collected>>,
    keep: &Rc<RefCell<Keep>>,
    global: &GlobalObject<&DictRef>,
) {
    let Some(props) = global.props else {
        return;
    };
    match global.type_ {
        ObjectType::Node => {
            let class = props.get("media.class").unwrap_or_default();
            if !class.starts_with("Audio/Source") && class != "Audio/Sink" {
                return;
            }
            let Ok(node) = registry.bind::<Node, _>(global) else {
                return;
            };
            collected.borrow_mut().bound.insert(global.id);
            let collected = collected.clone();
            let listener = node
                .add_listener_local()
                .info(move |info| {
                    let mut collected = collected.borrow_mut();
                    collected.described.insert(info.id());
                    collected.events += 1;
                    // Later events may carry no props: keep the last full set.
                    if info.change_mask().contains(NodeChangeMask::PROPS) {
                        if let Some(props) = info.props() {
                            let entry = node_props(info.id(), props);
                            collected.nodes.insert(info.id(), entry);
                        }
                    }
                })
                .register();
            keep.borrow_mut().nodes.push((node, listener));
        }
        ObjectType::Metadata => {
            let is_default = match props.get("metadata.name") {
                Some("default") => true,
                Some("settings") => false,
                _ => return,
            };
            let Ok(proxy) = registry.bind::<Metadata, _>(global) else {
                return;
            };
            let collected = collected.clone();
            let listener = proxy
                .add_listener_local()
                .property(move |subject, key, _type, value| {
                    let mut collected = collected.borrow_mut();
                    collected.events += 1;
                    let map = if is_default {
                        &mut collected.defaults
                    } else {
                        &mut collected.settings
                    };
                    match (key, value) {
                        (Some(key), Some(value)) => {
                            map.insert(key.to_owned(), value.to_owned());
                        }
                        (Some(key), None) => {
                            map.remove(key);
                        }
                        (None, _) if subject == 0 => map.clear(),
                        // An application closed; its keys are not kept here.
                        (None, _) => {}
                    }
                    0
                })
                .register();
            keep.borrow_mut().metadata.push((proxy, listener));
        }
        _ => {}
    }
}

fn node_props(id: u32, props: &DictRef) -> NodeProps {
    let name = props.get("node.name").unwrap_or_default().to_owned();
    NodeProps {
        id,
        description: props
            .get("node.description")
            .map_or_else(|| name.clone(), str::to_owned),
        name,
        source: props
            .get("media.class")
            .is_some_and(|class| class.starts_with("Audio/Source")),
        channels: map::channel_count(props.get("audio.channels"), props.get("audio.position")),
        rate: props.get("audio.rate").and_then(|value| value.parse().ok()),
        bus: props.get("device.bus").map(str::to_owned),
        api: props.get("device.api").map(str::to_owned),
        is_virtual: props.get("node.virtual") == Some("true"),
    }
}

/// Runs the loop until the server has answered a sync sent now.
fn settle(core: &CoreRc, ml: &MainLoopRc) -> Result<(), MeasureError> {
    let done = Rc::new(Cell::new(false));
    let failure: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let pending = core.sync(0).map_err(backend)?;
    let (flag, quit, failed, fail_quit) = (done.clone(), ml.clone(), failure.clone(), ml.clone());
    let _listener = core
        .add_listener_local()
        .done(move |id, seq| {
            if id == PW_ID_CORE && seq == pending {
                flag.set(true);
                quit.quit();
            }
        })
        .error(move |id, _seq, _res, message| {
            if id == PW_ID_CORE {
                *failed.borrow_mut() = Some(message.to_owned());
                fail_quit.quit();
            }
        })
        .register();
    while !done.get() {
        ml.run();
        if let Some(message) = failure.borrow_mut().take() {
            return Err(MeasureError::Backend(format!("PipeWire: {message}")));
        }
    }
    Ok(())
}

/// Syncs until the server has sent everything for the globals bound so far:
/// every bound node has described itself, and a round brings no new event.
/// A node's info can arrive after the sync that answers its bind, so one
/// round is not enough under load.
fn settle_all(
    core: &CoreRc,
    ml: &MainLoopRc,
    collected: &Rc<RefCell<Collected>>,
) -> Result<(), MeasureError> {
    for _ in 0..MAX_SYNC_ROUNDS {
        let before = collected.borrow().events;
        settle(core, ml)?;
        let collected = collected.borrow();
        if collected.missing() == 0 && collected.events == before {
            return Ok(());
        }
    }
    Err(MeasureError::Backend(
        "PipeWire did not finish describing the graph".into(),
    ))
}

/// Every input device, in registry order.
pub(super) fn list_input_devices() -> Result<Vec<InputDevice>, MeasureError> {
    let listing = list()?;
    Ok(listing
        .nodes
        .iter()
        .filter_map(|node| {
            map::input_device(node, listing.default_source.as_deref(), listing.clock_rate)
        })
        .collect())
}

/// The default output's `node.name` without a duplicate suffix, as every other
/// part of Neutrafi names an output. While Neutrafi's own sink is the default,
/// the device the live engine plays to.
pub(super) fn default_output_uid() -> Result<String, MeasureError> {
    let listing = list()?;
    let sink = listing
        .default_sink
        .ok_or_else(|| MeasureError::Backend("there is no default output device".into()))?;
    let sink = base_name(&sink);
    if sink != SINK_NODE_NAME {
        return Ok(sink.to_owned());
    }
    live::target().ok_or_else(|| {
        MeasureError::Backend(
            "Neutrafi is the default output, but it is not playing to a device".into(),
        )
    })
}

pub(super) fn output_channel_count(uid: &str) -> Result<u32, MeasureError> {
    let node = output_node(uid)?;
    if node.channels == 0 {
        return Err(MeasureError::Backend(format!(
            "output device {uid} reports no channels"
        )));
    }
    Ok(node.channels)
}

/// The input node named `uid`, as the list shows it.
pub(super) fn input_node(uid: &str) -> Result<NodeProps, MeasureError> {
    list()?
        .nodes
        .into_iter()
        .find(|node| node.name == uid && map::is_input(node))
        .ok_or_else(|| MeasureError::Backend(format!("input device not found: {uid}")))
}

/// The sink named `uid`, which may be Neutrafi's own. `uid` can leave out the
/// duplicate suffix that the node has; an exact name wins.
pub(super) fn output_node(uid: &str) -> Result<NodeProps, MeasureError> {
    let mut nodes = list()?.nodes;
    nodes.retain(|node| !node.source && base_name(&node.name) == base_name(uid));
    nodes.sort_by_key(|node| node.name != uid);
    nodes
        .into_iter()
        .next()
        .ok_or_else(|| MeasureError::Backend(format!("output device not found: {uid}")))
}
