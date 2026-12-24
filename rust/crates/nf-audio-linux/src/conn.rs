//! One PipeWire connection on the thread that makes it: main loop, core,
//! registry, the `default` and `settings` metadata, and the proxies the engine
//! reads (sink Props, stream port formats). PipeWire objects are not `Send`, so
//! nothing here leaves its thread.

use crate::format::kind_of;
use crate::graph::{self, base_name, Graph, Meta, Removed, SinkEntry, Target};
use crate::measurement::channel_count;
use crate::routes;
use crate::volume::read_props;
use crate::{LinuxAudioError, OUTPUT_NODE_NAME};
use pipewire::context::ContextRc;
use pipewire::core::{CoreRc, PW_ID_CORE};
use pipewire::device::{Device, DeviceChangeMask, DeviceListener};
use pipewire::main_loop::MainLoopRc;
use pipewire::metadata::{Metadata, MetadataListener};
use pipewire::node::{Node, NodeChangeMask, NodeListener};
use pipewire::port::{Port, PortListener};
use pipewire::registry::{GlobalObject, Listener, RegistryRc};
use pipewire::spa::param::{ParamInfoFlags, ParamType};
use pipewire::spa::utils::dict::DictRef;
use pipewire::types::ObjectType;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;
use std::time::{Duration, Instant};

/// What a metadata or registry event changed, for the engine to act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `default.configured.audio.sink` now names this sink; `None` when cleared.
    Configured(Option<String>),
    /// A sink with this name appeared.
    SinkAdded(String),
    /// The sink with this name went away.
    SinkRemoved { name: String, bluetooth: bool },
    /// The sink with this name said how many channels it has.
    SinkChannels(String),
    /// What can be plugged in may have changed: a card sent its routes, or a
    /// sink named its card.
    Routes,
    /// An application stream appeared, or one of its ports reported a format.
    Stream(u32),
    /// The `target.object` of a node was removed.
    Unpinned(u32),
    /// An application stream went away.
    StreamRemoved(u32),
    /// The `default` metadata went away: the session manager restarted.
    DefaultsGone,
    /// A `default` metadata came back after it had gone.
    DefaultsBack,
}

/// Receives changes after the graph model has been updated. The engine sets it
/// once its state exists.
pub type Observer = Rc<dyn Fn(Change)>;

struct Bound {
    id: u32,
    meta: Meta,
    proxy: Metadata,
    _listener: MetadataListener,
}

/// Proxies kept for their listeners: one per sink (its Props), one per card (its
/// routes) and one per output port (its formats). A proxy's listener stops when the proxy drops.
#[derive(Default)]
struct Held {
    nodes: Vec<(u32, Node, NodeListener)>,
    cards: Vec<(u32, Rc<Device>, DeviceListener)>,
    ports: Vec<(u32, Port, PortListener)>,
}

/// Handle on the metadata proxies, for writes from the control side.
#[derive(Clone)]
pub struct Defaults {
    bound: Rc<RefCell<Vec<Bound>>>,
}

impl Defaults {
    /// Sets `default.configured.audio.sink`. `None` clears it. Fails when the
    /// `default` metadata is not bound: nothing would be written.
    pub fn write_configured(&self, name: Option<&str>) -> Result<(), LinuxAudioError> {
        self.with_default(|proxy| match name {
            Some(name) => proxy.set_property(
                0,
                graph::KEY_CONFIGURED,
                Some("Spa:String:JSON"),
                Some(&graph::format_name(name)),
            ),
            None => proxy.set_property(0, graph::KEY_CONFIGURED, None, None),
        })
    }

    /// Sets or clears the `target.object` of one node: where the session
    /// manager routes that stream. `target` is the metadata type and the value.
    /// `saved` is the node id of the sink that the user gave the app. The session
    /// manager routes by `target.object`, but it saves whichever of the two keys
    /// changed last as the output of the app, for the next time it opens. So
    /// `target.node` comes last, and goes away first, because writing the value
    /// that is there already is no change.
    pub fn write_target(
        &self,
        subject: u32,
        target: Option<(&str, &str)>,
        saved: Option<u32>,
    ) -> Result<(), LinuxAudioError> {
        self.with_default(|proxy| {
            proxy.set_property(subject, graph::KEY_TARGET_NODE, None, None);
            proxy.set_property(
                subject,
                graph::KEY_TARGET_OBJECT,
                target.map(|(ty, _)| ty),
                target.map(|(_, value)| value),
            );
            if let Some(sink) = saved {
                let sink = sink.to_string();
                proxy.set_property(subject, graph::KEY_TARGET_NODE, Some("Spa:Id"), Some(&sink));
            }
        })
    }

    fn with_default(&self, write: impl FnOnce(&Metadata)) -> Result<(), LinuxAudioError> {
        let bound = self.bound.borrow();
        let defaults = bound
            .iter()
            .find(|item| item.meta == Meta::Default)
            .ok_or_else(|| {
                LinuxAudioError::Unavailable("the default output metadata is missing".into())
            })?;
        write(&defaults.proxy);
        Ok(())
    }
}

pub struct Conn {
    pub ml: MainLoopRc,
    pub core: CoreRc,
    pub graph: Rc<RefCell<Graph>>,
    pub defaults: Defaults,
    observer: Rc<RefCell<Option<Observer>>>,
    _held: Rc<RefCell<Held>>,
    _context: ContextRc,
    _listener: Listener,
}

static INIT: Once = Once::new();

pub fn init() {
    INIT.call_once(pipewire::init);
}

fn unavailable(err: pipewire::Error) -> LinuxAudioError {
    LinuxAudioError::Unavailable(err.to_string())
}

fn pipewire_error(err: pipewire::Error) -> LinuxAudioError {
    LinuxAudioError::PipeWire(err.to_string())
}

/// Everything the registry callbacks share.
#[derive(Clone)]
struct Shared {
    core: CoreRc,
    registry: RegistryRc,
    graph: Rc<RefCell<Graph>>,
    bound: Rc<RefCell<Vec<Bound>>>,
    held: Rc<RefCell<Held>>,
    observer: Rc<RefCell<Option<Observer>>>,
}

impl Conn {
    /// Connects and starts the registry listener. Nothing is known until
    /// [`Conn::settle`] has run.
    pub fn open() -> Result<Self, LinuxAudioError> {
        init();
        let ml = MainLoopRc::new(None).map_err(unavailable)?;
        let context = ContextRc::new(&ml, None).map_err(unavailable)?;
        let core = context.connect_rc(None).map_err(unavailable)?;
        let registry = core.get_registry_rc().map_err(pipewire_error)?;
        let shared = Shared {
            core: core.clone(),
            registry: registry.clone(),
            graph: Rc::new(RefCell::new(Graph::default())),
            bound: Rc::new(RefCell::new(Vec::new())),
            held: Rc::new(RefCell::new(Held::default())),
            observer: Rc::new(RefCell::new(None)),
        };
        let listener = {
            let (add, remove) = (shared.clone(), shared.clone());
            registry
                .add_listener_local()
                .global(move |global| on_global(&add, global))
                .global_remove(move |id| on_remove(&remove, id))
                .register()
        };
        Ok(Self {
            ml,
            core,
            graph: shared.graph,
            defaults: Defaults {
                bound: shared.bound,
            },
            observer: shared.observer,
            _held: shared.held,
            _context: context,
            _listener: listener,
        })
    }

    /// Waits until the session manager has published the `default` metadata,
    /// or `timeout` passes.
    pub fn wait_for_default_metadata(&self, timeout: Duration) -> Result<(), LinuxAudioError> {
        let deadline = Instant::now() + timeout;
        loop {
            self.sync_and_wait()?;
            if self
                .defaults
                .bound
                .borrow()
                .iter()
                .any(|item| item.meta == Meta::Default)
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(LinuxAudioError::Unavailable(
                    "no session manager published the default output".into(),
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn set_observer(&self, observer: Observer) {
        *self.observer.borrow_mut() = Some(observer);
    }

    /// Drops the observer. The callbacks it reaches no longer run into the
    /// engine, which breaks the reference cycle between them.
    pub fn clear_observer(&self) {
        *self.observer.borrow_mut() = None;
    }

    /// Runs the loop until the server has answered everything sent so far, three
    /// times: for the registry, for the metadata values and what the objects say
    /// about themselves, and for the routes of the cards.
    pub fn settle(&self) -> Result<(), LinuxAudioError> {
        for _ in 0..3 {
            self.sync_and_wait()?;
        }
        Ok(())
    }

    /// Blocks, running the loop, until the server answers a sync.
    pub fn sync_and_wait(&self) -> Result<(), LinuxAudioError> {
        let answer: Rc<RefCell<Option<Result<(), String>>>> = Rc::new(RefCell::new(None));
        let pending = self.core.sync(0).map_err(pipewire_error)?;
        let (ml, ml_failed, done, failed) = (
            self.ml.clone(),
            self.ml.clone(),
            answer.clone(),
            answer.clone(),
        );
        let _listener = self
            .core
            .add_listener_local()
            .done(move |id, seq| {
                if id == PW_ID_CORE && seq == pending {
                    *done.borrow_mut() = Some(Ok(()));
                    ml.quit();
                }
            })
            .error(move |id, _seq, _res, message| {
                if id == PW_ID_CORE {
                    *failed.borrow_mut() = Some(Err(message.to_owned()));
                    ml_failed.quit();
                }
            })
            .register();
        while answer.borrow().is_none() {
            self.ml.run();
        }
        let result = answer.borrow_mut().take();
        match result {
            Some(Ok(())) | None => Ok(()),
            Some(Err(message)) => Err(LinuxAudioError::PipeWire(message)),
        }
    }
}

fn on_global(shared: &Shared, global: &GlobalObject<&DictRef>) {
    let Some(props) = global.props else {
        return;
    };
    match global.type_ {
        ObjectType::Node => on_node(shared, global, props),
        ObjectType::Device if props.get("media.class") == Some("Audio/Device") => {
            on_card(shared, global);
        }
        ObjectType::Port if props.get("port.direction") == Some("out") => {
            on_port(shared, global, props);
        }
        ObjectType::Metadata => on_metadata(shared, global, props),
        _ => {}
    }
}

fn on_node(shared: &Shared, global: &GlobalObject<&DictRef>, props: &DictRef) {
    match props.get("media.class") {
        Some("Audio/Sink") => {
            let name = props.get("node.name").unwrap_or_default().to_owned();
            let entry = SinkEntry {
                id: global.id,
                description: props
                    .get("node.description")
                    .map_or_else(|| name.clone(), str::to_owned),
                name: name.clone(),
                priority: props
                    .get("priority.session")
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0),
                rate: props.get("audio.rate").and_then(|value| value.parse().ok()),
                // The registry leaves the channels out; the node says them.
                channels: 0,
                bluetooth: false,
                card: None,
                serial: props
                    .get("object.serial")
                    .and_then(|value| value.parse().ok()),
                volume: None,
            };
            shared.graph.borrow_mut().add_sink(entry);
            bind_sink_props(shared, global);
            notify(
                &shared.observer,
                Change::SinkAdded(base_name(&name).to_owned()),
            );
        }
        Some("Stream/Output/Audio")
            if base_name(props.get("node.name").unwrap_or_default()) != OUTPUT_NODE_NAME =>
        {
            let name = props.get("node.name").unwrap_or_default();
            shared
                .graph
                .borrow_mut()
                .add_stream_named(global.id, base_name(name));
            // PipeWire 1.0 sends no metadata of an object before the client has
            // answered since it was announced. The saved output of an app comes
            // right after its stream.
            let _ = shared.core.sync(0);
            notify(&shared.observer, Change::Stream(global.id));
        }
        _ => {}
    }
}

/// Follows a sink's description and Props, so the engine knows the format it plays
/// and its volume when it takes over.
fn bind_sink_props(shared: &Shared, global: &GlobalObject<&DictRef>) {
    let Ok(node) = shared.registry.bind::<Node, _>(global) else {
        return;
    };
    node.subscribe_params(&[ParamType::Props]);
    let (graph, id) = (shared.graph.clone(), global.id);
    let (described, observer) = (shared.graph.clone(), shared.observer.clone());
    let listener = node
        .add_listener_local()
        .info(move |info| {
            if !info.change_mask().contains(NodeChangeMask::PROPS) {
                return;
            }
            let Some(props) = info.props() else { return };
            let channels = channel_count(props.get("audio.channels"), props.get("audio.position"));
            let bluetooth = props.get("device.api") == Some("bluez5");
            let number = |key| props.get(key).and_then(|value| value.parse().ok());
            let device = props.get("card.profile.device");
            let card = number("device.id").zip(device.and_then(|value| value.parse().ok()));
            let changed = described
                .borrow_mut()
                .note_sink_info(id, channels, bluetooth, card);
            if let Some(name) = changed {
                notify(&observer, Change::SinkChannels(name));
            }
            if card.is_some() {
                notify(&observer, Change::Routes);
            }
        })
        .param(move |_seq, kind, _index, _next, param| {
            if kind != ParamType::Props {
                return;
            }
            if let Some(props) = param.and_then(|pod| read_props(pod.as_bytes())) {
                graph.borrow_mut().note_sink_props(id, props);
            }
        })
        .register();
    shared.held.borrow_mut().nodes.push((id, node, listener));
}

/// Follows the routes of a card, which say what is plugged in. The card tells
/// that its lists changed, and sends them when it is asked.
fn on_card(shared: &Shared, global: &GlobalObject<&DictRef>) {
    let Ok(card) = shared.registry.bind::<Device, _>(global) else {
        return;
    };
    let card = Rc::new(card);
    let (asked, id) = (Rc::downgrade(&card), global.id);
    let (graph, observer) = (shared.graph.clone(), shared.observer.clone());
    let listener = card
        .add_listener_local()
        .info(move |info| {
            if !info.change_mask().contains(DeviceChangeMask::PARAMS) {
                return;
            }
            let Some(card) = asked.upgrade() else { return };
            for param in info.params() {
                let readable = param.flags().contains(ParamInfoFlags::READ);
                if readable && routes::PARAMS.contains(&param.id()) {
                    card.enum_params(0, Some(param.id()), 0, u32::MAX);
                }
            }
        })
        .param(move |seq, kind, _index, _next, param| {
            let Some(param) = param else { return };
            graph
                .borrow_mut()
                .routes_mut(id)
                .note(seq, kind, param.as_bytes());
            notify(&observer, Change::Routes);
        })
        .register();
    shared.held.borrow_mut().cards.push((id, card, listener));
}

/// Follows the format one output port negotiates.
fn on_port(shared: &Shared, global: &GlobalObject<&DictRef>, props: &DictRef) {
    let Some(node) = props
        .get("node.id")
        .and_then(|value| value.parse::<u32>().ok())
    else {
        return;
    };
    let Ok(port) = shared.registry.bind::<Port, _>(global) else {
        return;
    };
    port.subscribe_params(&[ParamType::Format]);
    let (graph, observer) = (shared.graph.clone(), shared.observer.clone());
    let listener = port
        .add_listener_local()
        .param(move |_seq, _kind, _index, _next, param| {
            let Some(kind) = param.and_then(|pod| kind_of(pod.as_bytes())) else {
                return;
            };
            {
                let mut graph = graph.borrow_mut();
                graph.set_format(node, kind);
                if !graph.has_stream(node) {
                    return;
                }
            }
            notify(&observer, Change::Stream(node));
        })
        .register();
    shared
        .held
        .borrow_mut()
        .ports
        .push((global.id, port, listener));
}

fn on_metadata(shared: &Shared, global: &GlobalObject<&DictRef>, props: &DictRef) {
    let meta = match props.get("metadata.name") {
        Some("default") => Meta::Default,
        Some("settings") => Meta::Settings,
        _ => return,
    };
    let Ok(proxy) = shared.registry.bind::<Metadata, _>(global) else {
        return;
    };
    let (graph, observer) = (shared.graph.clone(), shared.observer.clone());
    let listener = proxy
        .add_listener_local()
        .property(move |subject, key, ty, value| {
            on_property(&graph, &observer, meta, subject, key, ty, value);
            0
        })
        .register();
    shared.bound.borrow_mut().push(Bound {
        id: global.id,
        meta,
        proxy,
        _listener: listener,
    });
    // Before the engine is attached this is the first bind; after it, the
    // session manager has come back and the engine must take over again.
    if meta == Meta::Default {
        notify(&shared.observer, Change::DefaultsBack);
    }
}

fn on_property(
    graph: &Rc<RefCell<Graph>>,
    observer: &Rc<RefCell<Option<Observer>>>,
    meta: Meta,
    subject: u32,
    key: Option<&str>,
    ty: Option<&str>,
    value: Option<&str>,
) {
    match (meta, key) {
        (Meta::Default, Some(graph::KEY_TARGET_OBJECT)) => {
            let target: Option<Target> =
                value.map(|value| (ty.unwrap_or_default().to_owned(), value.to_owned()));
            graph.borrow_mut().set_target(subject, target);
            if value.is_none() {
                notify(observer, Change::Unpinned(subject));
            }
            // A stream pinned (or unpinned) while Neutrafi runs is checked again.
            notify(observer, Change::Stream(subject));
            return;
        }
        (Meta::Default, Some(graph::KEY_TARGET_NODE)) => {
            graph.borrow_mut().set_target_node(subject, value);
            notify(observer, Change::Stream(subject));
            return;
        }
        // An application closed: only its own keys are gone.
        (Meta::Default, None) if subject != 0 => {
            graph.borrow_mut().clear_stream(subject);
            return;
        }
        (_, Some(key)) => graph.borrow_mut().set(meta, key, value),
        (_, None) => graph.borrow_mut().clear(meta),
    }
    let configured = meta == Meta::Default && key.is_none_or(|k| k == graph::KEY_CONFIGURED);
    if configured {
        let name = graph.borrow().configured_name();
        notify(observer, Change::Configured(name));
    }
}

fn on_remove(shared: &Shared, id: u32) {
    let removed = shared.graph.borrow_mut().remove(id);
    match removed {
        Some(Removed::Sink(sink)) => notify(
            &shared.observer,
            Change::SinkRemoved {
                name: base_name(&sink.name).to_owned(),
                bluetooth: sink.bluetooth,
            },
        ),
        Some(Removed::Stream(id)) => notify(&shared.observer, Change::StreamRemoved(id)),
        None => {}
    }
    {
        let mut held = shared.held.borrow_mut();
        held.nodes.retain(|(node, _, _)| *node != id);
        held.cards.retain(|(card, _, _)| *card != id);
        held.ports.retain(|(port, _, _)| *port != id);
    }
    let gone = {
        let mut bound = shared.bound.borrow_mut();
        let position = bound.iter().position(|item| item.id == id);
        position.map(|index| bound.remove(index).meta)
    };
    match gone {
        Some(Meta::Default) => {
            shared.graph.borrow_mut().clear(Meta::Default);
            notify(&shared.observer, Change::DefaultsGone);
        }
        Some(Meta::Settings) => shared.graph.borrow_mut().clear(Meta::Settings),
        None => {}
    }
}

fn notify(observer: &Rc<RefCell<Option<Observer>>>, change: Change) {
    let observer = observer.borrow().clone();
    if let Some(observer) = observer {
        observer(change);
    }
}
