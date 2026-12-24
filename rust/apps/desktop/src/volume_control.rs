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
/// The knob shows the same words (`SOFTWARE_INACTIVE_REASON`).
pub const NO_VOLUME_WHILE_ASIDE: &str = "This output has no volume control while Neutrafi is out of the audio path. Use the app's volume or your amplifier.";
/// The same refusal for mute.
pub const NO_MUTE_WHILE_ASIDE: &str = "This output has no mute control while Neutrafi is out of the audio path. Mute the app or your amplifier.";

/// Whether Neutrafi's engine or a playing group can apply the software level or
/// mute. Out of the audio path it can too: the change brings it back.
pub(crate) fn volume_active_in(state: &AppState) -> bool {
    crate::live_tap_running(state) || crate::bit_perfect::comes_back()
}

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
    /// Whether a level change can be heard: the output has its own volume, or
    /// Neutrafi processes audio.
    pub adjustable: bool,
    /// Whether mute can act: the output has its own mute, or Neutrafi
    /// processes audio. For the tray's Mute item only.
    #[serde(skip)]
    pub mutable: bool,
    /// The output never said its level, and `level` is not one it holds.
    #[serde(skip)]
    pub level_unknown: bool,
}

impl VolumeChange {
    /// The volume the listener hears, for Night. Full when nobody knows it:
    /// Night adds nothing then, and at a guessed 0 it would add everything.
    pub(crate) fn listening(&self) -> f32 {
        if self.level_unknown {
            1.0
        } else {
            self.level
        }
    }
}

/// The active (default) output and its controls, read once per action.
#[derive(Default)]
struct Active {
    uid: Option<String>,
    name: Option<String>,
    volume: Option<DeviceVolume>,
    /// `volume` holds a level the device never confirmed.
    level_unknown: bool,
    mute: Option<DeviceMute>,
    /// The live engine or a playing group applies the software level and mute.
    processing: bool,
}

impl Active {
    /// A backend error (no device, unsupported platform) falls back to software.
    fn read(backend: &dyn DeviceBackend, processing: bool) -> Self {
        let software = Self {
            processing,
            ..Self::default()
        };
        // One device's own volume cannot set a whole group's level.
        if crate::device_commands::running_group_id().is_some() {
            return software;
        }
        let Ok(Some(uid)) = backend.default_output_uid() else {
            return software;
        };
        let name = backend
            .list_devices()
            .ok()
            .and_then(|devices| devices.into_iter().find(|device| device.uid == uid))
            .map(|device| device.name);
        let volume = backend.get_volume(&uid).ok().flatten();
        Self {
            level_unknown: volume
                .as_ref()
                .is_some_and(|volume| !backend.volume_known(&uid, volume)),
            volume,
            mute: backend.get_mute(&uid).ok().flatten(),
            uid: Some(uid),
            name,
            processing,
        }
    }

    fn set_volume(&mut self, taken: Option<DeviceVolume>) {
        self.volume = taken;
        self.level_unknown = false;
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
                // A software mute is silent only while something applies it.
                .map_or_else(
                    || self.processing && control.software_muted(),
                    |mute| mute.muted,
                ),
            path,
            device_name: self.name.clone(),
            device_id: self.uid.clone(),
            adjustable: !refuses_volume_change(self.hardware_volume().is_some(), self.processing),
            mutable: !refuses_mute_change(self.hardware_mute().is_some(), self.processing),
            level_unknown: self.level_unknown && self.hardware_volume().is_some(),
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
fn refuse_volume(active: &Active) -> Result<(), DeviceError> {
    if refuses_volume_change(active.hardware_volume().is_some(), active.processing) {
        return Err(DeviceError::Unsupported(NO_VOLUME_WHILE_ASIDE.to_string()));
    }
    Ok(())
}

fn refuse_mute(active: &Active) -> Result<(), DeviceError> {
    if refuses_mute_change(active.hardware_mute().is_some(), active.processing) {
        return Err(DeviceError::Unsupported(NO_MUTE_WHILE_ASIDE.to_string()));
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
pub fn current(
    backend: &dyn DeviceBackend,
    software: &Mutex<CorrectionControl>,
    processing: bool,
) -> VolumeChange {
    Active::read(backend, processing).change(software)
}

/// `current` for the running app.
pub fn current_in(state: &AppState) -> VolumeChange {
    current(
        crate::device_commands::service().backend(),
        &state.correction,
        volume_active_in(state),
    )
}

/// Step the active output by `delta` (`±STEP` or `±FINE_STEP`). Like macOS, a
/// volume step also unmutes.
pub fn step(
    backend: &dyn DeviceBackend,
    software: &Mutex<CorrectionControl>,
    delta: f32,
    processing: bool,
) -> Result<VolumeChange, DeviceError> {
    let mut active = Active::read(backend, processing);
    refuse_volume(&active)?;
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
            active.set_volume(applied);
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
    let mut active = Active::read(backend, processing);
    refuse_mute(&active)?;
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
/// unmutes: the phone remote keeps volume and mute independent. A level made
/// for `output` changes nothing once another output is active: a drag of the
/// knob can outlast a switch.
pub fn set_level(
    backend: &dyn DeviceBackend,
    software: &Mutex<CorrectionControl>,
    level: f32,
    output: Option<&str>,
    processing: bool,
) -> Result<VolumeChange, DeviceError> {
    let mut active = Active::read(backend, processing);
    if output.is_some() && output != active.uid.as_deref() {
        return Ok(active.change(software));
    }
    refuse_volume(&active)?;
    match (&active.uid, active.hardware_volume()) {
        (Some(uid), Some(_)) => active.set_volume(Some(backend.set_volume(uid, level)?)),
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
    let mut active = Active::read(backend, processing);
    refuse_mute(&active)?;
    match (&active.uid, active.hardware_mute()) {
        (Some(uid), Some(_)) => active.mute = Some(backend.set_mute(uid, muted)?),
        _ => lock(software).set_software_muted(muted),
    }
    Ok(active.change(software))
}

/// Broadcast the active output's state. `pending` overrides the level of one
/// device whose write is still queued in the coalescer.
pub fn emit_current(app: &AppHandle, pending: Option<(&str, f32)>) {
    let mut change = current_in(&app.state::<AppState>());
    if let Some((uid, level)) = pending {
        if change.device_id.as_deref() == Some(uid) && change.path != "software" {
            change.level = level;
            change.level_unknown = false;
        }
    }
    emit(app, &change);
}

/// Remember a state sent as `volume://changed`.
pub(crate) fn remember_broadcast(change: &VolumeChange) {
    *LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(change.clone());
}

fn already_broadcast(change: &VolumeChange) -> bool {
    LAST.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        == Some(change)
}

/// Broadcast the active output's state when it differs from the last one sent.
/// The watcher calls this, so an event caused by a knob drag does not echo.
pub(crate) fn emit_current_from_watcher(app: &AppHandle) {
    let state = app.state::<AppState>();
    broadcast_until_settled(
        || current_in(&state),
        already_broadcast,
        |change| emit(app, change),
    );
}

/// Read, send if new, and read again: a write between the read and the send
/// must not leave an older level as the last one broadcast.
fn broadcast_until_settled(
    read: impl Fn() -> VolumeChange,
    known: impl Fn(&VolumeChange) -> bool,
    mut send: impl FnMut(&VolumeChange),
) {
    loop {
        let change = read();
        if known(&change) {
            return;
        }
        send(&change);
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
    let night = app
        .state::<AppState>()
        .correction
        .try_lock()
        .ok()
        .and_then(|mut control| {
            control
                .set_night_volume(change.listening())
                .then(|| control.snapshot())
        });
    if let Some(snapshot) = night {
        crate::correction_commands::emit_correction(app, &snapshot);
    }
    if let Err(error) = app.emit(VOLUME_EVENT, change) {
        tracing::warn!("volume event emit failed: {error}");
    }
    crate::bit_perfect::volume_changed(app);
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

/// One change at a time. A step reads the level before it writes, so two quick
/// key presses would both start from the same level and count as one; and the
/// last change must also be the last one saved and broadcast.
fn in_turn<T>(change: impl FnOnce() -> T) -> T {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    change()
}

/// Step, persist a software level, broadcast. Blocking.
pub fn apply_step(app: &AppHandle, delta: f32) -> Result<VolumeChange, CommandError> {
    let state = app.state::<AppState>();
    in_turn(|| {
        let change = step(
            crate::device_commands::service().backend(),
            &state.correction,
            delta,
            volume_active_in(&state),
        )?;
        finish_change(app, change)
    })
}

/// Whether the output has a volume of its own, or its own `mute`, which the
/// volume keys of the system change. A playing group has neither. Blocking.
pub(crate) fn output_has_its_own(app: &AppHandle, mute: bool) -> bool {
    let active = Active::read(
        crate::device_commands::service().backend(),
        volume_active(app),
    );
    if mute {
        active.hardware_mute().is_some()
    } else {
        active.hardware_volume().is_some()
    }
}

/// Set the active output's level (`0.0..=1.0`), persist a software level,
/// broadcast. `output` as in `set_level`. Blocking.
pub fn apply_set_level(
    app: &AppHandle,
    level: f32,
    output: Option<&str>,
) -> Result<VolumeChange, CommandError> {
    if !level.is_finite() || !(0.0..=1.0).contains(&level) {
        return Err(CommandError::new(
            "volume.invalid",
            "Volume must be between 0 and 100 percent.",
        ));
    }
    let state = app.state::<AppState>();
    in_turn(|| {
        let change = set_level(
            crate::device_commands::service().backend(),
            &state.correction,
            level,
            output,
            volume_active_in(&state),
        )?;
        finish_change(app, change)
    })
}

/// Toggle mute, broadcast. Blocking.
pub fn apply_toggle_mute(app: &AppHandle) -> Result<VolumeChange, CommandError> {
    let state = app.state::<AppState>();
    in_turn(|| {
        let change = toggle_mute(
            crate::device_commands::service().backend(),
            &state.correction,
            volume_active_in(&state),
        )?;
        finish_change(app, change)
    })
}

/// Set mute on or off, broadcast. Blocking.
pub fn apply_set_muted(app: &AppHandle, muted: bool) -> Result<VolumeChange, CommandError> {
    let state = app.state::<AppState>();
    in_turn(|| {
        let change = set_muted(
            crate::device_commands::service().backend(),
            &state.correction,
            muted,
            volume_active_in(&state),
        )?;
        finish_change(app, change)
    })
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
    blocking(move || Ok(current_in(&app.state::<AppState>()))).await
}

#[tauri::command]
pub async fn volume_set(
    app: AppHandle,
    level: f32,
    device_id: Option<String>,
) -> Result<VolumeChange, CommandError> {
    blocking(move || apply_set_level(&app, level, device_id.as_deref())).await
}

#[tauri::command]
pub async fn volume_toggle_mute(app: AppHandle) -> Result<VolumeChange, CommandError> {
    blocking(move || apply_toggle_mute(&app)).await
}

#[cfg(test)]
#[path = "volume_control/tests.rs"]
mod tests;
