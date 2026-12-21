use super::{
    observe, reconcile_state, release_mute, service, AppHandle, DeviceEvent, DeviceService, Driver,
    Duration, Emitter, FallbackPolicy, Instant, Manager, Mutex, MutexGuard, OnceLock, Receiver,
    WatcherState, OUTPUT_NOTICE_EVENT,
};

pub(super) static STATE: OnceLock<Mutex<WatcherState>> = OnceLock::new();

pub(crate) fn state() -> MutexGuard<'static, WatcherState> {
    STATE
        .get_or_init(|| Mutex::new(WatcherState::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn initialize(service: &DeviceService) {
    let mut state = state();
    if state.baseline.is_none() {
        state.baseline = observe(service);
    }
}

pub fn reconcile_stable(app: &AppHandle) -> bool {
    let service = service();
    let preferences = crate::config::manager(app).config().outputs;
    let survey_active =
        crate::remote_commands::survey_active() || crate::measure_commands::measuring();
    let mut state = state();
    let mut driver = AppDriver { app: app.clone() };
    reconcile_state(
        &mut state,
        service,
        &preferences,
        survey_active,
        &mut driver,
    )
}

pub(super) struct AppDriver {
    pub(super) app: AppHandle,
}

impl Driver for AppDriver {
    fn switch_output(&mut self, _service: &DeviceService, target: &str) -> Result<bool, String> {
        let store = self.app.state::<crate::profile_store::ProfileStore>();
        let profiles = store.inner().clone();
        let before = profiles.list().ok().and_then(|list| list.active_id);
        let result =
            tauri::async_runtime::block_on(crate::device_commands::select_output_automatic(
                self.app.clone(),
                profiles.clone(),
                target.to_string(),
            ));
        result.map_err(|error| error.message)?;
        let after = profiles.list().ok().and_then(|list| list.active_id);
        Ok(before != after)
    }

    fn changed(&mut self, output: bool, profile: bool, volume: bool) {
        if profile {
            let _ = self.app.emit(crate::tray::PROFILE_EVENT, ());
        }
        if output || profile || volume {
            let _ = self.app.emit(crate::device_commands::DEVICE_EVENT, ());
            // The phone mirrors the desktop's output list and active output.
            crate::remote_commands::publish_state();
        }
        if volume {
            crate::volume_control::emit_current(&self.app, None);
        }
        if output || profile || volume {
            crate::tray::refresh(&self.app);
        }
    }

    fn notice(&mut self, message: &str) {
        let _ = self.app.emit(OUTPUT_NOTICE_EVENT, message.to_string());
    }
}

/// Remember the current output when Follow system output turns off, or clear
/// the switch-back guard on any change of the preference.
pub fn follow_system_changed(enabled: bool) {
    let service = service();
    let mut state = state();
    state.follow_system_output = Some(enabled);
    state.reset_follow_guard();
    if !enabled {
        state.pending_lost = None;
    }
    if let Some(fresh) = observe(service) {
        if !enabled {
            state.previous = fresh.current.clone();
        }
        state.baseline = Some(fresh);
    }
}

/// Record an explicit user output choice: end a pending return and release a
/// silence mute Neutrafi owns, then resynchronise the watcher baseline.
pub fn user_chose(app: &AppHandle) {
    let service = service();
    let follow_system = crate::config::manager(app)
        .config()
        .outputs
        .follow_system_output;
    let mut volume_changed = false;
    {
        let mut state = state();
        state.pending_lost = None;
        if let Some(owned) = state.muted_by_us.clone() {
            release_mute(&mut state, service, &owned, &mut volume_changed);
        }
        state.note_user_choice(observe(service), follow_system);
    }
    let _ = app.emit(crate::device_commands::DEVICE_EVENT, ());
    if volume_changed {
        crate::volume_control::emit_current(app, None);
    }
    crate::tray::refresh(app);
    // A user output choice is mirrored to connected phones with the same
    // path as picking an output in the Outputs page.
    crate::remote_commands::publish_state();
}

/// A user message from system or UI unmute: forget a Neutrafi mute.
pub fn note_user_unmute(device_id: &str) {
    // The watcher holds the state lock while it emits its own volume change;
    // never block or deadlock that thread. A later device event catches up.
    let Some(lock) = STATE.get() else {
        return;
    };
    let Ok(mut state) = lock.try_lock() else {
        return;
    };
    note_volume_state(&mut state, Some(device_id), false, "hardware");
}

/// An observed active-output state forgets a silence mute only when the output
/// is now unmuted. Neutrafi's own mute event keeps the state muted, so it does
/// not forget the mute it owns.
pub(super) fn note_volume_state(
    state: &mut WatcherState,
    device_id: Option<&str>,
    muted: bool,
    path: &str,
) {
    if muted || path == "software" {
        return;
    }
    if let Some(id) = device_id {
        if state.muted_by_us.as_deref() == Some(id) {
            state.muted_by_us = None;
        }
    }
}

/// Quit: undo a silence mute that Neutrafi itself applied.
pub fn unmute_on_exit(app: &AppHandle) {
    let service = service();
    let mut volume_changed = false;
    {
        let mut state = state();
        if let Some(owned) = state.muted_by_us.clone() {
            release_mute(&mut state, service, &owned, &mut volume_changed);
        }
    }
    if volume_changed {
        crate::volume_control::emit_current(app, None);
    }
}

/// How long the device list must stay quiet before acting. Silence exists so
/// that the speakers do not play out loud, so it cannot wait as long.
pub fn stable_window(app: &AppHandle) -> Duration {
    match crate::config::manager(app).config().outputs.fallback {
        FallbackPolicy::Silence => Duration::from_millis(150),
        _ => Duration::from_secs(1),
    }
}

pub fn survey_running() -> bool {
    crate::remote_commands::survey_active() || crate::measure_commands::measuring()
}

/// Watch device events: coalesce bursts for immediate UI refresh, act only
/// after the list stayed quiet for `stable_window`, and poll slowly while a
/// measurement defers the decision. A `Volume` event runs `on_volume` at once:
/// it does not drain, restart the stable window or reconcile.
pub fn watch_loop(
    receiver: &Receiver<DeviceEvent>,
    stable_window: impl Fn() -> Duration,
    mut on_event: impl FnMut(DeviceEvent),
    mut on_volume: impl FnMut(),
    mut reconcile: impl FnMut() -> bool,
    mut survey_active: impl FnMut() -> bool,
    mut should_stop: impl FnMut() -> bool,
) {
    let mut deferred = false;
    let mut pending: Option<DeviceEvent> = None;
    loop {
        if should_stop() {
            return;
        }
        let first = if let Some(event) = pending.take() {
            Some(event)
        } else if deferred {
            match receiver.recv_timeout(Duration::from_millis(250)) {
                Ok(event) => Some(event),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !survey_active() {
                        deferred = reconcile();
                    }
                    None
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match receiver.recv() {
                Ok(event) => Some(event),
                Err(_) => return,
            }
        };
        let Some(first) = first else {
            continue;
        };
        if first == DeviceEvent::Volume {
            pending = skip_volume(receiver);
            on_volume();
            continue;
        }
        let mut latest = first;
        drain_quiet(receiver, &mut latest, &mut on_volume);
        on_event(latest);
        let mut last_event = Instant::now();
        loop {
            if should_stop() {
                return;
            }
            let remaining = stable_window().saturating_sub(last_event.elapsed());
            if remaining.is_zero() {
                break;
            }
            let received = if let Some(event) = pending.take() {
                Some(event)
            } else {
                match receiver.recv_timeout(remaining) {
                    Ok(event) => Some(event),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            };
            match received {
                None => break,
                Some(DeviceEvent::Volume) => {
                    pending = skip_volume(receiver);
                    on_volume();
                }
                Some(event) => {
                    latest = event;
                    drain_quiet(receiver, &mut latest, &mut on_volume);
                    on_event(latest);
                    last_event = Instant::now();
                }
            }
        }
        deferred = reconcile();
    }
}

/// Drop queued `Volume` duplicates and return the first other event, so a held
/// key or a knob drag reads the output once per batch. Call it before reading:
/// an event dropped after the read could be a change the read did not see.
fn skip_volume(receiver: &Receiver<DeviceEvent>) -> Option<DeviceEvent> {
    loop {
        match receiver.try_recv() {
            Ok(DeviceEvent::Volume) => {}
            other => return other.ok(),
        }
    }
}

/// Collapse a burst of events into the last one. A `Volume` event runs at once
/// and neither ends the burst nor makes it last longer.
pub(super) fn drain_quiet(
    receiver: &Receiver<DeviceEvent>,
    latest: &mut DeviceEvent,
    on_volume: &mut impl FnMut(),
) {
    const QUIET: Duration = Duration::from_millis(120);
    let mut until = Instant::now() + QUIET;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        let next = match receiver.recv_timeout(left) {
            Ok(DeviceEvent::Volume) => {
                let other = skip_volume(receiver);
                on_volume();
                other
            }
            Ok(event) => Some(event),
            Err(_) => return,
        };
        if let Some(event) = next {
            *latest = event;
            until = Instant::now() + QUIET;
        }
    }
}
