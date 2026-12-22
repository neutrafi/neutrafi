use super::{
    device_commands, emit_correction, hide_popover, parse_action, refresh, Action, AppHandle,
    AppState, CheckMenuItem, Choice, CommandError, DialogExt, Emitter, Entry, IsMenuItem, Manager,
    Menu, MenuItem, MessageDialogButtons, MessageDialogKind, Navigate, PredefinedMenuItem,
    ProfileStore, Submenu, Tray, Wry, MAIN_WINDOW, NAVIGATE_EVENT, PROFILE_EVENT,
};
use crate::correction_commands::SWITCH_NAME;

pub(super) fn build_menu(app: &AppHandle, entries: &[Entry]) -> tauri::Result<Menu<Wry>> {
    let items = build_items(app, entries)?;
    let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(|item| item.as_ref()).collect();
    Menu::with_items(app, &refs)
}

pub(super) fn build_items(
    app: &AppHandle,
    entries: &[Entry],
) -> tauri::Result<Vec<Box<dyn IsMenuItem<Wry>>>> {
    let mut items: Vec<Box<dyn IsMenuItem<Wry>>> = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            Entry::Item { id, label, enabled } => {
                items.push(Box::new(MenuItem::with_id(
                    app,
                    id,
                    label,
                    *enabled,
                    None::<&str>,
                )?));
            }
            Entry::Check {
                id,
                label,
                checked,
                enabled,
            } => {
                items.push(Box::new(CheckMenuItem::with_id(
                    app,
                    id,
                    label,
                    *enabled,
                    *checked,
                    None::<&str>,
                )?));
            }
            Entry::Submenu {
                label,
                enabled,
                items: children,
            } => {
                let children = build_items(app, children)?;
                let refs: Vec<&dyn IsMenuItem<Wry>> =
                    children.iter().map(|item| item.as_ref()).collect();
                items.push(Box::new(Submenu::with_items(app, label, *enabled, &refs)?));
            }
            Entry::Separator => items.push(Box::new(PredefinedMenuItem::separator(app)?)),
        }
    }
    Ok(items)
}

// ---------------------------------------------------------------------------
// Menu actions
// ---------------------------------------------------------------------------

pub(super) fn on_menu(app: &AppHandle, id: &str) {
    let Some(action) = parse_action(id) else {
        return;
    };
    let setup_output = app.try_state::<Tray>().and_then(|tray| {
        tray.last
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .and_then(|state| state.effect_setup_output.clone())
    });
    // A native check item flips its own tick on click. Rebuild from the real
    // state so a refused action does not leave a wrong tick behind.
    if let Some(tray) = app.try_state::<Tray>() {
        *tray.last.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
    match action {
        Action::Open => open_main(app, None, None, None),
        Action::Settings => open_main(app, Some("settings"), None, None),
        Action::Quit => request_quit(app),
        Action::Bypass => toggle_bypass(app),
        Action::Correction => toggle_correction(app),
        Action::Processing => {
            let on = !crate::live_tap_running(&app.state::<AppState>());
            spawn_processing(app, on);
        }
        Action::Profile(id) => {
            let (app, id) = (app.clone(), id.to_string());
            tauri::async_runtime::spawn(async move {
                if let Err(error) = apply_profile(&app, id).await {
                    report(&app, "Couldn't switch profile.", &error.message);
                }
            });
        }
        Action::Target(index) => {
            let (app, index) = (app.clone(), index.to_string());
            tauri::async_runtime::spawn(async move {
                if let Err(message) = apply_saved_target(&app, index).await {
                    report(&app, "Couldn't switch target.", &message);
                }
            });
        }
        Action::Output(id) => {
            let (app, id) = (app.clone(), id.to_string());
            output_change(app, "Couldn't switch output.", move |app| async move {
                device_commands::outputs_select_device(app.clone(), app.state(), id)
                    .await
                    .map(|_| ())
                    .map_err(|error| error.message)
            });
        }
        Action::SwitchAb => {
            output_change(app.clone(), "Couldn't switch A/B.", |app| async move {
                device_commands::outputs_switch_ab(app.clone(), app.state())
                    .await
                    .map(|_| ())
                    .map_err(|error| error.message)
            });
        }
        Action::Mute => toggle_mute(app),
        Action::VolumeKeys => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let enabled = !crate::media_keys::media_keys_status().enabled;
                if let Err(error) =
                    crate::media_keys::media_keys_set_enabled(app.clone(), enabled).await
                {
                    report(&app, "Couldn't change volume keys.", &error.message);
                }
                refresh(&app);
            });
        }
        Action::AllowVolumeKeys => {
            if let Err(error) =
                crate::host_commands::host_open_system_settings("accessibility".to_string())
            {
                report(app, "Couldn't open Accessibility settings.", &error.message);
            }
        }
        Action::SetUp => {
            if let Some(output) = setup_output {
                crate::host_commands::prompt_effect_setup(app, &output.id, &output.name);
            }
        }
        Action::SoundSettings => {
            if let Err(error) = crate::host_commands::host_open_system_settings("sound".to_string())
            {
                report(app, "Couldn't open Sound settings.", &error.message);
            }
        }
    }
    refresh(app);
}

/// Show and focus the main window, optionally on a tab (SET-01, GLB-02).
pub fn open_main(app: &AppHandle, tab: Option<&str>, section: Option<&str>, path: Option<&str>) {
    hide_popover(app);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    if let Some(tab) = tab {
        let _ = app.emit_to(
            MAIN_WINDOW,
            NAVIGATE_EVENT,
            Navigate {
                tab: tab.to_string(),
                section: section.map(str::to_string),
                path: path.map(str::to_string),
            },
        );
    }
}

pub(super) fn toggle_bypass(app: &AppHandle) {
    let state = app.state::<AppState>();
    let snapshot = match state.correction.lock() {
        Ok(mut control) => {
            let bypassed = !control.snapshot().bypassed;
            control.set_bypass(bypassed)
        }
        Err(_) => return,
    };
    emit_correction(app, &snapshot);
}

/// Same state change as the Home Correction switch (`correction_set_enabled`
/// flipped). Like the switch, turning it on also starts the
/// system-audio path when it is idle.
pub(super) fn toggle_correction(app: &AppHandle) {
    let state = app.state::<AppState>();
    let enabled = match state.correction.lock() {
        Ok(control) => !control.is_enabled(),
        Err(_) => return,
    };
    match crate::correction_commands::set_correction_enabled(app, enabled) {
        Ok(_) => {
            if enabled
                && crate::host_commands::live_correction_supported()
                && !crate::live_tap_running(&state)
            {
                spawn_processing(app, true);
            }
        }
        Err(message) => report(app, &format!("Couldn't change {SWITCH_NAME}."), &message),
    }
}

/// The dialog text and whether to offer the Permissions page for a refused
/// start. Only the macOS System Audio Recording error adds the hint.
pub(super) fn processing_failure(message: &str, macos: bool) -> (String, bool) {
    let about_permission = macos && message.contains("System Audio Recording");
    if about_permission {
        (
            format!("{message}\n\nNeutrafi needs System Audio Recording access to process sound."),
            true,
        )
    } else {
        (message.to_string(), false)
    }
}

/// GLB-16 through the same `start_audio`/`stop_audio` commands the UI uses.
/// A refused start (for example System Audio Recording denied) stays off and
/// offers the Permissions page; any other error shows its own text.
pub(super) fn spawn_processing(app: &AppHandle, on: bool) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = if on {
            crate::start_audio(app.clone(), app.state()).await
        } else {
            crate::stop_audio(app.clone(), app.state())
        };
        let Err(error) = result else {
            return;
        };
        let message = error.message;
        if !on {
            report(&app, "Couldn't stop processing.", &message);
            return;
        }
        let (text, offer_permissions) = processing_failure(&message, cfg!(target_os = "macos"));
        let handle = app.clone();
        if offer_permissions {
            app.dialog()
                .message(text)
                .title("Couldn't start processing")
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom(
                    "Open Permissions".to_string(),
                    "Close".to_string(),
                ))
                .show(move |open| {
                    if open {
                        open_main(&handle, Some("settings"), Some("permissions"), None);
                    }
                });
        } else {
            app.dialog()
                .message(text)
                .title("Couldn't start processing")
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::Ok)
                .show(|_| {});
        }
    });
}

/// The active room profile's saved targets as menu choices, and the one its
/// correction is designed toward.
pub(crate) async fn saved_targets(
    app: &AppHandle,
    active: Option<String>,
) -> Option<(Vec<Choice>, Option<String>)> {
    let store = app.state::<ProfileStore>().inner().clone();
    let profile = tauri::async_runtime::spawn_blocking(move || store.get(&active?).ok())
        .await
        .ok()??;
    let nf_profile::Correction::Room(room) = profile.correction else {
        return None;
    };
    let targets = room
        .saved_targets
        .iter()
        .enumerate()
        .map(|(index, saved)| Choice {
            id: index.to_string(),
            name: saved.name.clone(),
        })
        .collect();
    let active = room.target.as_ref().and_then(|target| {
        room.saved_targets
            .iter()
            .position(|saved| &saved.target == target)
            .map(|index| index.to_string())
    });
    Some((targets, active))
}

/// Redesign the active room correction toward a saved target from the same
/// measurement, as the Sound page does, and load it into the Correction stage.
pub(super) async fn apply_saved_target(app: &AppHandle, index: String) -> Result<(), String> {
    let store = app.state::<ProfileStore>().inner().clone();
    let (profile_id, target) = tauri::async_runtime::spawn_blocking(move || {
        let id = store
            .active_id()
            .map_err(|error| error.to_string())?
            .ok_or("No profile is active.")?;
        let profile = store.get(&id).map_err(|error| error.to_string())?;
        let nf_profile::Correction::Room(room) = profile.correction else {
            return Err("The active profile has no room correction.".to_string());
        };
        let target = index
            .parse::<usize>()
            .ok()
            .and_then(|index| room.saved_targets.get(index))
            .ok_or("That saved target no longer exists.")?
            .target
            .clone();
        Ok::<_, String>((id, target))
    })
    .await
    .map_err(|error| format!("profile worker failed: {error}"))??;
    crate::room_commands::room_apply_target(
        profile_id,
        target,
        app.clone(),
        app.state(),
        app.state(),
    )
    .await
    .map_err(|error| error.message().to_string())?;
    if let Ok(control) = app.state::<AppState>().correction.lock() {
        emit_correction(app, &control.snapshot());
    }
    let _ = app.emit(PROFILE_EVENT, ());
    refresh(app);
    Ok(())
}

/// HOM-01: activate the profile and load it into the Correction stage through
/// the shared profile activation, so the same `correction://changed` event fires.
pub async fn apply_profile(app: &AppHandle, id: String) -> Result<(), CommandError> {
    let store = app.state::<ProfileStore>().inner().clone();
    crate::activate_profile(app, store, id).await.map(|_| ())
}

/// Run an output command and report a refusal. The shared output path has
/// already applied and announced any Profile change.
pub(super) fn output_change<F, Fut>(app: AppHandle, failure: &'static str, change: F)
where
    F: FnOnce(AppHandle) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), String>> + Send,
{
    tauri::async_runtime::spawn(async move {
        if let Err(message) = change(app.clone()).await {
            report(&app, failure, &message);
        }
        refresh(&app);
    });
}

/// HOM-09: the same mute the volume keys toggle (hardware when the output has
/// one, else Neutrafi's software mute).
pub(crate) fn toggle_mute(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let worker = app.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            crate::volume_control::apply_toggle_mute(&worker)
        })
        .await;
        match result {
            Ok(Ok(_)) => crate::osd::poke(),
            Ok(Err(error)) => report(&app, "Couldn't change mute.", &error.message),
            Err(error) => report(&app, "Couldn't change mute.", &error.to_string()),
        }
        refresh(&app);
    });
}

pub(crate) fn report(app: &AppHandle, title: &str, message: &str) {
    app.dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .show(|_| {});
}

/// A phone survey or a room measurement is in progress.
pub(crate) fn survey_running() -> bool {
    crate::remote_commands::survey_active() || crate::measure_commands::measuring()
}

/// GLB-12: confirm only while surveying; live audio stops in
/// [`on_run_event`] before the process ends.
pub(crate) fn request_quit(app: &AppHandle) {
    let handle = app.clone();
    confirm_quit(app, move |quit| {
        if quit {
            handle.exit(0);
        }
    });
}

/// Ask before quitting during a survey, then call `decided` with the answer.
/// Without a survey the answer is yes at once.
pub(crate) fn confirm_quit(app: &AppHandle, decided: impl FnOnce(bool) + Send + 'static) {
    if !survey_running() {
        decided(true);
        return;
    }
    app.dialog()
        .message("A survey is running. Quit and lose this draft?")
        .title("Quit Neutrafi")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".to_string(),
            "Cancel".to_string(),
        ))
        .show(decided);
}

// ---------------------------------------------------------------------------
// Popover
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::processing_failure;

    #[test]
    fn processing_failure_offers_permissions_only_for_the_macos_permission_error() {
        let permission = "cannot create system audio tap: macOS may be blocking System Audio Recording. Check System Settings > Privacy & Security.";
        let (text, offer) = processing_failure(permission, true);
        assert!(offer);
        assert!(text.contains("Neutrafi needs System Audio Recording access to process sound."));
        assert!(!processing_failure(permission, false).1);
        let (text, offer) = processing_failure("another device error", true);
        assert!(!offer);
        assert_eq!(text, "another device error");
        assert!(!text.contains("System Audio Recording access"));
    }
}
