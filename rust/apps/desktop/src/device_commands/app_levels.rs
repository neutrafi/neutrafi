//! Per-app level, mute and ducking helpers shared by the app commands.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) fn validate_identifier(value: &str) -> Result<String, CommandError> {
    crate::config::validate_app_identifier(value).map_err(|error| {
        CommandError::new(
            "apps.invalid_identifier",
            format!("Use an app identifier: {error}."),
        )
    })?;
    Ok(value.to_string())
}

pub(super) fn name_from_identifier(identifier: &str) -> String {
    let stem = identifier
        .trim_end_matches(".exe")
        .trim_end_matches(".desktop");
    let last = stem.split('.').rfind(|part| !part.is_empty());
    last.map(|part| {
        let mut characters = part.chars();
        match characters.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), characters.as_str()),
            None => identifier.to_string(),
        }
    })
    .unwrap_or_else(|| identifier.to_string())
}

fn require_per_app_volume(service: &DeviceService) -> Result<(), CommandError> {
    let capability = service.backend().process_capability();
    if capability.per_app_volume {
        return Ok(());
    }
    Err(CommandError::new(
        "apps.per_app_unsupported",
        capability
            .detail
            .clone()
            .unwrap_or_else(|| "Per-app gain is not available in this build.".to_string()),
    ))
}

fn require_per_app_mute(service: &DeviceService) -> Result<(), CommandError> {
    let capability = service.backend().process_capability();
    if capability.per_app_mute {
        return Ok(());
    }
    Err(CommandError::new(
        "apps.per_app_unsupported",
        capability
            .detail
            .clone()
            .unwrap_or_else(|| "Per-app mute is not available in this build.".to_string()),
    ))
}

fn running_process(service: &DeviceService, identifier: &str) -> Option<AudioProcess> {
    service
        .backend()
        .list_audio_processes()
        .ok()?
        .into_iter()
        .find(|process| {
            process.running_output && process.bundle_id.eq_ignore_ascii_case(identifier)
        })
}

pub(super) fn resolve_app_name(
    service: &DeviceService,
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
    identifier: &str,
) -> String {
    let saved = settings.apps.iter().find(|entry| {
        entry.identifier.eq_ignore_ascii_case(identifier) && !entry.name.trim().is_empty()
    });
    let named = |entries: &[crate::config::ExcludedApp]| {
        entries
            .iter()
            .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
            .map(|entry| entry.name.clone())
    };
    if let Some(entry) = saved {
        return entry.name.clone();
    }
    if let Some(name) = named(&apps_config.pinned_apps) {
        return name;
    }
    if let Some(name) = named(&apps_config.hidden_apps) {
        return name;
    }
    if let Some(process) = service
        .backend()
        .list_audio_processes()
        .ok()
        .and_then(|processes| {
            processes
                .into_iter()
                .find(|process| process.bundle_id.eq_ignore_ascii_case(identifier))
        })
    {
        let name = if process.name.trim().is_empty() {
            process.bundle_id
        } else {
            process.name
        };
        if !name.trim().is_empty() {
            return name;
        }
    }
    name_from_identifier(identifier)
}

pub(super) fn resolve_app_identifier(
    service: &DeviceService,
    settings: &AppsSettings,
    apps_config: &crate::config::AppsConfig,
    target: &str,
) -> Result<String, CommandError> {
    let state = build_apps_state(service, settings, apps_config)?;
    let items: Vec<(String, String)> = state
        .apps
        .iter()
        .map(|app| (app.identifier.clone(), app.name.clone()))
        .collect();
    match crate::name_match::resolve_name(target, &items) {
        Ok(id) => Ok(id),
        Err(crate::name_match::MatchError::NotFound { .. }) => state
            .hidden_apps
            .iter()
            .find(|app| app.identifier.eq_ignore_ascii_case(target))
            .map(|app| app.identifier.clone())
            .ok_or_else(|| {
                crate::name_match::MatchError::NotFound {
                    target: target.to_string(),
                }
                .into_command_error()
            }),
        Err(error) => Err(error.into_command_error()),
    }
}

pub(super) fn set_app_level(
    service: &DeviceService,
    settings: &mut AppsSettings,
    apps_config: &crate::config::AppsConfig,
    identifier: &str,
    level: f32,
) -> Result<(), CommandError> {
    require_per_app_volume(service)?;
    let capability = service.backend().process_capability();
    let percent = level.round().clamp(0.0, capability.max_level as f32) as u32;
    if let Some(mixer) = service.backend().app_mixer() {
        mixer.set_app_level(identifier, percent)?;
    }
    let process = running_process(service, identifier);
    let name = resolve_app_name(service, settings, apps_config, identifier);
    if let Some(entry) = settings
        .apps
        .iter_mut()
        .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
    {
        entry.level = percent;
        return Ok(());
    }
    settings.apps.push(StoredAppLevel {
        identifier: identifier.to_string(),
        name,
        level: percent,
        muted: process.and_then(|process| process.muted).unwrap_or(false),
        extra: BTreeMap::new(),
    });
    Ok(())
}

pub(super) fn set_app_muted(
    service: &DeviceService,
    settings: &mut AppsSettings,
    apps_config: &crate::config::AppsConfig,
    identifier: &str,
    muted: bool,
) -> Result<(), CommandError> {
    require_per_app_mute(service)?;
    let capability = service.backend().process_capability();
    if let Some(mixer) = service.backend().app_mixer() {
        mixer.set_app_mute(identifier, muted)?;
    }
    let process = running_process(service, identifier);
    let name = resolve_app_name(service, settings, apps_config, identifier);
    if let Some(entry) = settings
        .apps
        .iter_mut()
        .find(|entry| entry.identifier.eq_ignore_ascii_case(identifier))
    {
        entry.muted = muted;
        return Ok(());
    }
    settings.apps.push(StoredAppLevel {
        identifier: identifier.to_string(),
        name,
        level: process
            .and_then(|process| process.level)
            .unwrap_or(100)
            .min(capability.max_level),
        muted,
        extra: BTreeMap::new(),
    });
    Ok(())
}

pub(crate) async fn set_app_level_target(
    app: AppHandle,
    target: String,
    level: f32,
) -> Result<AppsState, CommandError> {
    let event_app = app.clone();
    let state = app_command(app, move |service, settings, apps_config| {
        require_per_app_volume(service)?;
        let identifier = resolve_app_identifier(service, settings, apps_config, &target)?;
        set_app_level(service, settings, apps_config, &identifier, level)
    })
    .await?;
    emit_apps_changed(&event_app);
    Ok(state)
}

pub(crate) async fn set_app_muted_target(
    app: AppHandle,
    target: String,
    muted: Option<bool>,
) -> Result<AppsState, CommandError> {
    let event_app = app.clone();
    let state = app_command(app, move |service, settings, apps_config| {
        require_per_app_mute(service)?;
        let identifier = resolve_app_identifier(service, settings, apps_config, &target)?;
        let current = running_process(service, &identifier)
            .and_then(|process| process.muted)
            .or_else(|| {
                settings
                    .apps
                    .iter()
                    .find(|entry| entry.identifier.eq_ignore_ascii_case(&identifier))
                    .map(|entry| entry.muted)
            })
            .unwrap_or(false);
        set_app_muted(
            service,
            settings,
            apps_config,
            &identifier,
            muted.unwrap_or(!current),
        )
    })
    .await?;
    emit_apps_changed(&event_app);
    Ok(state)
}
