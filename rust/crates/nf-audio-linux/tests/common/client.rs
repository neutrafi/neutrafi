//! Test-side PipeWire clients: a graph inspector, a metadata writer, runtime
//! sinks, a sine player and a monitor recorder. All of them connect to the
//! private instance that [`super::pipe::start`] set up in this process.

use pipewire::context::ContextRc;
use pipewire::core::{CoreRc, PW_ID_CORE};
use pipewire::main_loop::MainLoopRc;
use pipewire::metadata::Metadata;
use pipewire::node::Node;
use pipewire::properties::{properties, PropertiesBox};
use pipewire::registry::{Listener, RegistryRc};
use pipewire::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pipewire::spa::param::ParamType;
use pipewire::spa::pod::deserialize::PodDeserializer;
use pipewire::spa::pod::{serialize::PodSerializer, Object, Pod, Property, Value, ValueArray};
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamBox, StreamFlags};
use pipewire::types::ObjectType;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

static INIT: Once = Once::new();

pub fn init() {
    INIT.call_once(pipewire::init);
}

/// One connection with its loop and core.
pub struct Client {
    pub ml: MainLoopRc,
    pub core: CoreRc,
    pub registry: RegistryRc,
    _context: ContextRc,
}

impl Client {
    pub fn connect() -> Self {
        init();
        let ml = MainLoopRc::new(None).expect("main loop");
        let context = ContextRc::new(&ml, None).expect("context");
        let core = context
            .connect_rc(None)
            .expect("connect to the private PipeWire");
        let registry = core.get_registry_rc().expect("registry");
        Self {
            ml,
            core,
            registry,
            _context: context,
        }
    }

    /// Runs the loop until the server has answered everything sent so far.
    pub fn sync(&self) {
        let done = Rc::new(Cell::new(false));
        let pending = self.core.sync(0).expect("sync");
        let (flag, ml) = (done.clone(), self.ml.clone());
        let _listener = self
            .core
            .add_listener_local()
            .done(move |id, seq| {
                if id == PW_ID_CORE && seq == pending {
                    flag.set(true);
                    ml.quit();
                }
            })
            .register();
        while !done.get() {
            self.ml.run();
        }
    }

    /// Sets `default.configured.audio.sink` to `name`, or clears it.
    pub fn set_configured(&self, name: Option<&str>) {
        super::meta::with(|meta| meta.set_configured(name));
    }

    /// Creates a stereo null sink that lives as long as this client.
    pub fn create_sink(&self, name: &str, priority: i32) -> Node {
        self.create_sink_with(name, priority, "[ FL FR ]")
    }

    /// Like [`Client::create_sink`], with these channel positions.
    pub fn create_sink_with(&self, name: &str, priority: i32, position: &str) -> Node {
        self.create_node(sink_props(name, priority, position))
    }

    /// Like [`Client::create_sink`], for a sink that says it is a Bluetooth device.
    pub fn create_bluetooth_sink(&self, name: &str, priority: i32) -> Node {
        let mut props = sink_props(name, priority, "[ FL FR ]");
        props.insert("device.api", "bluez5");
        self.create_node(props)
    }

    /// Like [`Client::create_sink`], for the output of the test card `card`.
    pub fn create_card_sink(&self, name: &str, priority: i32, card: u32) -> Node {
        let mut props = sink_props(name, priority, "[ FL FR ]");
        props.insert("device.id", card.to_string());
        props.insert("card.profile.device", super::card::DEVICE.to_string());
        self.create_node(props)
    }

    fn create_node(&self, props: PropertiesBox) -> Node {
        let node: Node = self
            .core
            .create_object("adapter", &props)
            .expect("create a runtime sink");
        self.sync();
        node
    }

    /// Destroys a sink this client created.
    pub fn destroy(&self, node: Node) {
        let _ = self.core.destroy_object(node);
        self.sync();
    }
}

fn sink_props(name: &str, priority: i32, position: &str) -> PropertiesBox {
    properties! {
        "factory.name" => "support.null-audio-sink",
        "node.name" => name,
        "node.description" => name,
        "media.class" => "Audio/Sink",
        "audio.position" => position,
        "priority.session" => priority.to_string(),
    }
}

/// The graph as seen by a fresh client, plus the `default` metadata values.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// True once the `default` metadata exists (the session manager makes it).
    pub default_metadata: bool,
    pub nodes: BTreeMap<u32, String>,
    pub links: Vec<(u32, u32)>,
    pub defaults: BTreeMap<String, String>,
    /// `object.serial` by node name.
    pub serials: BTreeMap<String, u64>,
    /// `target.object` by node id, as the default metadata holds it.
    pub targets: BTreeMap<u32, String>,
}

impl Snapshot {
    pub fn id(&self, name: &str) -> Option<u32> {
        self.nodes
            .iter()
            .find(|(_, node)| node.as_str() == name)
            .map(|(id, _)| *id)
    }

    /// True when a link joins node `from` to node `to`, by node name.
    pub fn linked(&self, from: &str, to: &str) -> bool {
        match (self.id(from), self.id(to)) {
            (Some(from), Some(to)) => self.links.contains(&(from, to)),
            _ => false,
        }
    }

    /// The serial of the node called `name`.
    pub fn serial(&self, name: &str) -> Option<u64> {
        self.serials.get(name).copied()
    }

    /// The name inside `default.configured.audio.sink`, if set.
    pub fn configured(&self) -> Option<String> {
        let value = self.defaults.get("default.configured.audio.sink")?;
        let json: serde_json::Value = serde_json::from_str(value).ok()?;
        json.get("name")?.as_str().map(str::to_owned)
    }
}

/// Reads the graph through a fresh client and the metadata through the
/// thread's persistent default metadata handle.
pub fn snapshot() -> Snapshot {
    let client = Client::connect();
    let snap = Rc::new(RefCell::new(Snapshot::default()));
    let s = snap.clone();
    let _listener = client
        .registry
        .add_listener_local()
        .global(move |global| {
            let Some(props) = global.props else {
                return;
            };
            match global.type_ {
                ObjectType::Node => {
                    if let Some(name) = props.get("node.name") {
                        let mut snap = s.borrow_mut();
                        snap.nodes.insert(global.id, name.to_owned());
                        if let Some(serial) =
                            props.get("object.serial").and_then(|v| v.parse().ok())
                        {
                            snap.serials.insert(name.to_owned(), serial);
                        }
                    }
                }
                ObjectType::Link => {
                    let out = props.get("link.output.node").and_then(|v| v.parse().ok());
                    let into = props.get("link.input.node").and_then(|v| v.parse().ok());
                    if let (Some(out), Some(into)) = (out, into) {
                        s.borrow_mut().links.push((out, into));
                    }
                }
                ObjectType::Metadata if props.get("metadata.name") == Some("default") => {
                    s.borrow_mut().default_metadata = true;
                }
                _ => {}
            }
        })
        .register();
    client.sync();
    client.sync();
    let mut out = snap.borrow().clone();
    super::meta::with(|meta| {
        let (defaults, targets) = meta.snapshot();
        out.defaults = defaults;
        out.targets = targets;
    });
    out
}

fn audio_format_pod(rate: u32, positions: &[u32]) -> Vec<u8> {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(rate);
    info.set_channels(positions.len() as u32);
    let mut position = [0; pipewire::spa::param::audio::MAX_CHANNELS];
    position[..positions.len()].copy_from_slice(positions);
    info.set_position(position);
    let value = Value::Object(Object {
        type_: pipewire::spa::sys::SPA_TYPE_OBJECT_Format,
        id: pipewire::spa::sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    });
    PodSerializer::serialize(Cursor::new(Vec::new()), &value)
        .expect("pod")
        .0
        .into_inner()
}

const STEREO: [u32; 2] = [
    pipewire::spa::sys::SPA_AUDIO_CHANNEL_FL,
    pipewire::spa::sys::SPA_AUDIO_CHANNEL_FR,
];

/// Writes one entry of the `settings` metadata, such as `clock.force-rate`.
pub fn set_setting(key: &str, value: &str) {
    let client = Client::connect();
    let bound: Rc<RefCell<Option<Metadata>>> = Rc::new(RefCell::new(None));
    let (slot, registry) = (bound.clone(), client.registry.clone());
    let _listener = client
        .registry
        .add_listener_local()
        .global(move |global| {
            let name = global.props.and_then(|props| props.get("metadata.name"));
            if global.type_ == ObjectType::Metadata && name == Some("settings") {
                *slot.borrow_mut() = registry.bind(global).ok();
            }
        })
        .register();
    client.sync();
    let settings = bound.borrow();
    let settings = settings.as_ref().expect("the settings metadata");
    settings.set_property(0, key, None, Some(value));
    client.sync();
}

/// Plays a stereo 1 kHz sine at `amplitude` into the default output for
/// `seconds`, on its own thread and loop.
pub fn play_sine(seconds: u64, amplitude: f64) -> JoinHandle<()> {
    play_sides(seconds, [amplitude, amplitude])
}

/// Like [`play_sine`], with its own amplitude on each side.
pub fn play_sides(seconds: u64, amplitude: [f64; 2]) -> JoinHandle<()> {
    thread::spawn(move || {
        let client = Client::connect();
        let stream = StreamBox::new(
            &client.core,
            "neutrafi-test-sine",
            properties! {
                *pipewire::keys::MEDIA_TYPE => "Audio",
                *pipewire::keys::MEDIA_CATEGORY => "Playback",
                *pipewire::keys::MEDIA_ROLE => "Music",
            },
        )
        .expect("sine stream");
        let listener = stream
            .add_local_listener_with_user_data(0.0_f64)
            .process(move |stream, phase| {
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let Some(data) = buffer.datas_mut().first_mut() else {
                    return;
                };
                let frames = match data.data() {
                    Some(bytes) => {
                        let frames = bytes.len() / 8;
                        for frame in 0..frames {
                            *phase += std::f64::consts::TAU * 1000.0 / 48_000.0;
                            if *phase >= std::f64::consts::TAU {
                                *phase -= std::f64::consts::TAU;
                            }
                            for (side, amplitude) in amplitude.iter().enumerate() {
                                let value = (amplitude * phase.sin()) as f32;
                                let at = frame * 8 + side * 4;
                                bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
                            }
                        }
                        frames
                    }
                    None => 0,
                };
                let chunk = data.chunk_mut();
                *chunk.offset_mut() = 0;
                *chunk.stride_mut() = 8;
                *chunk.size_mut() = (frames * 8) as u32;
            })
            .register()
            .expect("sine listener");
        let pod = audio_format_pod(48_000, &STEREO);
        let mut params = [Pod::from_bytes(&pod).expect("pod")];
        stream
            .connect(
                Direction::Output,
                None,
                StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
                &mut params,
            )
            .expect("connect sine");
        run_for(&client.ml, Duration::from_secs(seconds));
        drop(listener);
    })
}

/// Records the monitor of sink `target` for `seconds` and returns the
/// interleaved stereo samples.
pub fn record_monitor(target: &str, seconds: u64) -> Vec<f32> {
    record(target, seconds, &STEREO)
}

/// Records the monitor of sink `target` as it is, one channel per device channel.
pub fn record_channels(target: &str, seconds: u64, channels: u32) -> Vec<f32> {
    let aux = pipewire::spa::sys::SPA_AUDIO_CHANNEL_AUX0;
    let positions: Vec<u32> = (0..channels).map(|index| aux + index).collect();
    record(target, seconds, &positions)
}

fn record(target: &str, seconds: u64, positions: &[u32]) -> Vec<f32> {
    let client = Client::connect();
    let stream = StreamBox::new(
        &client.core,
        "neutrafi-test-recorder",
        properties! {
            *pipewire::keys::MEDIA_TYPE => "Audio",
            *pipewire::keys::MEDIA_CATEGORY => "Capture",
            *pipewire::keys::MEDIA_ROLE => "Music",
            "stream.capture.sink" => "true",
            *pipewire::keys::STREAM_DONT_REMIX => "true",
            *pipewire::keys::TARGET_OBJECT => target,
        },
    )
    .expect("recorder stream");
    let samples: Rc<RefCell<Vec<f32>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = samples.clone();
    let listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let (offset, size) = {
                let chunk = data.chunk();
                (chunk.offset() as usize, chunk.size() as usize)
            };
            if let Some(bytes) = data.data() {
                let mut out = sink.borrow_mut();
                for sample in bytes[offset..offset + size].as_chunks::<4>().0 {
                    out.push(f32::from_le_bytes([
                        sample[0], sample[1], sample[2], sample[3],
                    ]));
                }
            }
        })
        .register()
        .expect("recorder listener");
    let pod = audio_format_pod(48_000, positions);
    let mut params = [Pod::from_bytes(&pod).expect("pod")];
    stream
        .connect(
            Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
            &mut params,
        )
        .expect("connect recorder");
    run_for(&client.ml, Duration::from_secs(seconds));
    drop(listener);
    drop(stream);
    let out = samples.borrow().clone();
    out
}

/// Runs `ml` for `duration`, then returns.
fn run_for(ml: &MainLoopRc, duration: Duration) {
    let quit = ml.clone();
    let timer = ml.loop_().add_timer(move |_| quit.quit());
    timer.update_timer(Some(duration), None);
    ml.run();
    drop(timer);
}

/// Binds the node called `name` through this client's registry.
impl Client {
    pub fn bind_node(&self, name: &str) -> Option<(u32, Node)> {
        let found: Rc<RefCell<Option<(u32, Node)>>> = Rc::new(RefCell::new(None));
        let (slot, registry) = (found.clone(), self.registry.clone());
        let wanted = name.to_owned();
        let _listener: Listener = self
            .registry
            .add_listener_local()
            .global(move |global| {
                if global.type_ == ObjectType::Node
                    && global.props.and_then(|p| p.get("node.name")) == Some(wanted.as_str())
                {
                    if let Ok(node) = registry.bind::<Node, _>(global) {
                        *slot.borrow_mut() = Some((global.id, node));
                    }
                }
            })
            .register();
        // The registry replays the globals asynchronously, so a fresh client
        // can need more than one sync before the node is listed.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.sync();
            if found.borrow().is_some() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        found.take()
    }

    /// Sets the channel volumes and mute of the node called `name`, as pactl does.
    pub fn set_node_volume(&self, name: &str, volumes: &[f32], mute: bool) {
        // A write can be lost while the node is still settling, so it is sent
        // again until the watch shows it, up to a bounded number of times.
        let watch = VolumeWatch::new(name).expect("the node exists");
        for _ in 0..SET_WRITES {
            let (_, node) = self.bind_node(name).expect("the node exists");
            let bytes = volume_props(volumes, mute);
            node.set_param(ParamType::Props, 0, Pod::from_bytes(&bytes).expect("pod"));
            self.sync();
            let deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < deadline {
                if watch
                    .current()
                    .is_some_and(|(v, m)| m == mute && same(&v, volumes))
                {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        panic!("the node {name} never showed {volumes:?} mute {mute}");
    }

    /// Pins a node's stream to a `target.object` value, or unpins it: what
    /// pactl's move does through the default metadata.
    pub fn set_target(&self, subject: u32, value: Option<&str>) {
        super::meta::with(|meta| meta.set_target(subject, value));
    }

    /// Moves the stream called `name` to `sink`, as a mixer does. `None` lets it
    /// follow the default output again.
    pub fn move_stream(&self, name: &str, sink: Option<&str>) {
        let snap = snapshot();
        let id = snap.id(name).expect("the stream is there");
        let (node, serial) = sink.map_or(("-1".to_string(), "-1".to_string()), |sink| {
            let node = snap.id(sink).expect("the sink is there");
            let serial = snap.serial(sink).expect("the sink has a serial");
            (node.to_string(), serial.to_string())
        });
        super::meta::with(|meta| meta.move_stream(id, &node, &serial));
    }
}

/// A Props object holding the channel volumes and mute.
fn volume_props(volumes: &[f32], mute: bool) -> Vec<u8> {
    let value = Value::Object(Object {
        type_: pipewire::spa::sys::SPA_TYPE_OBJECT_Props,
        id: pipewire::spa::sys::SPA_PARAM_Props,
        properties: vec![
            Property::new(
                pipewire::spa::sys::SPA_PROP_channelVolumes,
                Value::ValueArray(ValueArray::Float(volumes.to_vec())),
            ),
            Property::new(pipewire::spa::sys::SPA_PROP_mute, Value::Bool(mute)),
        ],
    });
    PodSerializer::serialize(Cursor::new(Vec::new()), &value)
        .expect("props pod")
        .0
        .into_inner()
}

/// The channel volumes and mute of a Props object; absent keys are `None`.
fn read_volume(bytes: &[u8]) -> (Option<Vec<f32>>, Option<bool>) {
    let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(bytes) else {
        return (None, None);
    };
    let (mut volumes, mut mute) = (None, None);
    for property in object.properties {
        match (property.key, property.value) {
            (
                pipewire::spa::sys::SPA_PROP_channelVolumes,
                Value::ValueArray(ValueArray::Float(v)),
            ) => volumes = Some(v),
            (pipewire::spa::sys::SPA_PROP_mute, Value::Bool(m)) => mute = Some(m),
            _ => {}
        }
    }
    (volumes, mute)
}

/// Writes of a node volume before the test gives up.
const SET_WRITES: usize = 5;

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

/// Channel volumes and mute, as a node reports them.
type Volume = (Vec<f32>, bool);

/// One node's channel volumes and mute, kept up to date by a subscription that
/// lives as long as the watch. A fresh subscription can read a value that a
/// write has already changed, so tests read through a watch.
pub struct VolumeWatch {
    client: Client,
    _node: Node,
    _listener: pipewire::node::NodeListener,
    latest: Rc<RefCell<Option<Volume>>>,
    events: Rc<Cell<u32>>,
}

impl VolumeWatch {
    /// Watches the node called `name`, or `None` when no such node exists.
    pub fn new(name: &str) -> Option<Self> {
        let client = Client::connect();
        let (_, node) = client.bind_node(name)?;
        let latest: Rc<RefCell<Option<Volume>>> = Rc::new(RefCell::new(None));
        let events = Rc::new(Cell::new(0u32));
        let (slot, count) = (latest.clone(), events.clone());
        let listener = node
            .add_listener_local()
            .param(move |_, kind, _, _, param| {
                if kind != ParamType::Props {
                    return;
                }
                count.set(count.get() + 1);
                if let Some((Some(volumes), mute)) = param.map(|pod| read_volume(pod.as_bytes())) {
                    *slot.borrow_mut() = Some((volumes, mute.unwrap_or(false)));
                }
            })
            .register();
        node.subscribe_params(&[ParamType::Props]);
        let watch = Self {
            client,
            _node: node,
            _listener: listener,
            latest,
            events,
        };
        watch.settle();
        Some(watch)
    }

    /// The volume the node reports now, after the events already sent to us.
    pub fn current(&self) -> Option<Volume> {
        self.settle();
        self.latest.borrow().clone()
    }

    /// Syncs until a round brings no new Props event.
    fn settle(&self) {
        let mut before = u32::MAX;
        loop {
            self.client.sync();
            let now = self.events.get();
            if now == before {
                break;
            }
            before = now;
        }
    }
}

/// The node's volume now, read through a new watch.
pub fn node_volume(name: &str) -> Option<Volume> {
    VolumeWatch::new(name)?.current()
}

/// Runs a PCM output stream called `name` on its own thread until `stop` is
/// set. It plays silence and links like any application stream.
pub fn hold_stream(name: &str, stop: Arc<AtomicBool>) -> JoinHandle<()> {
    let name = name.to_owned();
    thread::spawn(move || {
        let client = Client::connect();
        let stream = StreamBox::new(
            &client.core,
            &name,
            properties! {
                *pipewire::keys::MEDIA_TYPE => "Audio",
                *pipewire::keys::MEDIA_CATEGORY => "Playback",
                *pipewire::keys::MEDIA_ROLE => "Music",
                *pipewire::keys::NODE_NAME => name.as_str(),
            },
        )
        .expect("held stream");
        let listener = stream
            .add_local_listener_with_user_data(())
            .process(|stream, _| {
                if let Some(mut buffer) = stream.dequeue_buffer() {
                    if let Some(data) = buffer.datas_mut().first_mut() {
                        let chunk = data.chunk_mut();
                        *chunk.offset_mut() = 0;
                        *chunk.stride_mut() = 8;
                        *chunk.size_mut() = 0;
                    }
                }
            })
            .register()
            .expect("held listener");
        let pod = audio_format_pod(48_000, &STEREO);
        let mut params = [Pod::from_bytes(&pod).expect("pod")];
        stream
            .connect(
                Direction::Output,
                None,
                StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
                &mut params,
            )
            .expect("connect held stream");
        while !stop.load(Ordering::Relaxed) {
            client
                .ml
                .loop_()
                .iterate(pipewire::loop_::Timeout::Finite(Duration::from_millis(20)));
        }
        drop(listener);
    })
}
