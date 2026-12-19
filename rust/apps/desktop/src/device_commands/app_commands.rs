//! Tauri commands that change the apps list, levels, mutes and exclusions.

#[allow(clippy::wildcard_imports)]
use super::*;

#[tauri::command]
pub async fn apps_state(app: AppHandle) -> Result<AppsState, CommandError> {
    apps_state_for(app).await
}

/// Load the saved exclusions, levels and ducking and hand them to the live
/// engine without building the whole Apps page state. The shell calls this
/// once at launch so a session started before the Apps page is opened still
/// excludes DAWs and applies per-app levels.
#[tauri::command]
pub async fn apps_sync_exclusions(app: AppHandle) -> Result<(), CommandError> {
    let path = apps_settings_path(&app)?;
    let config = crate::config::manager(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = settings_guard();
        let settings = AppsSettings::load(&path)?;
        sync_live_apps(&settings, &config.config().apps);
        Ok(())
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))?
}

/// Live per-app activity, polled by the open Apps page. macOS reports only
/// apps that already have their own tap: tapping more apps for a meter would
/// rebuild the live session and interrupt the sound.
#[tauri::command]
pub async fn apps_activity() -> Result<Vec<AppActivity>, CommandError> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "macos")]
        {
            Ok(nf_audio_macos::take_app_peaks()
                .into_iter()
                .map(|(identifier, peak)| AppActivity {
                    identifier: identifier.to_lowercase(),
                    activity: activity_percent(peak),
                })
                .collect())
        }
        #[cfg(target_os = "windows")]
        {
            service()
                .backend()
                .app_mixer()
                .map_or_else(|| Ok(Vec::new()), |mixer| mixer.app_activity())
                .map(|rows| {
                    rows.into_iter()
                        .map(|(identifier, activity)| AppActivity {
                            identifier: identifier.to_lowercase(),
                            activity: activity.min(100),
                        })
                        .collect()
                })
                .map_err(CommandError::from)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Ok(Vec::new())
        }
    })
    .await
    .map_err(|error| CommandError::internal(format!("apps worker failed: {error}")))?
}

pub(super) fn require_ducking(service: &DeviceService) -> Result<(), CommandError> {
    let capability = service.backend().process_capability();
    if capability.ducking {
        return Ok(());
    }
    Err(CommandError::new(
        "apps.ducking_unsupported",
        capability
            .detail
            .unwrap_or_else(|| "Auto-ducking needs a private tap per app.".to_string()),
    ))
}

#[tauri::command]
pub async fn apps_set_level(
    app: AppHandle,
    identifier: String,
    level: f32,
) -> Result<AppsState, CommandError> {
    app_command(app, move |service, settings, apps_config| {
        set_app_level(service, settings, apps_config, &identifier, level)
    })
    .await
}

#[tauri::command]
pub async fn apps_set_muted(
    app: AppHandle,
    identifier: String,
    muted: bool,
) -> Result<AppsState, CommandError> {
    app_command(app, move |service, settings, apps_config| {
        set_app_muted(service, settings, apps_config, &identifier, muted)
    })
    .await
}

#[tauri::command]
pub async fn apps_set_ducking(app: AppHandle, enabled: bool) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, _, apps| {
        require_ducking(service)?;
        apps.ducking = enabled;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_set_duck_level(app: AppHandle, level: f32) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, _, apps| {
        require_ducking(service)?;
        apps.duck_level = level.round().clamp(0.0, 100.0) as u8;
        Ok(())
    })
    .await
}

fn pin_app(apps: &mut crate::config::AppsConfig, identifier: &str, name: String) {
    apps.hidden_apps
        .retain(|entry| !entry.identifier.eq_ignore_ascii_case(identifier));
    if let Some(entry) = apps
        .pinned_apps
        .iter_mut()
        .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
    {
        entry.name = name;
    } else {
        apps.pinned_apps.push(crate::config::ExcludedApp {
            name,
            identifier: identifier.to_string(),
        });
    }
}

pub(super) fn add_app(
    service: &DeviceService,
    settings: &AppsSettings,
    apps: &mut crate::config::AppsConfig,
    identifier: &str,
    name: Option<String>,
) -> Result<(), CommandError> {
    let identifier = validate_identifier(identifier)?;
    if apps
        .pinned_apps
        .iter()
        .any(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
    {
        return Err(CommandError::new("apps.duplicate", "Already added."));
    }
    let name = name
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| resolve_app_name(service, settings, apps, &identifier));
    pin_app(apps, &identifier, name);
    Ok(())
}

#[tauri::command]
pub async fn apps_add(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, settings, apps| {
        add_app(service, settings, apps, &identifier, name)
    })
    .await
}

#[tauri::command]
pub async fn apps_pin(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, settings, apps| {
        let identifier = validate_identifier(&identifier)?;
        let name = name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| resolve_app_name(service, settings, apps, &identifier));
        pin_app(apps, &identifier, name);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_unpin(app: AppHandle, identifier: String) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |_, _, apps| {
        apps.pinned_apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_hide(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, settings, apps| {
        let identifier = validate_identifier(&identifier)?;
        let name = name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| resolve_app_name(service, settings, apps, &identifier));
        apps.pinned_apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        if let Some(entry) = apps
            .hidden_apps
            .iter_mut()
            .find(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
        {
            entry.name = name;
        } else {
            apps.hidden_apps
                .push(crate::config::ExcludedApp { name, identifier });
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_unhide(app: AppHandle, identifier: String) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |_, _, apps| {
        apps.hidden_apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_remove(app: AppHandle, identifier: String) -> Result<AppsState, CommandError> {
    app_command(app, move |_, settings, _| {
        settings
            .apps
            .retain(|entry| !entry.identifier.eq_ignore_ascii_case(&identifier));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_add_exclusion(
    app: AppHandle,
    identifier: String,
    name: Option<String>,
) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |service, _, apps| {
        let capability = service.backend().process_capability();
        if !capability.exclusions {
            return Err(CommandError::new(
                "apps.exclusions_unsupported",
                capability.detail.clone().unwrap_or_else(|| {
                    if cfg!(target_os = "windows") {
                        "Arbitrary app exclusion is not possible on Windows A/B.".to_string()
                    } else if cfg!(target_os = "macos") {
                        "Excluding an app from the live tap needs macOS 14.4 or newer.".to_string()
                    } else {
                        "Linux app exclusions need PipeWire link management.".to_string()
                    }
                }),
            ));
        }
        let identifier = validate_identifier(&identifier)?;
        if apps
            .excluded_apps
            .iter()
            .any(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
        {
            return Ok(());
        }
        apps.excluded_apps.push(crate::config::ExcludedApp {
            name: name
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| name_from_identifier(&identifier)),
            identifier,
        });
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn apps_remove_exclusion(app: AppHandle, id: String) -> Result<AppsState, CommandError> {
    apps_config_command(app, move |_, _, apps| {
        apps.excluded_apps.retain(|entry| entry.identifier != id);
        Ok(())
    })
    .await
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
