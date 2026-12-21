//! One volume control for the active output, shared by the keyboard volume
//! keys and the UI so every source agrees.
//!
//! Volume: the output's own level when the device reports it writable
//! (`hardware`, `virtualMain` or `usb`), otherwise Neutrafi's software volume.
//! Mute: the device mute when it is writable, otherwise the software mute.
//! A playing group always uses the software volume and mute. Every read of
//! the active output also tells the live chain which controls the device
//! owns (`CorrectionControl::set_hardware_controls`), so the chain never
//! applies a software level or mute on top of the device's own. Device
//! changes reach it through the tray refresh on `device://changed`.
//! Every change from any source is broadcast as `volume://changed`.

use crate::correction_commands::CorrectionControl;
use crate::{AppState, CommandError};
use nf_devices::{DeviceBackend, DeviceError, DeviceMute, DeviceVolume};
use serde::Serialize;
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager};

pub const VOLUME_EVENT: &str = "volume://changed";
/// The last state broadcast as `volume://changed`, so watcher refreshes do
/// not echo a change already sent.
static LAST: Mutex<Option<VolumeChange>> = Mutex::new(None);
/// One volume-key press: 2 %, finer than macOS's 1/16 at the user's request.
// Volume keys run only on macOS and Windows; the unit tests read these on Linux.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub const STEP: f32 = 0.02;
/// Option+Shift volume-key press: 1 %.
// Volume keys run only on macOS and Windows; the unit tests read this on Linux.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub const FINE_STEP: f32 = 0.01;

/// Refusal for a volume command when the output has no volume of its own and
/// software volume cannot reach it: nothing can change, so nothing is saved.
pub const NO_VOLUME_WHILE_ASIDE: &str = "This output has no volume control while Neutrafi is out of the audio path. Use the app's volume or your amplifier.";

/// Whether Neutrafi's engine or a playing group can apply the software level or mute.
pub(crate) fn volume_active_in(state: &AppState) -> bool {
    crate::live_tap_running(state) || crate::device_commands::running_group_id().is_some()
}

/// Whether Neutrafi's engine or a playing group can apply the software level or mute.
pub(crate) fn volume_active(app: &AppHandle) -> bool {
    volume_active_in(&app.state::<AppState>())
}

/// Payload of `volume://changed` and the volume commands.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeChange {
    /// `0.0..=1.0`.
    pub level: f32,
    pub muted: bool,
    /// `hardware`, `virtualMain`, `usb` or `software`.
    pub path: String,
    pub device_name: Option<String>,
    /// The active output, or null when a playing group owns the volume.
    pub device_id: Option<String>,
}

/// The active (default) output and its controls, read once per action.
#[derive(Default)]
struct Active {
    uid: Option<String>,
    name: Option<String>,
    volume: Option<DeviceVolume>,
    mute: Option<DeviceMute>,
}

impl Active {
    /// A backend error (no device, unsupported platform) falls back to software.
    fn read(backend: &dyn DeviceBackend) -> Self {
        // One device's own volume cannot set a whole group's level.
        if crate::device_commands::running_group_id().is_some() {
            return Self::default();
        }
        let Ok(Some(uid)) = backend.default_output_uid() else {
            return Self::default();
        };
        let name = backend
            .list_devices()
            .ok()
            .and_then(|devices| devices.into_iter().find(|device| device.uid == uid))
            .map(|device| device.name);
        Self {
            volume: backend.get_volume(&uid).ok().flatten(),
            mute: backend.get_mute(&uid).ok().flatten(),
            uid: Some(uid),
            name,
        }
    }

    fn hardware_volume(&self) -> Option<&DeviceVolume> {
        self.volume.as_ref().filter(|volume| volume.writable)
    }

    fn hardware_mute(&self) -> Option<&DeviceMute> {
        self.mute.as_ref().filter(|mute| mute.writable)
    }

    fn change(&self, software: &Mutex<CorrectionControl>) -> VolumeChange {
        let control = lock(software);
        control.set_hardware_controls(
            self.hardware_volume().is_some(),
            self.hardware_mute().is_some(),
        );
        let (level, path) = match self.hardware_volume() {
            Some(volume) => (volume.level, volume.path.clone()),
            None => (control.software_volume(), "software".to_string()),
        };
        VolumeChange {
            level: level.clamp(0.0, 1.0),
            muted: self
                .hardware_mute()
                .map_or_else(|| control.software_muted(), |mute| mute.muted),
            path,
            device_name: self.name.clone(),
            device_id: self.uid.clone(),
        }
    }
}

/// Whether a volume command must refuse: the output has no writable volume of
/// its own, and neither the live engine nor a playing group is processing audio.
pub(crate) fn refuses_volume_change(has_hardware_volume: bool, processing: bool) -> bool {
    !has_hardware_volume && !processing
}

/// Mute refuses only when neither the device mute nor an active software mute
/// can act.
pub(crate) fn refuses_mute_change(has_hardware_mute: bool, processing: bool) -> bool {
    !has_hardware_mute && !processing
}

/// Refuse before any write, so a refused key press changes neither the device
/// nor the saved software level.
fn refuse_volume(active: &Active, processing: bool) -> Result<(), DeviceError> {
    if refuses_volume_change(active.hardware_volume().is_some(), processing) {
        return Err(DeviceError::Unsupported(NO_VOLUME_WHILE_ASIDE.to_string()));
    }
    Ok(())
}

fn refuse_mute(active: &Active, processing: bool) -> Result<(), DeviceError> {
    if refuses_mute_change(active.hardware_mute().is_some(), processing) {
        return Err(DeviceError::Unsupported(NO_VOLUME_WHILE_ASIDE.to_string()));
    }
    Ok(())
}

fn lock(software: &Mutex<CorrectionControl>) -> MutexGuard<'_, CorrectionControl> {
    software
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Next level one step up or down on a grid of `|delta|`. An off-grid level
/// first snaps to the neighbouring grid point in the step direction.
pub fn step_level(level: f32, delta: f32) -> f32 {
    let grid = delta.abs();
    if !level.is_finite() || !grid.is_finite() || grid == 0.0 {
        return level.clamp(0.0, 1.0);
    }
    let position = level.clamp(0.0, 1.0) / grid;
    // Tolerance so 0.5 / (1/16) counts as exactly on the grid.
    let next = if delta > 0.0 {
        (position + 1e-3).floor() + 1.0
    } else {
        (position - 1e-3).ceil() - 1.0
    };
    (next * grid).clamp(0.0, 1.0)
}

/// Step from `level` on the `delta` grid through `set`, which returns the level
/// the device took. Coarse hardware can round a small step back to where it
/// was, so keep stepping (at most 4 more grid points) until the level moves.
fn step_through<E>(
    level: f32,
    delta: f32,
    mut set: impl FnMut(f32) -> Result<f32, E>,
) -> Result<f32, E> {
    let mut target = step_level(level, delta);
    let mut taken = set(target)?;
    for _ in 0..4 {
        if (taken - level).abs() > 1e-4 || target <= 0.0 || target >= 1.0 {
            break;
        }
        target = step_level(target, delta);
        taken = set(target)?;
    }
    Ok(taken)
}

/// Current state of the active output.
pub fn current(backend: &dyn DeviceBackend, software: &Mutex<CorrectionControl>) -> VolumeChange {
    Active::read(backend).change(software)
}

/// Step the active output by `delta` (`±STEP` or `±FINE_STEP`). Like macOS, a
/// volume step also unmutes.
pub fn step(
    backend: &dyn DeviceBackend,
    software: &Mutex<CorrectionControl>,
    delta: f32,
    processing: bool,
) -> Result<VolumeChange, DeviceError> {
    let mut active = Active::read(backend);
    refuse_volume(&active, processing)?;
    match (&active.uid, active.hardware_mute()) {
        (Some(uid), Some(mute)) if mute.muted => active.mute = Some(backend.set_mute(uid, false)?),
        (_, Some(_)) => {}
        (_, None) => lock(software).set_software_muted(false),
    }
    match (&active.uid, active.hardware_volume()) {
        (Some(uid), Some(volume)) => {
            let mut applied = None;
            step_through(volume.level, delta, |target| {
                let taken = backend.set_volume(uid, target)?;
                let level = taken.level;
                applied = Some(taken);
                Ok(level)
            })?;
            active.volume = applied;
        }
        _ => {
            let control = lock(software);
            let next = step_level(control.software_volume(), delta);
            control
                .set_software_volume(next)
                .map_err(DeviceError::Invalid)?;
        }
    }
    Ok(active.change(software))
}

/// Toggle the active output's mute.
pub fn toggle_mute(
    backend: &dyn DeviceBackend,
    software: &Mutex<CorrectionControl>,
    processing: bool,
) -> Result<VolumeChange, DeviceError> {
    let mut active = Active::read(backend);
    refuse_mute(&active, processing)?;
    match (&active.uid, active.hardware_mute()) {
        (Some(uid), Some(mute)) => active.mute = Some(backend.set_mute(uid, !mute.muted)?),
        _ => {
            let control = lock(software);
            control.set_software_muted(!control.software_muted());
        }
    }
    Ok(active.change(software))
}

/// Set the active output's level, as a slider does. Unlike a key step it never
/// unmutes: the phone remote keeps volume and mute independent.
pub fn set_level(
    backend: &dyn DeviceBackend,
    software: &Mutex<CorrectionControl>,
    level: f32,
    processing: bool,
) -> Result<VolumeChange, DeviceError> {
    let mut active = Active::read(backend);
    refuse_volume(&active, processing)?;
    match (&active.uid, active.hardware_volume()) {
        (Some(uid), Some(_)) => active.volume = Some(backend.set_volume(uid, level)?),
        _ => lock(software)
            .set_software_volume(level)
            .map_err(DeviceError::Invalid)?,
    }
    Ok(active.change(software))
}

/// Set the active output's mute: the device mute when writable, otherwise the
/// software mute.
pub fn set_muted(
    backend: &dyn DeviceBackend,
    software: &Mutex<CorrectionControl>,
    muted: bool,
    processing: bool,
) -> Result<VolumeChange, DeviceError> {
    let mut active = Active::read(backend);
    refuse_mute(&active, processing)?;
    match (&active.uid, active.hardware_mute()) {
        (Some(uid), Some(_)) => active.mute = Some(backend.set_mute(uid, muted)?),
        _ => lock(software).set_software_muted(muted),
    }
    Ok(active.change(software))
}

/// Broadcast the active output's state. `pending` overrides the level of one
/// device whose write is still queued in the coalescer.
pub fn emit_current(app: &AppHandle, pending: Option<(&str, f32)>) {
    let state = app.state::<AppState>();
    let backend = crate::device_commands::service().backend();
    let mut change = current(backend, &state.correction);
    if let Some((uid, level)) = pending {
        let active = backend.default_output_uid().ok().flatten();
        if active.as_deref() == Some(uid) && change.path != "software" {
            change.level = level;
        }
    }
    emit(app, &change);
}

/// Whether `next` differs from the last state broadcast.
fn state_changed(last: Option<&VolumeChange>, next: &VolumeChange) -> bool {
    last != Some(next)
}

/// Remember a state sent as `volume://changed`.
pub(crate) fn remember_broadcast(change: &VolumeChange) {
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *last = Some(change.clone());
}

/// Broadcast the active output's state when it differs from the last one sent.
/// The watcher calls this, so an event caused by a knob drag does not echo.
pub(crate) fn emit_current_from_watcher(app: &AppHandle) {
    let state = app.state::<AppState>();
    let backend = crate::device_commands::service().backend();
    let change = current(backend, &state.correction);
    let changed = {
        let last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state_changed(last.as_ref(), &change)
    };
    if changed {
        emit(app, &change);
    }
}

fn emit(app: &AppHandle, change: &VolumeChange) {
    remember_broadcast(change);
    // A user unmuting the active output forgets a Neutrafi silence mute.
    if !change.muted && change.path != "software" {
        let backend = crate::device_commands::service().backend();
        if let Ok(Some(uid)) = backend.default_output_uid() {
            crate::output_fallback::note_user_unmute(&uid);
        }
    }
    // Night follows the volume the listener hears. `try_lock` because a caller
    // may still hold the correction lock; the next change catches up.
    if let Ok(mut control) = app.state::<AppState>().correction.try_lock() {
        control.set_night_volume(change.level);
    }
    if let Err(error) = app.emit(VOLUME_EVENT, change) {
        tracing::warn!("volume event emit failed: {error}");
    }
    // Connected phones mirror changes made on the Mac (keys, tray, windows).
    crate::remote_commands::publish_state();
}

fn finish_change(app: &AppHandle, change: VolumeChange) -> Result<VolumeChange, CommandError> {
    if change.path == "software" {
        crate::device_commands::save_software_volume(app, change.level)?;
    }
    emit(app, &change);
    Ok(change)
}

/// Step, persist a software level, broadcast. Blocking.
pub fn apply_step(app: &AppHandle, delta: f32) -> Result<VolumeChange, CommandError> {
    let state = app.state::<AppState>();
    let change = step(
        crate::device_commands::service().backend(),
        &state.correction,
        delta,
        volume_active_in(&state),
    )?;
    finish_change(app, change)
}

/// Set the active output's level (`0.0..=1.0`), persist a software level,
/// broadcast. Blocking.
pub fn apply_set_level(app: &AppHandle, level: f32) -> Result<VolumeChange, CommandError> {
    if !level.is_finite() || !(0.0..=1.0).contains(&level) {
        return Err(CommandError::new(
            "volume.invalid",
            "Volume must be between 0 and 100 percent.",
        ));
    }
    let state = app.state::<AppState>();
    let change = set_level(
        crate::device_commands::service().backend(),
        &state.correction,
        level,
        volume_active_in(&state),
    )?;
    finish_change(app, change)
}

/// Toggle mute, broadcast. Blocking.
pub fn apply_toggle_mute(app: &AppHandle) -> Result<VolumeChange, CommandError> {
    let state = app.state::<AppState>();
    let change = toggle_mute(
        crate::device_commands::service().backend(),
        &state.correction,
        volume_active_in(&state),
    )?;
    finish_change(app, change)
}

/// Set mute on or off, broadcast. Blocking.
pub fn apply_set_muted(app: &AppHandle, muted: bool) -> Result<VolumeChange, CommandError> {
    let state = app.state::<AppState>();
    let change = set_muted(
        crate::device_commands::service().backend(),
        &state.correction,
        muted,
        volume_active_in(&state),
    )?;
    finish_change(app, change)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::internal(format!("volume worker failed: {error}")))?
}

#[tauri::command]
pub async fn volume_get(app: AppHandle) -> Result<VolumeChange, CommandError> {
    blocking(move || {
        let state = app.state::<AppState>();
        Ok(current(
            crate::device_commands::service().backend(),
            &state.correction,
        ))
    })
    .await
}

/// Step the active output, the same as a volume key. `delta` is `-1.0..=1.0`.
#[tauri::command]
pub async fn volume_step(app: AppHandle, delta: f32) -> Result<VolumeChange, CommandError> {
    if !delta.is_finite() || delta.abs() > 1.0 || delta == 0.0 {
        return Err(CommandError::new(
            "volume.invalid",
            "Volume step must be a non-zero value between -1 and 1.",
        ));
    }
    blocking(move || apply_step(&app, delta)).await
}

#[tauri::command]
pub async fn volume_set(app: AppHandle, level: f32) -> Result<VolumeChange, CommandError> {
    blocking(move || apply_set_level(&app, level)).await
}

#[tauri::command]
pub async fn volume_toggle_mute(app: AppHandle) -> Result<VolumeChange, CommandError> {
    blocking(move || apply_toggle_mute(&app)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_devices::{sample_output, FakeBackend};

    fn output(volume: Option<DeviceVolume>, mute: Option<DeviceMute>) -> FakeBackend {
        let mut device = sample_output("out", "Desk Speakers");
        device.is_default_output = true;
        device.volume = volume;
        device.mute = mute;
        FakeBackend::with_devices(vec![device])
    }

    fn hardware(level: f32) -> Option<DeviceVolume> {
        Some(DeviceVolume {
            level,
            writable: true,
            path: "usb".to_string(),
        })
    }

    fn mute(muted: bool, writable: bool) -> Option<DeviceMute> {
        Some(DeviceMute { muted, writable })
    }

    fn software(level: f32) -> Mutex<CorrectionControl> {
        let control = CorrectionControl::default();
        control.set_software_volume(level).unwrap();
        Mutex::new(control)
    }

    fn close(actual: f32, expected: f32) -> bool {
        (actual - expected).abs() < 1e-5
    }

    #[test]
    fn step_level_moves_on_the_grid_and_clamps() {
        let grid = 1.0 / 16.0;
        assert_eq!(step_level(0.5, grid), 0.5625);
        assert_eq!(step_level(0.5, -grid), 0.4375);
        // Off-grid levels snap to the next grid point in the step direction.
        assert_eq!(step_level(0.53, grid), 0.5625);
        assert_eq!(step_level(0.53, -grid), 0.5);
        assert_eq!(step_level(1.0, grid), 1.0);
        assert_eq!(step_level(0.98, grid), 1.0);
        assert_eq!(step_level(0.0, -grid), 0.0);
    }

    #[test]
    fn key_steps_are_two_percent_and_one_percent_fine() {
        assert!(close(step_level(0.5, STEP), 0.52));
        assert!(close(step_level(0.5, -STEP), 0.48));
        assert!(close(step_level(0.53, STEP), 0.54));
        assert!(close(step_level(0.53, -STEP), 0.52));
        assert!(close(step_level(0.99, STEP), 1.0));
        assert!(close(step_level(0.5, FINE_STEP), 0.51));
        assert!(close(step_level(0.5, -FINE_STEP), 0.49));
    }

    #[test]
    fn step_through_skips_grid_points_coarse_hardware_rounds_away() {
        // A device with 1/16 hardware steps rounds 0.52 back to 0.5.
        let coarse = |target: f32| Ok::<f32, ()>((target * 16.0).round() / 16.0);
        assert_eq!(step_through(0.5, STEP, coarse), Ok(0.5625));
        assert_eq!(step_through(0.5, -STEP, coarse), Ok(0.4375));
        // A device that ignores writes stops after a few tries.
        let mut writes = 0;
        let stuck = step_through(0.5, STEP, |_| {
            writes += 1;
            Ok::<f32, ()>(0.5)
        });
        assert_eq!((stuck, writes), (Ok(0.5), 5));
        // A fine device takes the first step.
        assert!(close(step_through(0.5, STEP, Ok::<f32, ()>).unwrap(), 0.52));
    }

    #[test]
    fn writable_device_volume_takes_the_hardware_path() {
        let backend = output(hardware(0.5), None);
        let sw = software(0.25);
        let change = step(&backend, &sw, STEP, false).unwrap();
        assert!(close(change.level, 0.52));
        assert_eq!(change.path, "usb");
        assert_eq!(change.device_name.as_deref(), Some("Desk Speakers"));
        assert!(close(
            backend.get_volume("out").unwrap().unwrap().level,
            0.52
        ));
        assert_eq!(lock(&sw).software_volume(), 0.25);
    }

    #[test]
    fn read_only_or_missing_volume_takes_the_software_path() {
        let read_only = Some(DeviceVolume {
            level: 0.9,
            writable: false,
            path: "hardware".to_string(),
        });
        for volume in [read_only, None] {
            let backend = output(volume, None);
            let sw = software(0.5);
            let change = step(&backend, &sw, -FINE_STEP, true).unwrap();
            assert_eq!(change.path, "software");
            assert!(close(change.level, 0.49));
            assert!(close(lock(&sw).software_volume(), 0.49));
        }
    }

    #[test]
    fn no_output_at_all_still_steps_software() {
        let backend = FakeBackend::default();
        let sw = software(1.0);
        let change = step(&backend, &sw, -STEP, true).unwrap();
        assert_eq!(change.path, "software");
        assert!(close(change.level, 0.98));
        assert_eq!(change.device_name, None);
    }

    #[test]
    fn mute_uses_the_device_when_writable_else_software() {
        let backend = output(hardware(0.5), mute(false, true));
        let sw = software(1.0);
        assert!(toggle_mute(&backend, &sw, false).unwrap().muted);
        assert!(backend.get_mute("out").unwrap().unwrap().muted);
        assert!(!lock(&sw).software_muted());
        assert!(!toggle_mute(&backend, &sw, false).unwrap().muted);

        let backend = output(hardware(0.5), mute(false, false));
        assert!(toggle_mute(&backend, &sw, true).unwrap().muted);
        assert!(lock(&sw).software_muted());
        assert!(!backend.get_mute("out").unwrap().unwrap().muted);
    }

    #[test]
    fn a_volume_step_unmutes() {
        let backend = output(hardware(0.5), mute(true, true));
        let sw = software(1.0);
        let change = step(&backend, &sw, STEP, false).unwrap();
        assert!(!change.muted);
        assert!(!backend.get_mute("out").unwrap().unwrap().muted);

        let backend = output(None, None);
        lock(&sw).set_software_muted(true);
        assert!(!step(&backend, &sw, -STEP, true).unwrap().muted);
    }

    #[test]
    fn set_level_uses_the_device_when_writable_and_never_unmutes() {
        let backend = output(hardware(0.5), mute(true, true));
        let sw = software(0.25);
        let change = set_level(&backend, &sw, 0.725, false).unwrap();
        assert_eq!(change.path, "usb");
        assert_eq!(change.level, 0.725);
        assert!(change.muted, "a set level leaves mute alone");
        assert_eq!(backend.get_volume("out").unwrap().unwrap().level, 0.725);
        assert_eq!(lock(&sw).software_volume(), 0.25);

        let backend = output(None, None);
        let change = set_level(&backend, &sw, 0.4, true).unwrap();
        assert_eq!(change.path, "software");
        assert_eq!(lock(&sw).software_volume(), 0.4);
        assert!(set_level(&backend, &sw, 1.5, true).is_err());
        assert_eq!(lock(&sw).software_volume(), 0.4);
    }

    #[test]
    fn set_muted_uses_the_device_when_writable_else_software() {
        let backend = output(hardware(0.5), mute(false, true));
        let sw = software(1.0);
        assert!(set_muted(&backend, &sw, true, false).unwrap().muted);
        assert!(backend.get_mute("out").unwrap().unwrap().muted);
        assert!(!lock(&sw).software_muted());
        // Setting the same value is not a toggle.
        assert!(set_muted(&backend, &sw, true, false).unwrap().muted);

        let backend = output(hardware(0.5), mute(false, false));
        assert!(set_muted(&backend, &sw, true, true).unwrap().muted);
        assert!(lock(&sw).software_muted());
        assert!(!backend.get_mute("out").unwrap().unwrap().muted);
        assert!(!set_muted(&backend, &sw, false, true).unwrap().muted);
    }

    #[test]
    fn a_volume_change_names_the_active_output_and_a_group_has_none() {
        let backend = output(hardware(0.5), None);
        let sw = software(1.0);
        let change = current(&backend, &sw);
        assert_eq!(change.device_id.as_deref(), Some("out"));
        assert_eq!(change.device_name.as_deref(), Some("Desk Speakers"));
        let group = current(&FakeBackend::default(), &sw);
        assert_eq!(group.device_id, None);
    }

    #[test]
    fn refusal_table_covers_hardware_engine_aside_and_group() {
        // (has volume, has mute, engine on, group playing, stepped aside)
        // Stepping aside stops the engine, so it behaves like engine off.
        let cases = [
            (true, true, false, false, false),
            (true, true, false, false, true),
            (true, true, true, false, false),
            (false, false, true, false, false),
            (false, false, false, false, false),
            (false, false, false, false, true),
            (false, false, true, true, false),
            (false, false, false, true, false),
            (false, false, false, true, true),
            (false, true, false, false, false),
            (false, true, false, false, true),
            (false, true, false, true, false),
            (true, false, false, false, false),
            (true, false, false, false, true),
        ];
        for (has_volume, has_mute, engine, group, aside) in cases {
            let processing = engine || group;
            let want_volume_refuse = !has_volume && !processing;
            let want_mute_refuse = !has_mute && !processing;
            let label = format!(
                "volume {has_volume} mute {has_mute} engine {engine} group {group} aside {aside}"
            );
            assert_eq!(
                refuses_volume_change(has_volume, processing),
                want_volume_refuse,
                "{label}"
            );
            assert_eq!(
                refuses_mute_change(has_mute, processing),
                want_mute_refuse,
                "{label}"
            );
            let fresh = || {
                let volume = if has_volume { hardware(0.5) } else { None };
                let mute = if has_mute { mute(false, true) } else { None };
                output(volume, mute)
            };
            for operation in 0..2 {
                let backend = fresh();
                let sw = software(0.5);
                let result = if operation == 0 {
                    step(&backend, &sw, STEP, processing)
                } else {
                    set_level(&backend, &sw, 0.4, processing)
                };
                assert_eq!(
                    result.is_err(),
                    want_volume_refuse,
                    "{label} op {operation}"
                );
                if want_volume_refuse {
                    assert_eq!(
                        result.unwrap_err().to_string(),
                        NO_VOLUME_WHILE_ASIDE,
                        "{label}"
                    );
                    assert!(close(lock(&sw).software_volume(), 0.5), "{label}");
                    assert_eq!(
                        backend
                            .get_volume("out")
                            .unwrap()
                            .map(|volume| volume.level),
                        has_volume.then_some(0.5),
                        "{label}"
                    );
                }
            }
            for operation in 0..2 {
                let backend = fresh();
                let sw = software(0.5);
                let result = if operation == 0 {
                    toggle_mute(&backend, &sw, processing)
                } else {
                    set_muted(&backend, &sw, true, processing)
                };
                assert_eq!(result.is_err(), want_mute_refuse, "{label} op {operation}");
                if want_mute_refuse {
                    assert_eq!(
                        result.unwrap_err().to_string(),
                        NO_VOLUME_WHILE_ASIDE,
                        "{label}"
                    );
                    assert!(!lock(&sw).software_muted(), "{label}");
                    assert!(
                        !backend.get_mute("out").unwrap().is_some_and(|m| m.muted),
                        "{label}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_device_mute_works_without_a_volume_control_when_off() {
        let backend = output(None, mute(false, true));
        let sw = software(0.5);
        assert!(toggle_mute(&backend, &sw, false).unwrap().muted);
        assert!(backend.get_mute("out").unwrap().unwrap().muted);
        assert!(step(&backend, &sw, STEP, false).is_err());
        assert!(set_level(&backend, &sw, 0.4, false).is_err());
        assert!(!lock(&sw).software_muted());
        assert!(close(lock(&sw).software_volume(), 0.5));
    }

    #[test]
    fn a_refused_key_press_changes_neither_device_nor_saved_level() {
        let sw = software(0.5);
        let backend = output(None, None);
        assert!(step(&backend, &sw, STEP, false).is_err());
        assert!(set_level(&backend, &sw, 0.4, false).is_err());
        assert!(toggle_mute(&backend, &sw, false).is_err());
        assert!(!lock(&sw).software_muted());
        assert!(close(lock(&sw).software_volume(), 0.5));
    }

    #[test]
    fn refusal_text_names_the_app_and_the_amplifier() {
        assert!(NO_VOLUME_WHILE_ASIDE.contains("out of the audio path"));
        assert!(NO_VOLUME_WHILE_ASIDE.ends_with("Use the app's volume or your amplifier."));
    }

    #[test]
    fn watcher_emit_skips_a_state_equal_to_the_last_broadcast() {
        let base = VolumeChange {
            level: 0.5,
            muted: false,
            path: "usb".to_string(),
            device_name: Some("Desk Speakers".to_string()),
            device_id: Some("out".to_string()),
        };
        assert!(state_changed(None, &base));
        assert!(!state_changed(Some(&base), &base.clone()));
        let changes = [
            VolumeChange {
                level: 0.52,
                ..base.clone()
            },
            VolumeChange {
                muted: true,
                ..base.clone()
            },
            VolumeChange {
                path: "hardware".to_string(),
                ..base.clone()
            },
            VolumeChange {
                device_name: Some("Built-in Output".to_string()),
                ..base.clone()
            },
            VolumeChange {
                device_id: None,
                ..base.clone()
            },
        ];
        for next in changes {
            assert!(state_changed(Some(&base), &next), "{next:?}");
        }
    }

    #[test]
    fn reads_tell_the_chain_which_controls_the_device_owns() {
        let sw = software(0.55);
        current(&output(hardware(0.94), mute(false, true)), &sw);
        assert_eq!(lock(&sw).hardware_controls(), (true, true));

        current(&output(hardware(0.94), None), &sw);
        assert_eq!(lock(&sw).hardware_controls(), (true, false));

        current(&output(None, None), &sw);
        assert_eq!(lock(&sw).hardware_controls(), (false, false));
        // The saved software level itself is never touched.
        assert!(close(lock(&sw).software_volume(), 0.55));
    }
}
