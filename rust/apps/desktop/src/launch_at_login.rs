//! Launch at login through the system's login item. The config file is the
//! user's choice; the app data folder remembers what Neutrafi last applied so
//! a login item switched off in the system settings stays off.

use crate::CommandError;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

pub const LAUNCH_AT_LOGIN_EVENT: &str = "launch_at_login://changed";

#[derive(Debug, Default)]
pub struct LaunchAtLoginState {
    error: Mutex<Option<String>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAtLoginStatus {
    value: bool,
    error: Option<String>,
}

fn error_of(app: &AppHandle) -> Option<String> {
    app.try_state::<LaunchAtLoginState>().and_then(|state| {
        state
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    })
}

fn current_value(app: &AppHandle) -> bool {
    app.try_state::<crate::config::ConfigManager>()
        .map(|manager| manager.config().general.launch_at_login)
        .unwrap_or(false)
}

/// Whether the system starts Neutrafi at login, or `None` when it does not say.
fn item_is_on(app: &AppHandle) -> Option<bool> {
    let on = app.autolaunch().is_enabled().ok()?;
    #[cfg(target_os = "linux")]
    if let Some(home) = crate::host_commands::home_dir() {
        let file = format!(".config/autostart/{}.desktop", app.package_info().name);
        let text = std::fs::read_to_string(home.join(file)).unwrap_or_default();
        return Some(on && !switched_off(&text));
    }
    Some(on)
}

/// Some desktops keep the file of a login item that the user switches off, and
/// say so in it.
#[cfg(any(target_os = "linux", test))]
fn switched_off(entry: &str) -> bool {
    entry.lines().any(|line| {
        let line = line.replace(' ', "");
        line == "Hidden=true" || line == "X-GNOME-Autostart-enabled=false"
    })
}

fn status(app: &AppHandle) -> LaunchAtLoginStatus {
    LaunchAtLoginStatus {
        value: current_value(app) && item_is_on(app).unwrap_or(true),
        error: error_of(app),
    }
}

fn update_error(app: &AppHandle, error: Option<String>) {
    if let Some(state) = app.try_state::<LaunchAtLoginState>() {
        *state
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = error.clone();
    }
    let _ = app.emit(LAUNCH_AT_LOGIN_EVENT, status(app));
}

/// The file that starts Neutrafi: an AppImage runs from a mount, so its own
/// file counts.
pub(crate) fn program() -> std::io::Result<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Ok(image.into());
    }
    std::env::current_exe()
}

fn program_text() -> Option<String> {
    program()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

fn should_apply(value: bool, last_applied: Option<bool>, moved: bool) -> bool {
    last_applied.unwrap_or(false) != value || (value && moved)
}

fn set_login_item(app: &AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        app.autolaunch().enable().map_err(|error| error.to_string())
    } else {
        app.autolaunch()
            .disable()
            .map_err(|error| error.to_string())
    }
}

/// Apply the saved value when it differs from the last value Neutrafi applied,
/// or when the login item still starts the program from its old place. An item
/// switched off in the system settings stays off. A development build leaves
/// the item of the installed app alone.
pub fn apply_config(app: &AppHandle, enabled: bool) {
    let (last_applied, program) = crate::device_commands::launch_at_login_applied(app);
    let moved =
        !cfg!(debug_assertions) && program != program_text() && item_is_on(app).unwrap_or(false);
    if should_apply(enabled, last_applied, moved) {
        apply(app, enabled);
    }
}

fn apply(app: &AppHandle, enabled: bool) {
    match set_login_item(app, enabled) {
        Ok(()) => {
            match crate::device_commands::save_launch_at_login_applied(app, enabled, program_text())
            {
                Ok(()) => update_error(app, None),
                Err(error) => {
                    tracing::warn!(
                        "launch at login state could not be saved: {}",
                        error.message
                    );
                    update_error(
                        app,
                        Some(format!(
                            "Could not save the Open at login state: {}",
                            error.message
                        )),
                    );
                }
            }
        }
        Err(error) => {
            tracing::warn!("launch at login could not be applied: {error}");
            update_error(
                app,
                Some(format!("Could not update Open at login: {error}")),
            );
        }
    }
}

pub fn install(app: &AppHandle) {
    app.manage(LaunchAtLoginState::default());
    apply_config(app, current_value(app));
}

#[tauri::command]
pub fn launch_at_login_status(app: AppHandle) -> LaunchAtLoginStatus {
    status(&app)
}

#[tauri::command]
pub fn launch_at_login_set(
    app: AppHandle,
    enabled: bool,
) -> Result<LaunchAtLoginStatus, CommandError> {
    crate::config::save_section(
        &app,
        "general",
        &serde_json::json!({ "launch_at_login": enabled }),
    )?;
    // After a switch-off in the system settings the saved value can already
    // match, but this is a new request from the user.
    if item_is_on(&app).is_some_and(|on| on != enabled) {
        apply(&app, enabled);
    }
    Ok(status(&app))
}

#[cfg(test)]
mod tests {
    use super::{should_apply, switched_off};

    #[test]
    fn applies_only_when_value_differs_from_last_applied() {
        assert!(should_apply(true, None, false));
        assert!(!should_apply(false, None, false));
        assert!(!should_apply(true, Some(true), false));
        // The user turned the login item off in the system settings: starting
        // the app again must not turn it back on.
        assert!(should_apply(false, Some(true), false));
        assert!(!should_apply(false, Some(false), false));
    }

    #[test]
    fn a_login_item_that_a_desktop_switched_off_is_off() {
        let entry = "[Desktop Entry]\nType=Application\nName=Neutrafi\n";
        assert!(!switched_off(entry));
        assert!(switched_off(&format!("{entry}Hidden=true\n")));
        assert!(switched_off(&format!("{entry}Hidden = true")));
        assert!(switched_off(&format!(
            "{entry}X-GNOME-Autostart-enabled=false\n"
        )));
        assert!(!switched_off(&format!(
            "{entry}Hidden=false\nX-GNOME-Autostart-enabled=true\n"
        )));
    }

    #[test]
    fn applies_again_after_the_program_moved() {
        assert!(should_apply(true, Some(true), true));
        assert!(!should_apply(false, Some(false), true));
    }
}
