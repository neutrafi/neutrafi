//! Test-side PipeWire clients: a graph inspector, a metadata writer, runtime
//! sinks, a sine player and a monitor recorder. All of them connect to the
//! private instance that [`super::pipe::start`] set up in this process.

use pipewire::context::ContextRc;
use pipewire::core::{CoreRc, PW_ID_CORE};
use pipewire::main_loop::MainLoopRc;
use pipewire::metadata::{Metadata, MetadataListener};
use pipewire::node::Node;
use pipewire::properties::{properties, PropertiesBox};
use pipewire::registry::{Listener, RegistryRc};
use pipewire::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pipewire::spa::pod::{serialize::PodSerializer, Object, Pod, Value};
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamBox, StreamFlags};
use pipewire::types::ObjectType;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Once;
use std::thread::{self, JoinHandle};
use std::time::Duration;

static INIT: Once = Once::new();

pub fn init() {
    INIT.call_once(pipewire::init);
}

/// One connection with its loop and core.
pub struct Client {
    pub ml: MainLoopRc,
    pub core: CoreRc,
    pub registry: RegistryRc,
    /// The `default` metadata, bound as soon as the registry announces it. A
    /// registry sends its globals once per listener, so later lookups would miss it.
    default: Rc<RefCell<Option<Metadata>>>,
    _default_listener: Listener,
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
        let default: Rc<RefCell<Option<Metadata>>> = Rc::new(RefCell::new(None));
        let (slot, bind_from) = (default.clone(), registry.clone());
        let listener = registry
            .add_listener_local()
            .global(move |global| {
                if global.type_ == ObjectType::Metadata
                    && global.props.and_then(|p| p.get("metadata.name")) == Some("default")
                {
                    *slot.borrow_mut() = bind_from.bind::<Metadata, _>(global).ok();
                }
            })
            .register();
        Self {
            ml,
            core,
            registry,
            default,
            _default_listener: listener,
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
        self.wait_for_default();
        let value = name.map(|name| format!(r#"{{"name":"{name}"}}"#));
        let proxy = self.default.borrow();
        let proxy = proxy.as_ref().expect("default metadata is bound");
        match &value {
            Some(value) => proxy.set_property(
                0,
                "default.configured.audio.sink",
                Some("Spa:String:JSON"),
                Some(value),
            ),
            None => proxy.set_property(0, "default.configured.audio.sink", None, None),
        }
        self.sync();
    }

    /// Waits until the session manager has published the `default` metadata.
    fn wait_for_default(&self) {
        for _ in 0..100 {
            self.sync();
            if self.default.borrow().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the default metadata exists");
    }

    /// Creates a null sink that lives as long as this client.
    pub fn create_sink(&self, name: &str, priority: i32) -> Node {
        let props: PropertiesBox = properties! {
            "factory.name" => "support.null-audio-sink",
            "node.name" => name,
            "node.description" => name,
            "media.class" => "Audio/Sink",
            "audio.position" => "[ FL FR ]",
            "priority.session" => priority.to_string(),
        };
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

/// Binds the `default` metadata of `client` and returns the proxy. The
/// registry listener is dropped once the globals are in.
fn snapshot_globals(client: &Client, wanted: &str) -> Option<Metadata> {
    let found: Rc<RefCell<Option<Metadata>>> = Rc::new(RefCell::new(None));
    let (slot, registry) = (found.clone(), client.registry.clone());
    let wanted = wanted.to_owned();
    let _listener: Listener = client
        .registry
        .add_listener_local()
        .global(move |global| {
            if global.type_ == ObjectType::Metadata
                && global.props.and_then(|p| p.get("metadata.name")) == Some(wanted.as_str())
            {
                *slot.borrow_mut() = registry.bind::<Metadata, _>(global).ok();
            }
        })
        .register();
    client.sync();
    client.sync();
    found.take()
}

/// The graph as seen by a fresh client, plus the `default` metadata values.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// True once the `default` metadata exists (the session manager makes it).
    pub default_metadata: bool,
    pub nodes: BTreeMap<u32, String>,
    pub links: Vec<(u32, u32)>,
    pub defaults: BTreeMap<String, String>,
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

    /// The name inside `default.configured.audio.sink`, if set.
    pub fn configured(&self) -> Option<String> {
        let value = self.defaults.get("default.configured.audio.sink")?;
        let json: serde_json::Value = serde_json::from_str(value).ok()?;
        json.get("name")?.as_str().map(str::to_owned)
    }
}

/// Reads the graph and the `default` metadata through a fresh client.
pub fn snapshot() -> Snapshot {
    let client = Client::connect();
    let snap = Rc::new(RefCell::new(Snapshot::default()));
    let (s, registry) = (snap.clone(), client.registry.clone());
    let keep: Rc<RefCell<Vec<(Metadata, MetadataListener)>>> = Rc::new(RefCell::new(Vec::new()));
    let keep2 = keep.clone();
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
                        s.borrow_mut().nodes.insert(global.id, name.to_owned());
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
                    let Ok(proxy) = registry.bind::<Metadata, _>(global) else {
                        return;
                    };
                    s.borrow_mut().default_metadata = true;
                    let s2 = s.clone();
                    let listener = proxy
                        .add_listener_local()
                        .property(move |_, key, _, value| {
                            match (key, value) {
                                (Some(key), Some(value)) => {
                                    s2.borrow_mut().defaults.insert(key.into(), value.into());
                                }
                                (Some(key), None) => {
                                    s2.borrow_mut().defaults.remove(key);
                                }
                                (None, _) => s2.borrow_mut().defaults.clear(),
                            }
                            0
                        })
                        .register();
                    keep2.borrow_mut().push((proxy, listener));
                }
                _ => {}
            }
        })
        .register();
    client.sync();
    client.sync();
    let out = snap.borrow().clone();
    out
}

fn audio_format_pod(rate: u32) -> Vec<u8> {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(rate);
    info.set_channels(2);
    let mut position = [0; pipewire::spa::param::audio::MAX_CHANNELS];
    position[0] = pipewire::spa::sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = pipewire::spa::sys::SPA_AUDIO_CHANNEL_FR;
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

/// Plays a stereo 1 kHz sine at `amplitude` into the default output for
/// `seconds`, on its own thread and loop.
pub fn play_sine(seconds: u64, amplitude: f64) -> JoinHandle<()> {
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
                            let value = (amplitude * phase.sin()) as f32;
                            let bytes_at = frame * 8;
                            bytes[bytes_at..bytes_at + 4].copy_from_slice(&value.to_le_bytes());
                            bytes[bytes_at + 4..bytes_at + 8].copy_from_slice(&value.to_le_bytes());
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
        let pod = audio_format_pod(48_000);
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
    let client = Client::connect();
    let stream = StreamBox::new(
        &client.core,
        "neutrafi-test-recorder",
        properties! {
            *pipewire::keys::MEDIA_TYPE => "Audio",
            *pipewire::keys::MEDIA_CATEGORY => "Capture",
            *pipewire::keys::MEDIA_ROLE => "Music",
            "stream.capture.sink" => "true",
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
    let pod = audio_format_pod(48_000);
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
