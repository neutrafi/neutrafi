//! One persistent `default` metadata connection per test thread.
//!
//! PipeWire 1.0.5 (Ubuntu 24.04) drops metadata property events for an
//! already-bound client while another client's bind still waits for the
//! session manager's pong. A fresh client per snapshot and per write keeps
//! that window open and loses changes. This handle binds once, waits for the
//! pong through a dummy property round trip, and keeps the current values.

use super::client::init;
use pipewire::context::ContextRc;
use pipewire::core::{CoreRc, PW_ID_CORE};
use pipewire::main_loop::MainLoopRc;
use pipewire::metadata::{Metadata, MetadataListener};
use pipewire::registry::{Listener, RegistryRc};
use pipewire::types::ObjectType;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(10);
const READY_KEY: &str = "neutrafi.test.ready";

#[derive(Default, Debug)]
struct State {
    present: bool,
    defaults: BTreeMap<String, String>,
    targets: BTreeMap<u32, String>,
    configured_events: u64,
    target_events: BTreeMap<u32, u64>,
}

struct Bound {
    id: u32,
    proxy: Metadata,
    _listener: MetadataListener,
}

pub struct Meta {
    ml: MainLoopRc,
    core: CoreRc,
    _registry: RegistryRc,
    _context: ContextRc,
    state: Rc<RefCell<State>>,
    bound: Rc<RefCell<Option<Bound>>>,
    fresh: Rc<Cell<bool>>,
    seq: Cell<u64>,
    _listener: Listener,
}

impl Meta {
    fn connect() -> Self {
        init();
        let ml = MainLoopRc::new(None).expect("metadata main loop");
        let context = ContextRc::new(&ml, None).expect("metadata context");
        let core = context
            .connect_rc(None)
            .expect("connect metadata to the private PipeWire");
        let registry = core.get_registry_rc().expect("metadata registry");
        let state: Rc<RefCell<State>> = Rc::new(RefCell::new(State::default()));
        let bound: Rc<RefCell<Option<Bound>>> = Rc::new(RefCell::new(None));
        let fresh = Rc::new(Cell::new(false));
        let listener = {
            let global_state = state.clone();
            let global_bound = bound.clone();
            let global_fresh = fresh.clone();
            let remove_state = state.clone();
            let remove_bound = bound.clone();
            let registry_from = registry.clone();
            registry
                .add_listener_local()
                .global(move |global| {
                    if global.type_ != ObjectType::Metadata
                        || global.props.and_then(|p| p.get("metadata.name")) != Some("default")
                    {
                        return;
                    }
                    if global_bound
                        .borrow()
                        .as_ref()
                        .is_some_and(|b| b.id == global.id)
                    {
                        return;
                    }
                    let Ok(proxy) = registry_from.bind::<Metadata, _>(global) else {
                        return;
                    };
                    let slot = global_state.clone();
                    let prop_listener = proxy
                        .add_listener_local()
                        .property(move |subject, key, _, value| {
                            let mut state = slot.borrow_mut();
                            if key == Some("default.configured.audio.sink") {
                                state.configured_events += 1;
                            }
                            if key == Some("target.object") && subject != 0 {
                                *state.target_events.entry(subject).or_default() += 1;
                            }
                            match (subject, key, value) {
                                (subject, Some("target.object"), Some(value)) if subject != 0 => {
                                    state.targets.insert(subject, value.to_owned());
                                }
                                (subject, Some("target.object"), None) if subject != 0 => {
                                    state.targets.remove(&subject);
                                }
                                (_, Some(key), Some(value)) => {
                                    state.defaults.insert(key.to_owned(), value.to_owned());
                                }
                                (_, Some(key), None) => {
                                    state.defaults.remove(key);
                                }
                                (0, None, _) => state.defaults.clear(),
                                // An application closed.
                                (subject, None, _) => {
                                    state.targets.remove(&subject);
                                }
                            }
                            0
                        })
                        .register();
                    global_state.borrow_mut().present = true;
                    *global_bound.borrow_mut() = Some(Bound {
                        id: global.id,
                        proxy,
                        _listener: prop_listener,
                    });
                    global_fresh.set(true);
                })
                .global_remove(move |id| {
                    let gone = remove_bound.borrow().as_ref().is_some_and(|b| b.id == id);
                    if gone {
                        *remove_bound.borrow_mut() = None;
                        *remove_state.borrow_mut() = State::default();
                    }
                })
                .register()
        };
        let meta = Self {
            ml,
            core,
            _registry: registry,
            _context: context,
            state,
            bound,
            fresh,
            seq: Cell::new(0),
            _listener: listener,
        };
        meta.wait_until("the default metadata to be bound", |state| state.present);
        meta.flush_bind();
        meta.sync();
        meta
    }

    fn sync(&self) {
        let done = Rc::new(Cell::new(false));
        let pending = self.core.sync(0).expect("metadata sync");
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

    fn wait_until(&self, what: &str, check: impl Fn(&State) -> bool) {
        let deadline = Instant::now() + WAIT;
        loop {
            if check(&self.state.borrow()) {
                return;
            }
            self.sync();
            if check(&self.state.borrow()) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "metadata did not settle: {what}; state {:?}",
                    self.state.borrow()
                );
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn write_raw(&self, subject: u32, key: &str, ty: Option<&str>, value: Option<&str>) {
        let bound = self.bound.borrow();
        let bound = bound.as_ref().expect("the default metadata is bound");
        bound.proxy.set_property(subject, key, ty, value);
    }

    /// One write and wait for its echo through the session manager. The
    /// session manager answers an earlier bind ping before this property, so
    /// the daemon has cleared its pending bind count once the echo is back.
    /// Echoes can be dropped while another client's bind is pending, so a
    /// fresh value is retried until one comes back.
    fn round_trip(&self) {
        if self.bound.borrow().is_none() {
            return;
        }
        let deadline = Instant::now() + WAIT;
        loop {
            if self.bound.borrow().is_none() {
                return;
            }
            let seq = self.seq.get() + 1;
            self.seq.set(seq);
            let value = seq.to_string();
            self.write_raw(0, READY_KEY, Some("Spa:String"), Some(&value));
            let step = Instant::now() + Duration::from_millis(200);
            loop {
                self.sync();
                if self
                    .state
                    .borrow()
                    .defaults
                    .get(READY_KEY)
                    .is_some_and(|seen| *seen == value)
                {
                    return;
                }
                if Instant::now() >= step {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            if Instant::now() >= deadline {
                panic!("metadata did not answer a round trip");
            }
        }
    }

    fn flush_bind(&self) {
        if self.fresh.replace(false) {
            self.round_trip();
        }
    }

    fn wait_for_event(&self, what: &str, before: u64, count: impl Fn(&State) -> u64) {
        let deadline = Instant::now() + WAIT;
        loop {
            if count(&self.state.borrow()) > before {
                return;
            }
            self.sync();
            if count(&self.state.borrow()) > before {
                return;
            }
            if Instant::now() >= deadline {
                panic!("metadata did not settle: {what}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn snapshot(&self) -> (BTreeMap<String, String>, BTreeMap<u32, String>) {
        self.flush_bind();
        self.round_trip();
        self.sync();
        let state = self.state.borrow();
        let mut defaults = state.defaults.clone();
        defaults.remove(READY_KEY);
        (defaults, state.targets.clone())
    }

    pub fn set_configured(&self, name: Option<&str>) {
        self.flush_bind();
        self.sync();
        let expected = name.map(|name| format!(r#"{{"name":"{name}"}}"#));
        let (before, events) = {
            let state = self.state.borrow();
            (
                state.defaults.get("default.configured.audio.sink").cloned(),
                state.configured_events,
            )
        };
        match &expected {
            Some(value) => self.write_raw(
                0,
                "default.configured.audio.sink",
                Some("Spa:String:JSON"),
                Some(value),
            ),
            None => self.write_raw(0, "default.configured.audio.sink", None, None),
        }
        if before != expected {
            self.wait_for_event("default.configured.audio.sink", events, |state| {
                state.configured_events
            });
        } else {
            self.sync();
        }
    }

    /// What pipewire-pulse writes when a mixer moves a stream: the node id of
    /// the sink, then its serial.
    pub fn move_stream(&self, stream: u32, node: &str, serial: &str) {
        self.flush_bind();
        self.write_raw(stream, "target.node", Some("Spa:Id"), Some(node));
        self.set_target(stream, Some(serial));
    }

    pub fn set_target(&self, subject: u32, value: Option<&str>) {
        self.flush_bind();
        self.sync();
        let (before, events) = {
            let state = self.state.borrow();
            (
                state.targets.get(&subject).cloned(),
                state.target_events.get(&subject).copied().unwrap_or(0),
            )
        };
        match value {
            Some(value) => {
                self.write_raw(subject, "target.object", Some("Spa:Id"), Some(value));
            }
            None => self.write_raw(subject, "target.object", None, None),
        }
        if before.as_deref() != value {
            self.wait_for_event("target.object", events, |state| {
                state.target_events.get(&subject).copied().unwrap_or(0)
            });
        } else {
            self.sync();
        }
    }
}

thread_local! {
    static META: RefCell<Option<(String, Meta)>> = const { RefCell::new(None) };
}

/// The thread's metadata handle for the private instance its environment
/// points at. A new instance gets a new handle.
pub fn with<R>(run: impl FnOnce(&Meta) -> R) -> R {
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    META.with(|slot| {
        let mut slot = slot.borrow_mut();
        let same = slot.as_ref().is_some_and(|(key, _)| *key == runtime);
        if !same {
            *slot = Some((runtime, Meta::connect()));
        }
        run(&slot.as_ref().expect("the metadata handle exists").1)
    })
}
