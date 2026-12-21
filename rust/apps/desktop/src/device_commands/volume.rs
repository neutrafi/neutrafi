//! Software and device volume commands and the device watcher.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Software volume state for the master knob. `active` is true while the live
/// tap or a group runs: the level reaches the output only then.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftwareVolumeState {
    level: f32,
    active: bool,
}

fn software_volume_state(state: &AppState) -> Result<SoftwareVolumeState, CommandError> {
    let level = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?
        .software_volume();
    Ok(SoftwareVolumeState {
        level,
        active: crate::live_tap_running(state) || running_group_id().is_some(),
    })
}

/// Load the saved software volume into the live stage at launch. An unreadable
/// settings file leaves unity, the same as a fresh install.
pub(crate) fn restore_software_volume(app: &AppHandle, state: &AppState) {
    let Ok(path) = device_settings_path(app) else {
        return;
    };
    let Ok(settings) = DeviceSettings::load(&path) else {
        return;
    };
    if let Ok(control) = state.correction.lock() {
        let _ = control.set_software_volume(settings.software_volume);
    }
}

#[tauri::command]
pub fn software_volume_get(
    state: State<'_, AppState>,
) -> Result<SoftwareVolumeState, CommandError> {
    software_volume_state(&state)
}

/// Set the software volume used when the output has no hardware volume.
/// The level applies to the live tap at once and is saved for the next launch.
#[tauri::command]
pub async fn software_volume_set(
    app: AppHandle,
    state: State<'_, AppState>,
    level: f32,
) -> Result<SoftwareVolumeState, CommandError> {
    state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?
        .set_software_volume(level)
        .map_err(|message| CommandError::new("software_volume.invalid", message))?;
    let worker_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        save_software_volume(&worker_app, level)?;
        crate::volume_control::emit_current(&worker_app, None);
        Ok::<(), CommandError>(())
    })
    .await
    .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))??;
    software_volume_state(&state)
}

/// Save the software volume for the next launch. Blocking.
pub(crate) fn save_software_volume(app: &AppHandle, level: f32) -> Result<(), CommandError> {
    let path = device_settings_path(app)?;
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(&path)?;
    settings.software_volume = level;
    settings.save(&path)?;
    Ok(())
}

/// The build the volume-key Accessibility prompt was last shown for. This is
/// state, so it stays in the app data folder. Unreadable state gives `None`.
pub(crate) fn media_keys_prompted_build(app: &AppHandle) -> Option<String> {
    device_settings_path(app)
        .ok()
        .and_then(|path| DeviceSettings::load(&path).ok())
        .and_then(|settings| settings.media_keys_prompted_build)
}

pub(crate) fn save_media_keys_prompted_build(
    app: &AppHandle,
    prompted_build: Option<String>,
) -> Result<(), CommandError> {
    let path = device_settings_path(app)?;
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(&path)?;
    settings.media_keys_prompted_build = prompted_build;
    settings.save(&path)?;
    Ok(())
}

/// Whether the Close-to-tray notice was shown. Unreadable state gives `false`.
pub(crate) fn tray_close_notice_shown(app: &AppHandle) -> bool {
    device_settings_path(app)
        .ok()
        .and_then(|path| DeviceSettings::load(&path).ok())
        .is_some_and(|settings| settings.tray_close_notice_shown)
}

pub(crate) fn save_tray_close_notice_shown(app: &AppHandle) -> Result<(), CommandError> {
    let path = device_settings_path(app)?;
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(&path)?;
    settings.tray_close_notice_shown = true;
    settings.save(&path)?;
    Ok(())
}

/// The login item value Neutrafi last applied. Unreadable state gives `None`.
pub(crate) fn launch_at_login_applied(app: &AppHandle) -> Option<bool> {
    device_settings_path(app)
        .ok()
        .and_then(|path| DeviceSettings::load(&path).ok())
        .and_then(|settings| settings.launch_at_login_applied)
}

pub(crate) fn save_launch_at_login_applied(
    app: &AppHandle,
    applied: bool,
) -> Result<(), CommandError> {
    let path = device_settings_path(app)?;
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(&path)?;
    settings.launch_at_login_applied = Some(applied);
    settings.save(&path)?;
    Ok(())
}

/// Set the device's own master volume.
///
/// Drags can produce dozens of input events per second. The command validates
/// the write once, then hands the latest level to the coalescer so CoreAudio
/// sees at most one write per 30 ms with the final value always written. The
/// UI keeps its own optimistic value until the device change event refreshes
/// it, so the returned state may still show the previous level.
#[tauri::command]
pub async fn outputs_set_device_volume(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    percent: f32,
) -> Result<OutputsState, CommandError> {
    let event_app = app.clone();
    output_command(app, profiles, move |service, _, _| {
        if !percent.is_finite() || !(0.0..=100.0).contains(&percent) {
            return Err(CommandError::new(
                "outputs.volume_invalid",
                "Volume must be between 0 and 100 percent.",
            ));
        }
        match service.backend().get_volume(&device_id)? {
            Some(volume) if volume.writable => {}
            Some(_) => {
                return Err(CommandError::new(
                    "devices.unsupported",
                    format!("`{device_id}` reports its volume read-only."),
                ));
            }
            None => {
                return Err(CommandError::new(
                    "devices.unsupported",
                    format!("`{device_id}` exposes no volume control."),
                ));
            }
        }
        volume_coalescer().submit(device_id.clone(), percent / 100.0);
        // The coalescer has not written yet, so report the requested level.
        crate::volume_control::emit_current(&event_app, Some((&device_id, percent / 100.0)));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_device_mute(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    muted: bool,
) -> Result<OutputsState, CommandError> {
    let event_app = app.clone();
    output_command(app, profiles, move |service, _, _| {
        service.backend().set_mute(&device_id, muted)?;
        if !muted {
            crate::output_fallback::note_user_unmute(&device_id);
        }
        crate::volume_control::emit_current(&event_app, None);
        Ok(())
    })
    .await
}

/// Start one CoreAudio listener and forward every change as `device://changed`.
///
/// The frontend only uses the event as a refresh trigger; the payload is the
/// minimal kind so no device identifiers cross the event bus.
#[tauri::command]
pub fn devices_watch_start(app: AppHandle) -> Result<(), CommandError> {
    if WATCHER.get().is_some() {
        return Ok(());
    }
    let monitor = match service().backend().monitor() {
        Ok(monitor) => monitor,
        Err(error) if error.is_unsupported() => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let _ = WATCHER.set(());
    crate::output_fallback::initialize(service());
    let event_app = app.clone();
    let volume_app = app.clone();
    let watched_volume_app = app.clone();
    let reconcile_app = app.clone();
    let window_app = app.clone();
    std::thread::spawn(move || {
        crate::output_fallback::watch_loop(
            &monitor.receiver,
            move || crate::output_fallback::stable_window(&window_app),
            move |latest| {
                reconcile_after_device_change(&event_app);
                crate::volume_control::emit_current_from_watcher(&volume_app);
                if let Err(error) = event_app.emit(DEVICE_EVENT, latest) {
                    tracing::warn!("device event emit failed: {error}");
                }
                // Connected phones follow output list and default changes.
                crate::remote_commands::publish_state();
            },
            move || crate::volume_control::emit_current_from_watcher(&watched_volume_app),
            move || crate::output_fallback::reconcile_stable(&reconcile_app),
            crate::output_fallback::survey_running,
            || false,
        );
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// App state and commands
// ---------------------------------------------------------------------------
