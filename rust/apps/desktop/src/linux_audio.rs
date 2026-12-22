//! Linux live correction: the restore file, the start options, and the volume
//! bridge between the Neutrafi sink and the output device.
//!
//! The device keeps the level. The sink shows it, and a change made on the
//! sink (its own volume control, `pactl`) is written to the device. Device
//! levels use `pactl`'s scale: the sink's linear channel volume is the device
//! level cubed.
//!
//! Device reports must not fight a user dragging the sink. While a write is
//! queued or running, or a device read started before the last write finished,
//! the report is dropped. After the last write the sink settles on what the
//! device really took.

use crate::app_state::{LiveEqProcessor, LiveSession};
use crate::correction_commands::CorrectionRuntime;
use crate::{device_commands, volume_control, AppHandle, AppState};
use nf_audio_linux::{LinuxAudioSession, SessionOptions, SinkVolume};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tauri::Manager;

/// Where the engine keeps the output it replaced, so a crash can undo it.
const RESTORE_FILE: &str = "linux-audio-restore.json";
/// The Neutrafi sink is stereo (`[ FL FR ]`).
const SINK_CHANNELS: usize = 2;

/// Pure state of the two-way volume bridge. Tests drive it without audio.
#[derive(Clone, Debug, Default)]
struct VolumeBridge {
    /// What the device last took or reported.
    device: Option<SinkVolume>,
    /// What the sink currently shows.
    shown: Option<SinkVolume>,
    /// The newest value the user asked for on the sink, waiting for a write.
    requested: Option<SinkVolume>,
    /// The value the writer is currently applying to the device.
    writing: Option<SinkVolume>,
    /// True while the device write outcome is being shown on the sink.
    settling: bool,
    /// Bumped on every sink request and write completion, so a device read
    /// that started before a write cannot mirror its stale value back.
    revision: u64,
}

impl VolumeBridge {
    fn new(initial: Option<SinkVolume>) -> Self {
        Self {
            device: initial.clone(),
            shown: initial,
            ..Self::default()
        }
    }

    /// A change made on the sink. Returns whether the writer must be woken.
    fn sink_changed(&mut self, volume: SinkVolume) -> bool {
        if self.writing.is_none()
            && self.requested.is_none()
            && self
                .device
                .as_ref()
                .is_some_and(|device| device.same(&volume))
        {
            self.shown = Some(volume);
            return false;
        }
        self.requested = Some(volume.clone());
        self.shown = Some(volume);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// The next value to write to the device, if the writer is free.
    fn take_write(&mut self) -> Option<SinkVolume> {
        if self.writing.is_some() {
            return None;
        }
        let next = self.requested.take()?;
        self.writing = Some(next.clone());
        self.revision = self.revision.wrapping_add(1);
        Some(next)
    }

    /// A finished device write. `Ok(taken)` is what the device really took;
    /// `Err(())` means the device kept its previous value. Returns a value to
    /// show on the sink when the last write needs settling.
    fn write_finished(&mut self, result: Result<SinkVolume, ()>) -> Option<SinkVolume> {
        self.writing = None;
        self.settling = false;
        self.revision = self.revision.wrapping_add(1);
        match result {
            Ok(taken) => {
                self.device = Some(taken.clone());
                if self.requested.is_some() {
                    // A newer drag value is already queued; show neither the
                    // intermediate result nor an old device level.
                    return None;
                }
                self.shown = Some(taken.clone());
                self.settling = true;
                Some(taken)
            }
            Err(()) => {
                if self.requested.is_some() {
                    return None;
                }
                let device = self.device.clone()?;
                self.shown = Some(device.clone());
                self.settling = true;
                Some(device)
            }
        }
    }

    /// True while the settled value is still what the sink should show. A new
    /// drag during the settle keeps its own value on the sink.
    fn settle_still_wanted(&self, settled: &SinkVolume) -> bool {
        self.requested.is_none() && self.shown.as_ref().is_some_and(|shown| shown.same(settled))
    }

    /// The writer showed the settled value on the sink (or skipped it because
    /// a newer drag won). Device reports count again from here.
    fn settle_finished(&mut self) {
        self.settling = false;
    }

    /// Starts a device read when the bridge is idle. The returned ticket must
    /// be passed to [`Self::device_reported`] after the read.
    fn report_begin(&mut self) -> Option<u64> {
        if self.writing.is_some() || self.requested.is_some() || self.settling {
            return None;
        }
        Some(self.revision)
    }

    /// A device value read for `ticket`. Returns the value to mirror onto the
    /// sink, or `None` when it is stale, unchanged or from the wrong moment.
    fn device_reported(&mut self, volume: SinkVolume, ticket: u64) -> Option<SinkVolume> {
        if ticket != self.revision
            || self.writing.is_some()
            || self.requested.is_some()
            || self.settling
        {
            return None;
        }
        if self.shown.as_ref().is_some_and(|shown| shown.same(&volume)) {
            self.device = Some(volume);
            return None;
        }
        self.device = Some(volume.clone());
        self.shown = Some(volume.clone());
        Some(volume)
    }
}

/// Shared bridge state. Reads and writes only happen under this lock.
static BRIDGE: Mutex<VolumeBridge> = Mutex::new(VolumeBridge {
    device: None,
    shown: None,
    requested: None,
    writing: None,
    settling: false,
    revision: 0,
});

fn bridge() -> MutexGuard<'static, VolumeBridge> {
    BRIDGE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The device level (`pactl`'s 0..=1 scale) for a sink channel volume.
pub(crate) fn device_level(sink_channel: f32) -> f32 {
    sink_channel.clamp(0.0, 1.0).cbrt()
}

/// The sink's linear channel volume for a device level.
pub(crate) fn sink_channel(device_level: f32) -> f32 {
    device_level.clamp(0.0, 1.0).powi(3)
}

/// The sink volume that shows a device at `level`, muted or not.
pub(crate) fn sink_volume_for(level: f32, muted: bool) -> SinkVolume {
    SinkVolume {
        volumes: vec![sink_channel(level); SINK_CHANNELS],
        mute: muted,
    }
}

/// The loudest channel's device level: the one level the device takes.
fn loudest_device_level(volume: &SinkVolume) -> f32 {
    device_level(volume.volumes.iter().copied().fold(0.0_f32, f32::max))
}

/// The restore file in the app data folder.
pub(crate) fn restore_file(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join(RESTORE_FILE))
        .map_err(|error| error.to_string())
}

/// Puts the default output back when a crash left the takeover behind. Runs
/// first at start, before anything else touches audio.
pub(crate) fn recover_after_crash(app: &AppHandle) {
    let path = match restore_file(app) {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!("Could not find the audio restore file: {error}");
            return;
        }
    };
    match nf_audio_linux::restore_after_crash(&path) {
        Ok(true) => tracing::info!("Restored the output that a crash had left Neutrafi on."),
        Ok(false) => {}
        Err(error) => tracing::warn!("Could not restore the output after a crash: {error}"),
    }
}

/// The device's volume and mute as the sink shows them, or `None` when no
/// output is in use.
fn device_sink_volume() -> Option<SinkVolume> {
    let backend = device_commands::service().backend();
    let uid = backend.default_output_uid().ok()??;
    let volume = backend.get_volume(&uid).ok()??;
    let muted = backend
        .get_mute(&uid)
        .ok()
        .flatten()
        .is_some_and(|mute| mute.muted);
    Some(sink_volume_for(volume.level, muted))
}

/// Starts the live session with the restore file, the device's volume and the
/// callback that carries the sink's own changes to the device.
pub(crate) fn start_session(
    app: &AppHandle,
    runtime: CorrectionRuntime,
) -> Result<LiveSession, String> {
    let initial = device_sink_volume();
    *bridge() = VolumeBridge::new(initial.clone());
    let callback_app = app.clone();
    let output_app = app.clone();
    let options = SessionOptions {
        restore_file: restore_file(app)?,
        initial_volume: initial,
        on_sink_volume: Some(Box::new(move |volume| {
            from_sink(&callback_app, volume);
        })),
        // Called between two outputs, while nothing plays.
        on_output: Some(Box::new(move |output| {
            crate::correction_commands::output_starts(&output_app, output);
        })),
    };
    match LinuxAudioSession::start(Box::new(LiveEqProcessor::new(runtime)), options) {
        Ok(session) => Ok(session),
        Err(error) => {
            session_ended();
            Err(error.to_string())
        }
    }
}

/// Forgets the bridge when the session ends, so the next start begins from
/// what the device says.
pub(crate) fn session_ended() {
    *bridge() = VolumeBridge::default();
}

/// A change the user made on the Neutrafi sink: write it to the device once.
/// Runs on the engine's thread, so it only queues the write.
fn from_sink(app: &AppHandle, volume: SinkVolume) {
    if !bridge().sink_changed(volume) {
        return;
    }
    let Some(sender) = writer() else {
        // A plain `let`, so the bridge lock is free again: settling takes it.
        let settled = bridge().write_finished(Err(()));
        if let Some(settled) = settled {
            settle_on_sink(app, settled);
        }
        return;
    };
    sender.send(app.clone()).ok();
}

/// The device volume follows the sink through one writer thread. It keeps only
/// the newest value, so a drag of the sink slider does not queue up `pactl`.
fn writer() -> Option<&'static Sender<AppHandle>> {
    static WRITER: OnceLock<Option<Sender<AppHandle>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<AppHandle>();
            let spawned = std::thread::Builder::new()
                .name("neutrafi-sink-volume".into())
                .spawn(move || {
                    while let Ok(mut app) = receiver.recv() {
                        while let Ok(newer) = receiver.try_recv() {
                            app = newer;
                        }
                        loop {
                            let Some(volume) = bridge().take_write() else {
                                break;
                            };
                            let outcome = write_device(&app, &volume);
                            let settled = bridge().write_finished(outcome);
                            if let Some(volume) = settled {
                                settle_on_sink(&app, volume);
                            }
                        }
                    }
                });
            match spawned {
                Ok(_) => Some(sender),
                Err(error) => {
                    tracing::warn!("Could not start the sink volume writer: {error}");
                    None
                }
            }
        })
        .as_ref()
}

/// Sets the device's level and mute from the sink's, then shows the result.
fn write_device(app: &AppHandle, volume: &SinkVolume) -> Result<SinkVolume, ()> {
    let backend = device_commands::service().backend();
    let Ok(Some(uid)) = backend.default_output_uid() else {
        return Err(());
    };
    let level = match backend.set_volume(&uid, loudest_device_level(volume)) {
        Ok(taken) => taken.level,
        Err(error) => {
            tracing::warn!("Could not set the output volume: {error}");
            return Err(());
        }
    };
    let muted = match backend.set_mute(&uid, volume.mute) {
        Ok(taken) => taken.muted,
        Err(error) => {
            tracing::warn!("Could not set the output mute: {error}");
            backend
                .get_mute(&uid)
                .ok()
                .flatten()
                .map_or(volume.mute, |mute| mute.muted)
        }
    };
    volume_control::emit_current(app, None);
    Ok(sink_volume_for(level, muted))
}

/// Shows the settled device value on the sink unless a newer drag replaced it.
fn settle_on_sink(app: &AppHandle, volume: SinkVolume) {
    let wanted = bridge().settle_still_wanted(&volume);
    if wanted {
        show_on_sink(app, volume);
    }
    bridge().settle_finished();
}

/// Shows a volume on the Neutrafi sink if a live session is running.
fn show_on_sink(app: &AppHandle, volume: SinkVolume) {
    let state = app.state::<AppState>();
    let Ok(live) = state.live.lock() else {
        return;
    };
    if let Some(session) = live.as_ref() {
        session.set_sink_volume(volume);
    }
}

/// Shows the device's volume on the Neutrafi sink when it changed. Called on
/// every device event; a change the sink made itself is dropped while its
/// write runs or when the device read raced a write.
pub(crate) fn mirror_device(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.live.lock().is_ok_and(|live| live.is_some()) {
        return;
    }
    let Some(ticket) = bridge().report_begin() else {
        return;
    };
    let Some(volume) = device_sink_volume() else {
        return;
    };
    let Ok(live) = state.live.lock() else {
        return;
    };
    let Some(session) = live.as_ref() else {
        return;
    };
    if let Some(volume) = bridge().device_reported(volume, ticket) {
        session.set_sink_volume(volume);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(level: f32, muted: bool) -> SinkVolume {
        sink_volume_for(level, muted)
    }

    fn same(actual: &SinkVolume, expected: &SinkVolume) -> bool {
        actual.same(expected)
    }

    #[test]
    fn copied_linux_node_names_match_the_engine() {
        assert_eq!(
            nf_devices::LINUX_SINK_NODE_NAME,
            nf_audio_linux::SINK_NODE_NAME
        );
        assert_eq!(
            nf_devices::LINUX_OUTPUT_NODE_NAME,
            nf_audio_linux::OUTPUT_NODE_NAME
        );
    }

    #[test]
    fn device_level_is_the_cube_root_of_the_sink_channel() {
        for level in [0.0_f32, 0.1, 0.25, 0.5, 0.8, 1.0] {
            let round_trip = device_level(sink_channel(level));
            assert!((round_trip - level).abs() < 1e-6, "{level}");
        }
        assert!((sink_channel(0.5) - 0.125).abs() < 1e-6);
        assert!((device_level(0.125) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        assert_eq!(sink_channel(2.0), 1.0);
        assert_eq!(device_level(-1.0), 0.0);
    }

    #[test]
    fn the_loudest_channel_sets_the_device_level() {
        let volume = SinkVolume {
            volumes: vec![0.125, 0.001],
            mute: false,
        };
        assert!((loudest_device_level(&volume) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_different_level_or_mute_is_a_change() {
        let base = sink_volume_for(0.5, false);
        assert!(!base.same(&sink_volume_for(0.6, false)));
        assert!(!base.same(&sink_volume_for(0.5, true)));
    }

    #[test]
    fn a_drag_ignores_late_device_reports_and_writes_only_the_newest_value() {
        let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
        let stale_ticket = bridge.report_begin().expect("idle monitor");
        assert!(bridge.sink_changed(volume(0.4, false)));
        assert!(same(
            &bridge.take_write().expect("first write"),
            &volume(0.4, false)
        ));
        assert!(bridge.report_begin().is_none(), "a write is running");
        assert!(bridge.sink_changed(volume(0.5, false)));
        assert!(bridge.sink_changed(volume(0.8, false)));
        assert!(
            bridge.take_write().is_none(),
            "the newest drag waits for the writer"
        );
        assert!(
            bridge
                .device_reported(volume(0.25, false), stale_ticket)
                .is_none(),
            "a late device report never goes back to the sink"
        );
        assert!(
            bridge.write_finished(Ok(volume(0.4, false))).is_none(),
            "do not settle on an intermediate write while a newer value is queued"
        );
        assert!(same(
            &bridge.take_write().expect("queued write"),
            &volume(0.8, false)
        ));
        assert!(bridge
            .device_reported(volume(0.4, false), stale_ticket)
            .is_none());
        let settled = bridge
            .write_finished(Ok(volume(0.8, false)))
            .expect("settle after the last write");
        assert!(same(&settled, &volume(0.8, false)));
        assert!(
            bridge.report_begin().is_none(),
            "own result is not shown yet"
        );
        bridge.settle_finished();
        let ticket = bridge.report_begin().expect("idle again");
        assert!(bridge.device_reported(volume(0.8, false), ticket).is_none());
        assert!(bridge.take_write().is_none());
    }

    #[test]
    fn a_device_knob_during_idle_mirrors_to_the_sink_without_writing_back() {
        let mut bridge = VolumeBridge::new(Some(volume(0.5, false)));
        let ticket = bridge.report_begin().expect("idle monitor");
        assert!(bridge.device_reported(volume(0.5, false), ticket).is_none());
        let ticket = bridge.report_begin().expect("idle monitor");
        let mirrored = bridge
            .device_reported(volume(0.7, false), ticket)
            .expect("new device level");
        assert!(same(&mirrored, &volume(0.7, false)));
        let ticket = bridge.report_begin().expect("idle monitor");
        assert!(bridge.device_reported(volume(0.7, false), ticket).is_none());
        assert!(
            bridge.take_write().is_none(),
            "device changes never write back"
        );
    }

    #[test]
    fn a_rounded_device_result_settles_the_sink_without_a_rewrite_loop() {
        let requested = volume(0.6, false);
        // pactl stores the device level as a whole number on a 65536 scale.
        let raw = (loudest_device_level(&requested) * 65536.0).round() / 65536.0;
        let taken = sink_volume_for(raw, false);
        let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
        assert!(bridge.sink_changed(requested));
        assert!(bridge.take_write().is_some());
        let settled = bridge
            .write_finished(Ok(taken.clone()))
            .expect("sink shows what the device took");
        assert!(same(&settled, &taken));
        bridge.settle_finished();
        let ticket = bridge.report_begin().expect("idle monitor");
        assert!(bridge.device_reported(taken.clone(), ticket).is_none());
        assert!(
            !bridge.sink_changed(taken),
            "the settled value is not written back to the device"
        );
    }

    #[test]
    fn a_coarse_device_result_shows_the_device_value_on_the_sink() {
        let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
        assert!(bridge.sink_changed(volume(0.6, false)));
        assert!(bridge.take_write().is_some());
        let taken = volume(0.5, false);
        let settled = bridge.write_finished(Ok(taken.clone())).expect("settle");
        assert!(same(&settled, &taken));
        bridge.settle_finished();
    }

    #[test]
    fn mute_follows_the_same_rule_as_level() {
        let starting = volume(0.5, false);
        let muted = volume(0.5, true);
        let mut bridge = VolumeBridge::new(Some(starting.clone()));
        let stale_ticket = bridge.report_begin().expect("idle monitor");
        assert!(bridge.sink_changed(muted.clone()));
        assert!(bridge.take_write().is_some());
        assert!(bridge
            .device_reported(starting.clone(), stale_ticket)
            .is_none());
        let settled = bridge.write_finished(Ok(muted.clone())).expect("settle");
        assert!(settled.mute);
        bridge.settle_finished();
        let ticket = bridge.report_begin().expect("idle monitor");
        assert!(bridge.device_reported(muted, ticket).is_none());
        let ticket = bridge.report_begin().expect("idle monitor");
        let mirrored = bridge
            .device_reported(starting, ticket)
            .expect("an outside unmute reaches the sink");
        assert!(!mirrored.mute);
    }

    #[test]
    fn an_outside_change_right_after_a_drag_mirrors_to_the_sink() {
        let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
        let before_drag = bridge.report_begin().expect("idle monitor");
        assert!(bridge.sink_changed(volume(0.6, false)));
        assert!(bridge.take_write().is_some());
        assert!(bridge.write_finished(Ok(volume(0.6, false))).is_some());
        bridge.settle_finished();
        assert!(
            bridge
                .device_reported(volume(0.3, false), before_drag)
                .is_none(),
            "a read from before the drag is stale"
        );
        let ticket = bridge.report_begin().expect("idle monitor");
        let mirrored = bridge
            .device_reported(volume(0.3, false), ticket)
            .expect("the outside change reaches the sink");
        assert!(same(&mirrored, &volume(0.3, false)));
        assert!(bridge.take_write().is_none());
    }

    #[test]
    fn a_failing_write_settles_the_sink_back_to_the_device_and_clears_busy() {
        let device = volume(0.5, false);
        let mut bridge = VolumeBridge::new(Some(device.clone()));
        assert!(bridge.sink_changed(volume(0.9, false)));
        assert!(bridge.take_write().is_some());
        let settled = bridge
            .write_finished(Err(()))
            .expect("sink returns to the device level");
        assert!(same(&settled, &device));
        bridge.settle_finished();
        let ticket = bridge.report_begin().expect("idle again after a failure");
        assert!(bridge.device_reported(device, ticket).is_none());
        assert!(
            bridge.take_write().is_none(),
            "a failed write is not retried"
        );
        assert!(bridge.sink_changed(volume(0.6, false)));
        assert!(bridge.take_write().is_some());
    }

    #[test]
    fn volume_functions_use_the_device_not_software_while_the_engine_relinks() {
        use crate::correction_commands::CorrectionControl;
        use nf_devices::{sample_output, DeviceBackend, DeviceMute, DeviceVolume, FakeBackend};

        let mut device = sample_output("dev-a", "Desk A");
        device.is_default_output = true;
        device.volume = Some(DeviceVolume {
            level: 0.4,
            writable: true,
            path: "usb".to_string(),
        });
        device.mute = Some(DeviceMute {
            muted: false,
            writable: true,
        });
        let backend = FakeBackend::with_devices(vec![device]);
        let software = Mutex::new(CorrectionControl::default());
        software.lock().unwrap().set_software_volume(0.9).unwrap();

        let now = crate::volume_control::current(&backend, &software, true);
        assert_eq!(now.path, "usb");
        assert_eq!(now.level, 0.4);
        assert!(!now.muted);

        let step = crate::volume_control::step(&backend, &software, 0.02, true).unwrap();
        assert_eq!(step.path, "usb");
        assert!((step.level - 0.42).abs() < 1e-5);
        assert_eq!(
            backend.get_volume("dev-a").unwrap().unwrap().level,
            step.level
        );
        assert_eq!(
            software.lock().unwrap().software_volume(),
            0.9,
            "nothing is saved to software volume"
        );

        let muted = crate::volume_control::toggle_mute(&backend, &software, true).unwrap();
        assert!(muted.muted);
        assert!(backend.get_mute("dev-a").unwrap().unwrap().muted);
        assert!(
            !software.lock().unwrap().software_muted(),
            "mute stays on the device"
        );
    }

    #[test]
    fn a_failing_write_with_a_newer_drag_keeps_that_drag_queued() {
        let mut bridge = VolumeBridge::new(Some(volume(0.5, false)));
        assert!(bridge.sink_changed(volume(0.9, false)));
        assert!(bridge.take_write().is_some());
        assert!(bridge.sink_changed(volume(0.6, false)));
        assert!(bridge.write_finished(Err(())).is_none());
        assert!(same(
            &bridge.take_write().expect("newest drag still runs"),
            &volume(0.6, false)
        ));
    }
}
