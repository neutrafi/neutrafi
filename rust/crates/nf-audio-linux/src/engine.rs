//! The session thread. It owns one PipeWire connection and both streams. It
//! takes the default output over, keeps the playback stream on the real
//! output, follows the user's default choice, mirrors the sink volume, moves
//! application streams through Neutrafi, and gives everything back on stop.
//! Control-side handles talk to it only through [`Command`] and the shared
//! atomics.

mod apps;
mod recover;
mod sink_volume;

use crate::conn::{Change, Conn, Defaults};
use crate::format::Kind;
use crate::graph::{base_name, check_target, choose_target, Graph, FALLBACK_RATE};
use crate::rt::{Render, Shared};
use crate::streams::{
    capture_flags, capture_listener, connect_with_format, playback_channels, playback_flags,
    playback_listener, playback_props, target_props,
};
use crate::volume::SinkVolume;
use crate::{
    restore, LinuxAudioError, LiveInfo, StereoProcessor, OUTPUT_NODE_NAME, SINK_NODE_NAME,
};
use pipewire::channel::Receiver;
use pipewire::core::{CoreRc, Listener as CoreListener, PW_ID_CORE};
use pipewire::main_loop::MainLoopRc;
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamListener, StreamRc, StreamState};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// How long the output may take to link before the start fails.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the start waits for the capture stream to stream.
const STREAM_START_TIMEOUT: Duration = Duration::from_secs(2);

/// Messages the control side sends to the session thread.
pub enum Command {
    Stop,
    /// Mirror a device volume onto the Neutrafi sink.
    SetVolume(SinkVolume),
}

/// Gets the node name of an output, without a duplicate suffix such as `.2`,
/// before the first block goes to it.
pub type OutputCallback = Box<dyn Fn(&str) + Send>;

/// Everything the session thread needs from the control side.
pub struct Setup {
    pub processor: Box<dyn StereoProcessor>,
    pub restore_file: PathBuf,
    pub shared: Arc<Shared>,
    pub info: Arc<Mutex<LiveInfo>>,
    pub running: Arc<AtomicBool>,
    pub on_sink_volume: Option<Box<dyn Fn(SinkVolume) + Send>>,
    pub on_output: Option<OutputCallback>,
    pub initial_volume: Option<SinkVolume>,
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
    /// True once the restore file holds the previous default. Only then does
    /// the stop have a default to give back.
    taken: bool,
    processor: Option<Box<dyn StereoProcessor>>,
    /// The configured default to put back on stop.
    previous: Option<String>,
    target: Option<String>,
    rate: u32,
    /// The device volume to mirror at start, from the device or the caller.
    initial_volume: Option<SinkVolume>,
    /// Told about each output before the playback stream connects to it.
    on_output: Option<OutputCallback>,
    /// The sink volume, shared with the capture stream's param callback.
    volume: Rc<RefCell<sink_volume::Link>>,
    /// Application streams this session moved, by node id.
    moves: BTreeMap<u32, apps::Moved>,
    /// True once the takeover is complete; the stream moves run only then.
    live: bool,
    /// True between a restarted session manager and the engine's re-takeover.
    recovering: bool,
    /// True while the reconnected capture stream still has to publish the
    /// default again and finish the restart recovery.
    pending_reclaim: bool,
    /// Set while a new capture stream waits to be streaming before its Props
    /// are written back.
    volume_rewrite: bool,
    stopping: bool,
    stopped: Rc<Cell<bool>>,
    capture: Option<StreamRc>,
    playback: Option<StreamRc>,
    sync: Option<CoreListener>,
    recover_sync: Option<CoreListener>,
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
    let lost = recover::end_when_lost(&conn, &state.borrow(), &watch);

    let outcome = start(&conn, &state, &watch).and_then(|listeners| {
        // Only now does the sink exist for the graph to pick as default;
        // WirePlumber drops a configured default that names no node.
        await_streaming(&conn, &state);
        state.borrow_mut().finish_start()?;
        Ok(listeners)
    });
    let listeners = match outcome {
        Ok(listeners) => listeners,
        Err(err) => {
            state.borrow_mut().shutdown();
            run_until(&conn, &stopped);
            let _ = ready.send(Err(err));
            drop(lost);
            conn.clear_observer();
            return;
        }
    };

    let info = state.borrow().snapshot_info();
    let _ = ready.send(Ok(info));
    let attached = {
        let state = state.clone();
        commands.attach(conn.ml.loop_(), move |command| match command {
            Command::Stop => state.borrow_mut().shutdown(),
            Command::SetVolume(volume) => state.borrow().set_volume(volume),
        })
    };
    run_until(&conn, &stopped);
    if !state.borrow().stopping {
        state.borrow().publish(None, "");
    }
    drop(attached);
    drop(lost);
    drop(listeners);
    conn.clear_observer();
    drop(state);
    drop(conn);
}

/// Runs the loop until the capture stream streams. The sink ignores a volume
/// written before that, so the mirror waits for it.
fn await_streaming(conn: &Conn, state: &Rc<RefCell<State>>) {
    let deadline = std::time::Instant::now() + STREAM_START_TIMEOUT;
    loop {
        let streaming = state
            .borrow()
            .capture
            .as_ref()
            .is_some_and(|c| matches!(c.state(), StreamState::Streaming));
        if streaming || std::time::Instant::now() >= deadline {
            return;
        }
        conn.ml
            .loop_()
            .iterate(pipewire::loop_::Timeout::Finite(Duration::from_millis(10)));
    }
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
    let listeners = state
        .borrow_mut()
        .take_over(conn.ml.clone(), state.clone(), watch)?;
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
    if change == Change::DefaultsBack {
        return await_defaults(state);
    }
    let mut st = state.borrow_mut();
    if st.stopping {
        return;
    }
    if change == Change::DefaultsGone {
        if st.live {
            st.recovering = true;
        }
        return;
    }
    match change {
        Change::Configured(Some(name)) if base_name(&name) != SINK_NODE_NAME && !st.recovering => {
            st.follow(name);
        }
        Change::Configured(_) | Change::DefaultsGone | Change::DefaultsBack => {}
        Change::SinkRemoved(name) => {
            if !st.recovering && st.target.as_deref() == Some(name.as_str()) {
                let next = choose_target(&st.graph.borrow(), None);
                st.retarget(next);
            }
        }
        Change::SinkChannels(name) => st.match_channels(name),
        Change::SinkAdded(name) if name == SINK_NODE_NAME => {
            st.reapply_moves();
            st.reconcile_all();
        }
        // Every output was gone and this is the first one back.
        Change::SinkAdded(_) if st.live && !st.recovering && st.target.is_none() => {
            let next = choose_target(&st.graph.borrow(), st.previous.clone());
            st.retarget(next);
        }
        Change::SinkAdded(_) => {}
        Change::Stream(id) => st.reconcile(id),
        Change::StreamRemoved(id) => st.forget(id),
    }
    st.publish_streams();
}

/// The session manager restarted. Its `default` metadata is new and empty, so
/// the engine waits for the values to arrive (a sync), then takes over again.
fn await_defaults(state: &Rc<RefCell<State>>) {
    let mut st = state.borrow_mut();
    if st.stopping || !st.live {
        return;
    }
    st.recovering = true;
    let Ok(pending) = st.core.sync(0) else {
        st.recovering = false;
        return;
    };
    let owner = state.clone();
    let listener = st
        .core
        .add_listener_local()
        .done(move |id, seq| {
            if id == PW_ID_CORE && seq == pending {
                owner.borrow_mut().reclaim();
            }
        })
        .register();
    st.recover_sync = Some(listener);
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
            taken: false,
            processor: Some(setup.processor),
            previous: None,
            target: None,
            rate: FALLBACK_RATE,
            initial_volume: setup.initial_volume,
            on_output: setup.on_output,
            volume: Rc::new(RefCell::new(sink_volume::Link::new(setup.on_sink_volume))),
            moves: BTreeMap::new(),
            live: false,
            recovering: false,
            pending_reclaim: false,
            volume_rewrite: false,
            stopping: false,
            stopped: Rc::new(Cell::new(false)),
            capture: None,
            playback: None,
            sync: None,
            recover_sync: None,
        }
    }

    /// Writes the restore file, takes the default, and creates and connects
    /// both streams. The previous default is the configured one, unless a
    /// crash left Neutrafi there: then it is the restore file's value.
    fn take_over(
        &mut self,
        ml: MainLoopRc,
        state: Rc<RefCell<State>>,
        watch: &Rc<RefCell<Watch>>,
    ) -> Result<Listeners, LinuxAudioError> {
        let graph = self.graph.clone();
        let (previous, target, rate) = {
            let graph = graph.borrow();
            let configured = graph.configured_name();
            let previous = if configured.as_deref() == Some(SINK_NODE_NAME) {
                // A damaged file must not keep the engine from starting.
                restore::read(&self.restore_file)
                    .unwrap_or_else(|err| {
                        tracing::warn!(%err, "could not read the previous default");
                        None
                    })
                    .and_then(|saved| saved.previous)
            } else {
                configured
            }
            // Never hand Neutrafi back to itself on stop.
            .filter(|name| base_name(name) != SINK_NODE_NAME);
            let target =
                choose_target(&graph, previous.clone()).ok_or(LinuxAudioError::NoOutput)?;
            check_target(&target)?;
            let rate = graph
                .sink(&target)
                .and_then(|sink| sink.rate)
                .or(graph.clock_rate())
                .unwrap_or(FALLBACK_RATE);
            // The device's own volume wins over the caller's guess.
            if let Some(volume) = graph.sink(&target).and_then(|sink| sink.volume.clone()) {
                self.initial_volume = Some(volume);
            }
            (previous, target, rate)
        };
        restore::write(
            &self.restore_file,
            &restore::Saved {
                previous: previous.clone(),
                pins: Vec::new(),
            },
        )?;
        self.taken = true;
        self.previous = previous;
        self.rate = rate;

        let processor = self
            .processor
            .take()
            .ok_or_else(|| LinuxAudioError::PipeWire("no processor".into()))?;
        let capture = StreamRc::new(
            self.core.clone(),
            SINK_NODE_NAME,
            crate::streams::capture_props(),
        )
        .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))?;
        let playback = StreamRc::new(self.core.clone(), OUTPUT_NODE_NAME, playback_props(&target))
            .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))?;
        self.capture = Some(capture.clone());
        self.playback = Some(playback.clone());
        let capture_listener = {
            let (watch, ml, running) = (watch.clone(), ml.clone(), self.running.clone());
            let volume = self.volume.clone();
            let state = state.clone();
            capture_listener(
                &capture,
                self.shared.clone(),
                move |stream, new| {
                    on_stream_state(&watch, &ml, &running, Side::Capture, &new);
                    if let Ok(mut state) = state.try_borrow_mut() {
                        state.on_capture_state(stream, new);
                    }
                },
                move |stream, id, param| sink_volume::on_param(&volume, stream, id, param),
            )?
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
                move |new| on_stream_state(&watch, &ml, &running, Side::Playback, &new),
            )?
        };
        // Playback first, so it is active before capture triggers it.
        self.connect_playback(&target)?;
        connect_with_format(&capture, Direction::Input, capture_flags(), rate, 2)?;
        Ok(Listeners {
            _capture: capture_listener,
            _playback: playback_listener,
        })
    }

    /// The start is linked: mirror the device volume, make Neutrafi the default
    /// again and move the applications that are pinned elsewhere.
    fn finish_start(&mut self) -> Result<(), LinuxAudioError> {
        self.mirror_volume();
        let neutrafi = self.graph.borrow().full_name(SINK_NODE_NAME);
        self.defaults.write_configured(Some(&neutrafi))?;
        self.live = true;
        self.running.store(true, Ordering::Release);
        self.reconcile_all();
        Ok(())
    }

    /// The user picked another output, or Neutrafi did: that sink becomes the
    /// previous default, the playback stream moves to it, and the default
    /// goes back to Neutrafi.
    fn follow(&mut self, name: String) {
        if self.graph.borrow().sink(&name).is_none() {
            return;
        }
        let old = self.previous.replace(name.clone());
        if let Err(err) = self.save_restore() {
            self.previous = old;
            tracing::warn!(%err, "could not update the restore file");
            return;
        }
        self.retarget(Some(name));
        let neutrafi = self.graph.borrow().full_name(SINK_NODE_NAME);
        if let Err(err) = self.defaults.write_configured(Some(&neutrafi)) {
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

    /// An output said how many channels it has: connect again when it is the
    /// one in use and the playback stream has another number.
    fn match_channels(&mut self, name: String) {
        if self.recovering || self.target.as_deref() != Some(name.as_str()) {
            return;
        }
        let wanted = self.graph.borrow().sink(&name).map_or(0, |s| s.channels);
        if playback_channels(wanted) != self.shared.channels.load(Ordering::Acquire) {
            self.retarget(Some(name));
        }
    }

    /// Points the playback stream at `name` and connects it. The guard refuses
    /// Neutrafi's own sink. The stream is disconnected here, so nothing plays
    /// until the owner has loaded this output's sound.
    fn connect_playback(&mut self, name: &str) -> Result<(), LinuxAudioError> {
        check_target(name)?;
        let (full, description, channels) = {
            let graph = self.graph.borrow();
            let full = graph.full_name(name);
            let sink = graph.sink(name);
            let channels = playback_channels(sink.map_or(0, |sink| sink.channels));
            let description = sink.map_or_else(|| full.clone(), |sink| sink.description.clone());
            (full, description, channels)
        };
        let playback = self
            .playback
            .as_ref()
            .ok_or_else(|| LinuxAudioError::PipeWire("no playback stream".into()))?;
        let target = base_name(&full).to_owned();
        if let Some(on_output) = &self.on_output {
            on_output(&target);
        }
        let props = target_props(&full);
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
        // The stream is not connected here, so no callback reads the old count.
        self.shared.channels.store(channels, Ordering::Release);
        connect_with_format(
            playback,
            Direction::Output,
            playback_flags(),
            self.rate,
            channels,
        )?;
        self.shared
            .playback
            .store(playback.as_raw_ptr(), Ordering::Release);
        self.target = Some(target.clone());
        self.publish(Some(&target), &description);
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
        self.live = false;
        self.running.store(false, Ordering::Release);
        self.disconnect_playback();
        if let Some(capture) = &self.capture {
            let _ = capture.disconnect();
        }
        self.shared
            .capture
            .store(std::ptr::null_mut(), Ordering::Release);
        let ids: Vec<u32> = self.moves.keys().copied().collect();
        for id in ids {
            self.restore_stream(id);
        }
        // Already stopped: PipeWire is gone, and the next start restores.
        if self.taken && !self.stopped.get() {
            self.give_default_back();
        }
        self.recover_sync = None;
        let (ml, stopped) = (self.ml.clone(), self.stopped.clone());
        match self.core.sync(0) {
            Ok(pending) => {
                self.sync = Some(
                    self.core
                        .add_listener_local()
                        .done(move |id, seq| {
                            if id == PW_ID_CORE && seq == pending {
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

    /// Restores the default the user had. The restore file goes away only once
    /// nothing is left to restore; otherwise the next start needs it.
    fn give_default_back(&self) {
        let previous = self
            .previous
            .as_deref()
            .map(|name| self.graph.borrow().full_name(name));
        if let Err(err) = self.defaults.write_configured(previous.as_deref()) {
            tracing::warn!(%err, "could not restore the default output");
            return;
        }
        if self.moves.is_empty() {
            if let Err(err) = restore::remove(&self.restore_file) {
                tracing::warn!(%err, "could not remove the restore file");
            }
        }
    }

    fn publish(&self, target: Option<&str>, description: &str) {
        crate::measurement::live::set_target(target);
        let mut info = self
            .info
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        info.target = target.unwrap_or_default().to_owned();
        info.target_description = description.to_owned();
        info.sample_rate = f64::from(self.rate);
    }

    /// Publishes how many streams are moved and how many are encoded.
    fn publish_streams(&self) {
        let passthrough = {
            let graph = self.graph.borrow();
            graph
                .streams()
                .filter(|id| graph.format(*id) == Some(Kind::Encoded))
                .count()
        };
        let mut info = self
            .info
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let moved = self.moved_count();
        info.moved_streams = u32::try_from(moved).unwrap_or(u32::MAX);
        info.passthrough_streams = u32::try_from(passthrough).unwrap_or(u32::MAX);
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
    new: &StreamState,
) {
    let mut watch = watch.borrow_mut();
    match new {
        StreamState::Error(message) => {
            running.store(false, Ordering::Release);
            if !watch.done {
                watch.error = Some(LinuxAudioError::PipeWire(message.clone()));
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
