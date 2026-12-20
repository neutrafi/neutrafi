//! The session thread. It owns one PipeWire connection and both streams. It
//! takes the default output over, keeps the playback stream on the real
//! output, follows the user's default choice, and gives the default back on
//! stop. Control-side handles talk to it only through [`Command`] and the
//! shared atomics.

use crate::conn::{Change, Conn, Defaults};
use crate::graph::{check_target, choose_target, Graph, FALLBACK_RATE};
use crate::rt::{Render, Shared};
use crate::streams::{
    capture_flags, capture_listener, capture_props, connect_with_format, playback_flags,
    playback_listener, playback_props, target_props,
};
use crate::{
    restore, LinuxAudioError, LiveInfo, StereoProcessor, OUTPUT_NODE_NAME, SINK_NODE_NAME,
};
use pipewire::channel::Receiver;
use pipewire::core::{CoreRc, Listener as CoreListener};
use pipewire::main_loop::MainLoopRc;
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamListener, StreamRc, StreamState};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// How long the output may take to link before the start fails.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// Messages the control side sends to the session thread.
pub enum Command {
    Stop,
}

/// Everything the session thread needs from the control side.
pub struct Setup {
    pub processor: Box<dyn StereoProcessor>,
    pub restore_file: PathBuf,
    pub shared: Arc<Shared>,
    pub info: Arc<Mutex<LiveInfo>>,
    pub running: Arc<AtomicBool>,
}

/// Start progress, written by the stream and timer callbacks.
#[derive(Default)]
struct Watch {
    capture_up: bool,
    playback_up: bool,
    error: Option<LinuxAudioError>,
    done: bool,
}

/// The session's state. Callbacks reach it through `Rc<RefCell<_>>`. The
/// stream callbacks never borrow it, so a stream event that PipeWire raises
/// while the session acts on the state cannot double-borrow.
struct State {
    ml: MainLoopRc,
    core: CoreRc,
    graph: Rc<RefCell<Graph>>,
    defaults: Defaults,
    shared: Arc<Shared>,
    info: Arc<Mutex<LiveInfo>>,
    running: Arc<AtomicBool>,
    restore_file: PathBuf,
    processor: Option<Box<dyn StereoProcessor>>,
    /// The configured default to put back on stop.
    previous: Option<String>,
    target: Option<String>,
    rate: u32,
    stopping: bool,
    stopped: Rc<Cell<bool>>,
    capture: Option<StreamRc>,
    playback: Option<StreamRc>,
    sync: Option<CoreListener>,
}

/// Stream listeners. They must drop before the streams they belong to.
struct Listeners {
    _capture: StreamListener<()>,
    _playback: StreamListener<Render>,
}

/// Runs one session on this thread until the `Stop` command, or until
/// the start fails. `ready` gets the outcome of the start.
pub fn run(
    setup: Setup,
    commands: Receiver<Command>,
    ready: mpsc::Sender<Result<LiveInfo, LinuxAudioError>>,
) {
    let conn = match Conn::open().and_then(|conn| {
        conn.settle()?;
        conn.wait_for_default_metadata(START_TIMEOUT)?;
        Ok(conn)
    }) {
        Ok(conn) => conn,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    let state = Rc::new(RefCell::new(State::new(&conn, setup)));
    let observed = state.clone();
    conn.set_observer(Rc::new(move |change| on_change(&observed, change)));
    let watch = Rc::new(RefCell::new(Watch::default()));
    let stopped = state.borrow().stopped.clone();

    let listeners = match start(&conn, &state, &watch).and_then(|listeners| {
        // Only now does the sink exist for the graph to pick as default;
        // WirePlumber drops a configured default that names no node.
        let st = state.borrow();
        st.defaults.write_configured(Some(SINK_NODE_NAME))?;
        st.running.store(true, Ordering::Release);
        Ok(listeners)
    }) {
        Ok(listeners) => listeners,
        Err(err) => {
            state.borrow_mut().shutdown();
            run_until(&conn, &stopped);
            let _ = ready.send(Err(err));
            return;
        }
    };

    let info = state.borrow().snapshot_info();
    let _ = ready.send(Ok(info));
    let attached = {
        let state = state.clone();
        commands.attach(conn.ml.loop_(), move |command| match command {
            Command::Stop => state.borrow_mut().shutdown(),
        })
    };
    run_until(&conn, &stopped);
    drop(attached);
    drop(listeners);
    drop(state);
    drop(conn);
}

/// Runs the loop until `stopped` is set.
fn run_until(conn: &Conn, stopped: &Cell<bool>) {
    while !stopped.get() {
        conn.ml.run();
    }
}

/// Takes over, then waits for both streams to link or for the start to fail.
/// On success returns the listeners, which the caller keeps alive.
fn start(
    conn: &Conn,
    state: &Rc<RefCell<State>>,
    watch: &Rc<RefCell<Watch>>,
) -> Result<Listeners, LinuxAudioError> {
    let listeners = state.borrow_mut().take_over(conn.ml.clone(), watch)?;
    let timer = {
        let (watch, ml) = (watch.clone(), conn.ml.clone());
        conn.ml.loop_().add_timer(move |_| {
            let mut watch = watch.borrow_mut();
            if !watch.done {
                watch.error = Some(LinuxAudioError::Unavailable(
                    "the output did not link in 5 s".into(),
                ));
                watch.done = true;
                ml.quit();
            }
        })
    };
    timer.update_timer(Some(START_TIMEOUT), None);
    while !watch.borrow().done {
        conn.ml.run();
    }
    drop(timer);
    let error = watch.borrow_mut().error.take();
    match error {
        Some(err) => Err(err),
        None => Ok(listeners),
    }
}

fn on_change(state: &Rc<RefCell<State>>, change: Change) {
    let mut st = state.borrow_mut();
    if st.stopping {
        return;
    }
    match change {
        Change::Configured(Some(name)) if name != SINK_NODE_NAME => st.follow(name),
        Change::Configured(_) => {}
        Change::SinkRemoved(name) => {
            if st.target.as_deref() == Some(name.as_str()) {
                let next = choose_target(&st.graph.borrow(), None);
                st.retarget(next);
            }
        }
    }
}

impl State {
    fn new(conn: &Conn, setup: Setup) -> Self {
        Self {
            ml: conn.ml.clone(),
            core: conn.core.clone(),
            graph: conn.graph.clone(),
            defaults: conn.defaults.clone(),
            shared: setup.shared,
            info: setup.info,
            running: setup.running,
            restore_file: setup.restore_file,
            processor: Some(setup.processor),
            previous: None,
            target: None,
            rate: FALLBACK_RATE,
            stopping: false,
            stopped: Rc::new(Cell::new(false)),
            capture: None,
            playback: None,
            sync: None,
        }
    }

    /// Writes the restore file, takes the default, and creates and connects
    /// both streams. The previous default is the configured one, unless a
    /// crash left Neutrafi there: then it is the restore file's value.
    fn take_over(
        &mut self,
        ml: MainLoopRc,
        watch: &Rc<RefCell<Watch>>,
    ) -> Result<Listeners, LinuxAudioError> {
        let graph = self.graph.clone();
        let (previous, target, rate) = {
            let graph = graph.borrow();
            let configured = graph.configured_name();
            let previous = if configured.as_deref() == Some(SINK_NODE_NAME) {
                restore::read(&self.restore_file)?.flatten()
            } else {
                configured
            }
            // Never hand Neutrafi back to itself on stop.
            .filter(|name| name != SINK_NODE_NAME);
            let target =
                choose_target(&graph, previous.clone()).ok_or(LinuxAudioError::NoOutput)?;
            check_target(&target)?;
            let rate = graph
                .sink(&target)
                .and_then(|sink| sink.rate)
                .or(graph.clock_rate())
                .unwrap_or(FALLBACK_RATE);
            (previous, target, rate)
        };
        restore::write(&self.restore_file, previous.as_deref())?;
        self.previous = previous;
        self.rate = rate;

        let processor = self
            .processor
            .take()
            .ok_or_else(|| LinuxAudioError::PipeWire("no processor".into()))?;
        let capture = StreamRc::new(self.core.clone(), SINK_NODE_NAME, capture_props())
            .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))?;
        let playback = StreamRc::new(self.core.clone(), OUTPUT_NODE_NAME, playback_props(&target))
            .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))?;
        self.capture = Some(capture.clone());
        self.playback = Some(playback.clone());
        let capture_listener = {
            let (watch, ml, running) = (watch.clone(), ml.clone(), self.running.clone());
            capture_listener(&capture, self.shared.clone(), move |new| {
                on_stream_state(&watch, &ml, &running, Side::Capture, new)
            })?
        };
        self.shared
            .capture
            .store(capture.as_raw_ptr(), Ordering::Release);
        let playback_listener = {
            let (watch, ml, running) = (watch.clone(), ml.clone(), self.running.clone());
            playback_listener(
                &playback,
                Render::new(processor, f64::from(rate)),
                self.shared.clone(),
                move |new| on_stream_state(&watch, &ml, &running, Side::Playback, new),
            )?
        };
        // Playback first, so it is active before capture triggers it.
        self.connect_playback(&target)?;
        connect_with_format(&capture, Direction::Input, capture_flags(), rate)?;
        Ok(Listeners {
            _capture: capture_listener,
            _playback: playback_listener,
        })
    }

    /// The user picked another output, or Neutrafi did: that sink becomes the
    /// previous default, the playback stream moves to it, and the default
    /// goes back to Neutrafi.
    fn follow(&mut self, name: String) {
        if self.graph.borrow().sink(&name).is_none() {
            return;
        }
        if let Err(err) = restore::write(&self.restore_file, Some(&name)) {
            tracing::warn!(%err, "could not update the restore file");
        }
        self.previous = Some(name.clone());
        self.retarget(Some(name));
        if let Err(err) = self.defaults.write_configured(Some(SINK_NODE_NAME)) {
            tracing::warn!(%err, "could not set the default back to neutrafi");
        }
    }

    /// Moves the playback stream to `next`, or leaves it idle for `None`.
    fn retarget(&mut self, next: Option<String>) {
        self.disconnect_playback();
        if let Some(name) = next {
            if let Err(err) = self.connect_playback(&name) {
                tracing::warn!(%err, "could not move the output");
            }
        }
    }

    /// Points the playback stream at `name` and connects it. The guard refuses
    /// Neutrafi's own sink.
    fn connect_playback(&mut self, name: &str) -> Result<(), LinuxAudioError> {
        check_target(name)?;
        let playback = self
            .playback
            .as_ref()
            .ok_or_else(|| LinuxAudioError::PipeWire("no playback stream".into()))?;
        let props = target_props(name);
        // SAFETY: `playback` is a live stream owned by this thread, and the
        // dictionary is valid for the duration of the call.
        let updated = unsafe {
            pipewire::sys::pw_stream_update_properties(playback.as_raw_ptr(), props.dict().as_raw())
        };
        if updated < 0 {
            return Err(LinuxAudioError::PipeWire(format!(
                "target update failed: {updated}"
            )));
        }
        connect_with_format(playback, Direction::Output, playback_flags(), self.rate)?;
        self.shared
            .playback
            .store(playback.as_raw_ptr(), Ordering::Release);
        self.target = Some(name.to_owned());
        let description = self
            .graph
            .borrow()
            .sink(name)
            .map_or_else(|| name.to_owned(), |sink| sink.description.clone());
        self.publish(Some(name), &description);
        Ok(())
    }

    fn disconnect_playback(&mut self) {
        self.shared
            .playback
            .store(std::ptr::null_mut(), Ordering::Release);
        if let Some(playback) = &self.playback {
            let _ = playback.disconnect();
        }
        self.target = None;
        self.publish(None, "");
    }

    /// Stops the streams and gives the default back. The loop then quits once
    /// the server has answered the sync that follows.
    fn shutdown(&mut self) {
        self.stopping = true;
        self.running.store(false, Ordering::Release);
        self.disconnect_playback();
        if let Some(capture) = &self.capture {
            let _ = capture.disconnect();
        }
        self.shared
            .capture
            .store(std::ptr::null_mut(), Ordering::Release);
        if let Err(err) = self.defaults.write_configured(self.previous.as_deref()) {
            tracing::warn!(%err, "could not restore the default output");
        }
        if let Err(err) = restore::remove(&self.restore_file) {
            tracing::warn!(%err, "could not remove the restore file");
        }
        let (ml, stopped) = (self.ml.clone(), self.stopped.clone());
        match self.core.sync(0) {
            Ok(pending) => {
                self.sync = Some(
                    self.core
                        .add_listener_local()
                        .done(move |id, seq| {
                            if id == pipewire::core::PW_ID_CORE && seq == pending {
                                stopped.set(true);
                                ml.quit();
                            }
                        })
                        .register(),
                );
            }
            Err(_) => self.stopped.set(true),
        }
    }

    fn publish(&self, target: Option<&str>, description: &str) {
        let mut info = self
            .info
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        info.target = target.unwrap_or_default().to_owned();
        info.target_description = description.to_owned();
        info.sample_rate = f64::from(self.rate);
    }

    fn snapshot_info(&self) -> LiveInfo {
        self.info
            .lock()
            .map(|info| info.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }
}

#[derive(Clone, Copy)]
enum Side {
    Capture,
    Playback,
}

/// Start progress and failures from a stream. After the start, a stream error
/// stops the session's "running" flag.
fn on_stream_state(
    watch: &Rc<RefCell<Watch>>,
    ml: &MainLoopRc,
    running: &AtomicBool,
    side: Side,
    new: StreamState,
) {
    let mut watch = watch.borrow_mut();
    match new {
        StreamState::Error(message) => {
            running.store(false, Ordering::Release);
            if !watch.done {
                watch.error = Some(LinuxAudioError::PipeWire(message));
                watch.done = true;
                ml.quit();
            }
        }
        StreamState::Paused | StreamState::Streaming => {
            match side {
                Side::Capture => watch.capture_up = true,
                Side::Playback => watch.playback_up = true,
            }
            if watch.capture_up && watch.playback_up && !watch.done {
                watch.done = true;
                ml.quit();
            }
        }
        StreamState::Unconnected | StreamState::Connecting => {}
    }
}
