//! One PipeWire connection on the thread that makes it: main loop, core,
//! registry and the `default` and `settings` metadata. PipeWire objects are not
//! `Send`, so nothing here leaves its thread.

use crate::graph::{self, Graph, Meta, SinkEntry};
use crate::LinuxAudioError;
use pipewire::context::ContextRc;
use pipewire::core::{CoreRc, PW_ID_CORE};
use pipewire::main_loop::MainLoopRc;
use pipewire::metadata::{Metadata, MetadataListener};
use pipewire::registry::{GlobalObject, Listener, RegistryRc};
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
    /// The sink with this name went away.
    SinkRemoved(String),
}

/// Receives changes after the graph model has been updated. The engine sets it
/// once its state exists.
pub type Observer = Rc<dyn Fn(Change)>;

struct Bound {
    meta: Meta,
    proxy: Metadata,
    _listener: MetadataListener,
}

/// Handle on the two metadata proxies, for writes from the control side.
#[derive(Clone)]
pub struct Defaults {
    bound: Rc<RefCell<Vec<Bound>>>,
}

impl Defaults {
    /// Sets `default.configured.audio.sink`. `None` clears it. Fails when the
    /// `default` metadata is not bound: nothing would be written.
    pub fn write_configured(&self, name: Option<&str>) -> Result<(), LinuxAudioError> {
        let bound = self.bound.borrow();
        let defaults = bound
            .iter()
            .find(|item| item.meta == Meta::Default)
            .ok_or_else(|| {
                LinuxAudioError::Unavailable("the default output metadata is missing".into())
            })?;
        match name {
            Some(name) => defaults.proxy.set_property(
                0,
                graph::KEY_CONFIGURED,
                Some("Spa:String:JSON"),
                Some(&graph::format_name(name)),
            ),
            None => defaults
                .proxy
                .set_property(0, graph::KEY_CONFIGURED, None, None),
        }
        Ok(())
    }
}

pub struct Conn {
    pub ml: MainLoopRc,
    pub core: CoreRc,
    pub graph: Rc<RefCell<Graph>>,
    pub defaults: Defaults,
    observer: Rc<RefCell<Option<Observer>>>,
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

impl Conn {
    /// Connects and starts the registry listener. Nothing is known until
    /// [`Conn::settle`] has run.
    pub fn open() -> Result<Self, LinuxAudioError> {
        init();
        let ml = MainLoopRc::new(None).map_err(unavailable)?;
        let context = ContextRc::new(&ml, None).map_err(unavailable)?;
        let core = context.connect_rc(None).map_err(unavailable)?;
        let registry = core.get_registry_rc().map_err(pipewire_error)?;
        let graph = Rc::new(RefCell::new(Graph::default()));
        let bound = Rc::new(RefCell::new(Vec::new()));
        let observer: Rc<RefCell<Option<Observer>>> = Rc::new(RefCell::new(None));
        let listener = {
            let (reg, g1, b1, o1) = (
                registry.clone(),
                graph.clone(),
                bound.clone(),
                observer.clone(),
            );
            let (g2, o2) = (graph.clone(), observer.clone());
            registry
                .add_listener_local()
                .global(move |global| on_global(&reg, &g1, &b1, &o1, global))
                .global_remove(move |id| on_remove(&g2, &o2, id))
                .register()
        };
        Ok(Self {
            ml,
            core,
            graph,
            defaults: Defaults { bound },
            observer,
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

    /// Runs the loop until the server has answered everything sent so far,
    /// twice: once for the registry, once for the metadata values it sends.
    pub fn settle(&self) -> Result<(), LinuxAudioError> {
        self.sync_and_wait()?;
        self.sync_and_wait()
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

fn on_global(
    registry: &RegistryRc,
    graph: &Rc<RefCell<Graph>>,
    bound: &Rc<RefCell<Vec<Bound>>>,
    observer: &Rc<RefCell<Option<Observer>>>,
    global: &GlobalObject<&DictRef>,
) {
    let Some(props) = global.props else {
        return;
    };
    match global.type_ {
        ObjectType::Node if props.get("media.class") == Some("Audio/Sink") => {
            let name = props.get("node.name").unwrap_or_default().to_owned();
            let entry = SinkEntry {
                id: global.id,
                description: props
                    .get("node.description")
                    .map_or_else(|| name.clone(), str::to_owned),
                name,
                priority: props
                    .get("priority.session")
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0),
                rate: props.get("audio.rate").and_then(|value| value.parse().ok()),
            };
            graph.borrow_mut().add_sink(entry);
        }
        ObjectType::Metadata => {
            let meta = match props.get("metadata.name") {
                Some("default") => Meta::Default,
                Some("settings") => Meta::Settings,
                _ => return,
            };
            let Ok(proxy) = registry.bind::<Metadata, _>(global) else {
                return;
            };
            let (graph, observer) = (graph.clone(), observer.clone());
            let listener = proxy
                .add_listener_local()
                .property(move |_subject, key, _type, value| {
                    on_property(&graph, &observer, meta, key, value);
                    0
                })
                .register();
            bound.borrow_mut().push(Bound {
                meta,
                proxy,
                _listener: listener,
            });
        }
        _ => {}
    }
}

fn on_property(
    graph: &Rc<RefCell<Graph>>,
    observer: &Rc<RefCell<Option<Observer>>>,
    meta: Meta,
    key: Option<&str>,
    value: Option<&str>,
) {
    match key {
        Some(key) => graph.borrow_mut().set(meta, key, value),
        None => graph.borrow_mut().clear(meta),
    }
    let configured = meta == Meta::Default && key.is_none_or(|k| k == graph::KEY_CONFIGURED);
    if configured {
        let name = graph.borrow().configured_name();
        notify(observer, Change::Configured(name));
    }
}

fn on_remove(graph: &Rc<RefCell<Graph>>, observer: &Rc<RefCell<Option<Observer>>>, id: u32) {
    let removed = graph.borrow_mut().remove(id);
    if let Some(sink) = removed {
        notify(observer, Change::SinkRemoved(sink.name));
    }
}

fn notify(observer: &Rc<RefCell<Option<Observer>>>, change: Change) {
    let observer = observer.borrow().clone();
    if let Some(observer) = observer {
        observer(change);
    }
}
