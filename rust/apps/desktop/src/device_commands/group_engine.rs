//! Group playback engine and reconciliation after device changes.

#[allow(clippy::wildcard_imports)]
use super::*;
#[cfg(target_os = "macos")]
use nf_audio_macos::GroupSession;
#[cfg(target_os = "macos")]
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

#[cfg(target_os = "macos")]
pub(super) struct GroupPlayback {
    group_id: String,
    session: GroupSession,
    targets: Vec<GroupTarget>,
    /// System audio ran on the single output before the group took over.
    resume_live: bool,
    /// When this engine began to play in place of one that faulted.
    repaired: Option<Instant>,
}

/// The one running group. Replaced only with the settings lock held.
#[cfg(target_os = "macos")]
static GROUP_PLAYBACK: Mutex<Option<GroupPlayback>> = Mutex::new(None);

#[cfg(target_os = "macos")]
pub(super) fn group_playback() -> std::sync::MutexGuard<'static, Option<GroupPlayback>> {
    GROUP_PLAYBACK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn running_group_id() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        group_playback()
            .as_ref()
            .map(|playback| playback.group_id.clone())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// The format of the running group and whether its correction panicked.
#[cfg(target_os = "macos")]
pub(crate) fn group_sound() -> Option<(nf_audio_macos::LiveInfo, bool)> {
    group_playback()
        .as_ref()
        .map(|playback| (playback.session.info(), playback.session.panicked()))
}

/// Play a running group with the buffer size its first output has now.
#[cfg(target_os = "macos")]
pub(super) fn follow_group_buffer() {
    if let Some(playback) = group_playback().as_ref() {
        playback.session.follow_buffer();
    }
}

/// The id, name and sample rate of the running group, for the phone. Blocking.
#[cfg(target_os = "macos")]
pub(crate) fn running_group(app: &AppHandle) -> Option<(String, String, f64)> {
    let id = running_group_id()?;
    let (info, _) = group_sound()?;
    let settings = DeviceSettings::load(&device_settings_path(app).ok()?).ok()?;
    let group = settings.groups.into_iter().find(|group| group.id == id)?;
    Some((id, group.name, info.sample_rate))
}

/// The user stopped system audio, so a group stops and nothing takes its place.
/// Call it as [`take_group_engine`].
#[cfg(target_os = "macos")]
pub(crate) fn stop_group(app: &AppHandle) {
    if take_group_engine(app, |group| group.session.stop()).is_some() {
        group_changed(app);
        // The card of the group shows that it stopped.
        let _ = app.emit(DEVICE_EVENT, ());
    }
}

/// Start the running group again with the same destinations. `None` when no
/// group plays. Blocking.
#[cfg(target_os = "macos")]
pub(crate) fn restart_group(app: &AppHandle) -> Option<Result<(), CommandError>> {
    let _guard = settings_guard();
    let (group_id, targets) = {
        let playback = group_playback();
        let playback = playback.as_ref()?;
        (playback.group_id.clone(), playback.targets.clone())
    };
    Some(start_group_engine(app, &group_id, targets))
}

/// A group started or stopped: the windows, the tray and the rule that keeps
/// Neutrafi out of the audio path follow.
#[cfg(target_os = "macos")]
fn group_changed(app: &AppHandle) {
    crate::tray::audio_changed(app);
    crate::bit_perfect::sync(app);
}

/// Take over the engine and play `targets` as one processed mix. A running
/// group or single-output session is stopped first and, if the group cannot
/// start, system audio is restored as it was.
#[cfg(target_os = "macos")]
pub(super) fn start_group_engine(
    app: &AppHandle,
    group_id: &str,
    targets: Vec<GroupTarget>,
) -> Result<(), CommandError> {
    use nf_audio_macos::GroupDestination;
    // A start under way has the controls of the sound, so it ends first. None
    // begins until the group plays or has failed.
    let one_at_a_time = crate::audio_start::one_at_a_time().blocking_lock();
    if crate::audio_start::test_sound_plays() {
        return Err(CommandError::new(
            crate::audio_start::MEASURING,
            "A measurement is running. Play the group when it ends.",
        ));
    }
    // Every target shares this rate; `resolve_group` refused a mismatch.
    let sample_rate = targets.first().map_or(0.0, |target| target.sample_rate);
    let state = app.state::<AppState>();
    // Until the group plays, or system audio again, no app is heard past the
    // level. Only one of the two engines runs, so only one of them is given.
    let (group_muted, group_resumes) =
        take_group_engine(app, |group| (group.session.stop_muted(), group.resume_live))
            .unwrap_or_default();
    let live = crate::audio_commands::end_session_muted(state.inner());
    let resume_live = live.is_some() || group_resumes;
    let _muted = (group_muted, live);
    // It starts system audio again, so call it with `one_at_a_time` free.
    let fail = |error: CommandError| {
        if resume_live {
            restore_live(app);
        }
        // Without system audio nothing else brings back the output's own sound.
        crate::correction_commands::load_output_in_use(
            app,
            crate::correction_commands::default_output(),
        );
        error
    };
    // From here to the running group, nobody else picks the sound that plays.
    let starting = crate::audio_start::begin(app);
    let runtime = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))
        .and_then(|mut control| {
            // A group mixes to several devices, so its level is the software volume.
            control.set_hardware_controls(false, false);
            // A group is an output with a sound of its own.
            if control.play_on(group_id) {
                crate::correction_commands::announce_later(app);
            }
            control
                .prepare_session(sample_rate.round() as u32)
                .map_err(CommandError::internal)
        });
    // Only here is the control free again: starting system audio needs it.
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            drop(starting);
            drop(one_at_a_time);
            return Err(fail(error));
        }
    };
    let destinations = targets
        .iter()
        .map(|target| GroupDestination {
            device_uid: target.device_uid.clone(),
            left_channel: target.left_channel,
            right_channel: target.right_channel,
            trim_db: target.trim_db,
            muted: target.muted,
        })
        .collect();
    match GroupSession::start(destinations, Box::new(crate::LiveEqProcessor::new(runtime))) {
        Ok(session) => {
            if let Ok(mut control) = state.correction.lock() {
                control.refresh_after_start();
            }
            *group_playback() = Some(GroupPlayback {
                group_id: group_id.to_string(),
                session,
                targets,
                resume_live,
                repaired: None,
            });
            drop(starting);
            watch_running_group(app);
            // Every window and the phone now see the group's software path.
            crate::volume_control::emit_current(app, None);
            group_changed(app);
            Ok(())
        }
        Err(error) => {
            if let Ok(mut control) = state.correction.lock() {
                control.clear_session();
            }
            drop(starting);
            drop(one_at_a_time);
            Err(fail(group_start_error(&error)))
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn start_group_engine(
    _app: &AppHandle,
    _group_id: &str,
    _targets: Vec<GroupTarget>,
) -> Result<(), CommandError> {
    Err(CommandError::new(
        "outputs.groups_unsupported",
        "Multi-device output groups are macOS-only.",
    ))
}

#[cfg(target_os = "macos")]
fn group_start_error(error: &nf_audio_macos::GroupError) -> CommandError {
    use nf_audio_macos::GroupError;
    let code = match error {
        GroupError::RateMismatch { .. } => "outputs.group_clock_mismatch",
        GroupError::DeviceMissing(_) | GroupError::DeviceDisconnected(_) => {
            "outputs.group_device_missing"
        }
        GroupError::ChannelsInvalid { .. }
        | GroupError::ChannelsOverlap { .. }
        | GroupError::UnsupportedLayout(_) => "outputs.group_layout_unsupported",
        _ => "outputs.group_start_failed",
    };
    CommandError::new(
        code,
        format!("The group could not start: {error}. No device settings were changed."),
    )
}

/// Rebuild or stop the group that plays now when its engine faults.
#[cfg(target_os = "macos")]
fn watch_running_group(app: &AppHandle) {
    static STARTS: AtomicU64 = AtomicU64::new(0);
    // A rebuild starts a thread of its own, so this one ends with its engine.
    let start = STARTS.fetch_add(1, Ordering::Relaxed) + 1;
    let faulted = move || {
        group_playback()
            .as_ref()
            .filter(|_| STARTS.load(Ordering::Relaxed) == start)
            .map(|playback| playback.session.faulted())
    };
    let app = app.clone();
    std::thread::spawn(move || {
        watch_group(Duration::from_secs(1), faulted, || {
            reconcile_after_device_change(&app);
            let _ = app.emit(DEVICE_EVENT, ());
        });
    });
}

/// Take the running group, if any, `stop` it and release its correction session.
/// Returns the answer of `stop`. Call it with
/// [`one_at_a_time`](crate::audio_start::one_at_a_time) held, except at quit: a
/// start that began meanwhile would lose its controls.
#[cfg(target_os = "macos")]
fn take_group_engine<T>(app: &AppHandle, stop: impl FnOnce(&GroupPlayback) -> T) -> Option<T> {
    let playback = group_playback().take()?;
    let stopped = stop(&playback);
    if let Ok(mut control) = app.state::<AppState>().correction.lock() {
        control.clear_session();
    }
    Some(stopped)
}

/// Stop the running group and hand back to system audio if it took over.
pub(super) fn stop_group_engine(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let taken_over = {
            let _one_at_a_time = crate::audio_start::one_at_a_time().blocking_lock();
            take_group_engine(app, |group| {
                // Until system audio plays again, no app is heard past the level.
                let muted = group.resume_live.then(|| group.session.stop_muted());
                group.session.stop();
                muted
            })
            .flatten()
        };
        if let Some(_muted) = taken_over {
            restore_live(app);
        }
        // The default output's own controls apply again.
        crate::volume_control::emit_current(app, None);
        group_changed(app);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// The user chose one output or route, so a playing group makes way for it.
pub(super) fn leave_group(app: &AppHandle) {
    if running_group_id().is_some() {
        stop_group_engine(app);
    }
}

/// Quit: stop a playing group so system audio returns before the process ends.
pub(crate) fn stop_group_on_exit(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = take_group_engine(app, |group| group.session.stop());
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[cfg(target_os = "macos")]
fn restore_live(app: &AppHandle) {
    if let Err(error) = tauri::async_runtime::block_on(crate::start_audio(app.clone(), app.state()))
    {
        tracing::error!(
            "group playback: could not restore system audio: {}",
            error.message
        );
    }
}

/// Keep saved `playing` flags truthful and apply trims live. A playing group
/// follows [`group_change`]: a destination that went away is dropped while the
/// rest keep playing, and the group stops (handing back to system audio) only
/// when nothing can play. The card shows why.
pub(super) fn reconcile_group_playback(
    app: &AppHandle,
    service: &DeviceService,
    settings: &mut DeviceSettings,
) {
    #[cfg(target_os = "macos")]
    {
        let change = group_playback().as_ref().and_then(|playback| {
            // Unreadable devices say nothing about loss; keep playing.
            let devices = service.backend().list_devices().ok()?;
            let fault = Fault::of(playback.session.faulted(), playback.repaired);
            let change = group_change(
                settings,
                &devices,
                &playback.group_id,
                &playback.targets,
                fault,
            );
            Some((playback.group_id.clone(), fault, change))
        });
        let notice = match change {
            None | Some((_, _, GroupChange::Keep)) => None,
            Some((group_id, fault, GroupChange::Rebuild { targets, notice })) => {
                // A failed rebuild has already restored system audio.
                let notice = start_group_engine(app, &group_id, targets)
                    .map(|()| {
                        if let Some(playback) = group_playback().as_mut() {
                            playback.repaired = (fault != Fault::None).then(Instant::now);
                        }
                        notice
                    })
                    .unwrap_or_else(|error| Some(format!("{} The group stopped.", error.message)));
                Some((group_id, notice))
            }
            Some((group_id, _, GroupChange::Stop(reason))) => {
                stop_group_engine(app);
                Some((group_id, Some(reason)))
            }
        };
        if let Some((group_id, notice)) = notice {
            if let Some(group) = settings
                .groups
                .iter_mut()
                .find(|group| group.id == group_id)
            {
                group.notice = notice;
            }
        }
        // A group whose correction panicked keeps playing uncorrected; say so on its card.
        if let Some(playback) = group_playback()
            .as_ref()
            .filter(|playback| playback.session.panicked())
        {
            if let Some(group) = settings
                .groups
                .iter_mut()
                .find(|group| group.id == playback.group_id)
            {
                group.notice = Some(crate::FAULT_NOTICE.to_string());
            }
        }
        if let Some(playback) = group_playback().as_ref() {
            let group = settings
                .groups
                .iter()
                .find(|group| group.id == playback.group_id);
            for (index, target) in playback.targets.iter().enumerate() {
                if let Some(destination) = group.and_then(|group| {
                    group
                        .destinations
                        .iter()
                        .find(|destination| destination.route_id == target.route_id)
                }) {
                    playback
                        .session
                        .set_destination(index, destination.trim_db, destination.muted);
                }
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, service);
    let running = running_group_id();
    for group in &mut settings.groups {
        group.playing = running.as_deref() == Some(group.id.as_str());
    }
}

/// A destination can vanish while the Outputs page is closed; the device
/// watcher and the fault watcher reconcile its group too, not only the next
/// Outputs refresh.
pub(super) fn reconcile_after_device_change(app: &AppHandle) {
    if running_group_id().is_none() {
        return;
    }
    let Ok(path) = device_settings_path(app) else {
        return;
    };
    let _guard = settings_guard();
    let Ok(mut settings) = DeviceSettings::load(&path) else {
        return;
    };
    reconcile_group_playback(app, service(), &mut settings);
    if let Err(error) = settings.save(&path) {
        tracing::error!("group playback: could not save group state: {error}");
    }
}
