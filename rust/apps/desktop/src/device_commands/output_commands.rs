//! Tauri commands that change the active output, profile and sample rate.

#[allow(clippy::wildcard_imports)]
use super::*;

#[tauri::command]
pub async fn outputs_state(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
) -> Result<OutputsState, CommandError> {
    outputs_state_for(app, profiles.inner().clone()).await
}

fn select_output_in_change(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    profiles: &ProfileStore,
    id: &str,
) -> Result<(), CommandError> {
    let devices = service.backend().list_devices()?;
    let device = output_device(&devices, id)
        .ok_or_else(|| {
            CommandError::new("outputs.device_not_found", "That output is not connected.")
        })?
        .clone();
    if !device.alive {
        return Err(CommandError::new(
            "outputs.device_missing",
            "That output is disconnected.",
        ));
    }
    service.backend().set_default_output(&device.uid)?;
    let route_id = seed_route_for_device(settings, &device)?;
    settings.active_route_id = Some(route_id);
    activate_device_profile(profiles, settings, &device.uid)?;
    Ok(())
}

/// Select an output on the current thread, on the same path as the Outputs
/// page and the phone's `switch_output`. Blocking.
pub(crate) fn select_output_blocking(
    app: &AppHandle,
    profiles: ProfileStore,
    id: String,
) -> Result<OutputsState, CommandError> {
    let state = finish_output_change(app, &profiles, move |service, settings, profiles| {
        select_output_in_change(service, settings, profiles, &id)
    })?;
    crate::output_fallback::user_chose(app);
    Ok(state)
}

pub(crate) async fn select_output(
    app: AppHandle,
    profiles: ProfileStore,
    id: String,
) -> Result<OutputsState, CommandError> {
    tauri::async_runtime::spawn_blocking(move || select_output_blocking(&app, profiles, id))
        .await
        .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))?
}

/// Automatic fallback switch: same output path without counting as a user choice.
pub(crate) async fn select_output_automatic(
    app: AppHandle,
    profiles: ProfileStore,
    id: String,
) -> Result<OutputsState, CommandError> {
    output_command_with_store(app, profiles, move |service, settings, profiles| {
        select_output_in_change(service, settings, profiles, &id)
    })
    .await
}

pub(crate) async fn step_output(
    app: AppHandle,
    profiles: ProfileStore,
    forward: bool,
) -> Result<OutputsState, CommandError> {
    let state =
        output_command_with_store(app.clone(), profiles, move |service, settings, profiles| {
            let devices = service.backend().list_devices()?;
            let connected: Vec<(String, String)> = devices
                .iter()
                .filter(|device| device.is_output() && device.alive)
                .map(|device| (device.uid.clone(), device.name.clone()))
                .collect();
            if connected.is_empty() {
                return Err(CommandError::new(
                    "outputs.none_connected",
                    "No output is connected.",
                ));
            }
            let current = service
                .backend()
                .default_output_uid()
                .ok()
                .flatten()
                .filter(|uid| connected.iter().any(|(id, _)| id == uid))
                .or_else(|| connected.first().map(|(id, _)| id.clone()));
            let target =
                neighbor_output(&connected, current.as_deref(), if forward { 1 } else { -1 })
                    .ok_or_else(|| {
                        CommandError::new("outputs.none_connected", "No output is connected.")
                    })?;
            select_output_in_change(service, settings, profiles, &target)
        })
        .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_select_device(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    id: String,
) -> Result<OutputsState, CommandError> {
    select_output(app, profiles.inner().clone(), id).await
}

#[tauri::command]
pub async fn outputs_set_default_profile(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    profile_id: Option<String>,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, settings, profiles| {
        let devices = service.backend().list_devices()?;
        if output_device(&devices, &device_id).is_none() {
            return Err(CommandError::new(
                "outputs.device_not_found",
                "That output is not connected.",
            ));
        }
        match profile_id {
            Some(profile_id) => {
                profiles.get(&profile_id)?;
                settings
                    .device_profiles
                    .insert(device_id.clone(), Some(profile_id.clone()));
                if service.backend().default_output_uid()?.as_deref() == Some(device_id.as_str()) {
                    profiles.activate(&profile_id)?;
                }
            }
            None => {
                settings.device_profiles.remove(&device_id);
            }
        }
        Ok(())
    })
    .await
}

async fn save_outputs_pref(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    change: impl FnOnce(&mut crate::config::OutputsConfig),
) -> Result<OutputsState, CommandError> {
    let manager = crate::config::manager(&app);
    let mut outputs = manager.config().outputs;
    change(&mut outputs);
    crate::config::save_section(&app, "outputs", &outputs)?;
    output_command(app, profiles, |_, _, _| Ok(())).await
}

#[tauri::command]
pub async fn outputs_set_follow_system(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    enabled: bool,
) -> Result<OutputsState, CommandError> {
    let state = save_outputs_pref(app, profiles, move |outputs| {
        outputs.follow_system_output = enabled;
    })
    .await?;
    crate::output_fallback::follow_system_changed(enabled);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_set_fallback(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    policy: String,
) -> Result<OutputsState, CommandError> {
    let fallback = match policy.as_str() {
        "system" => crate::config::FallbackPolicy::System,
        "priority" => crate::config::FallbackPolicy::Priority,
        "builtin" => crate::config::FallbackPolicy::Builtin,
        "previous" => crate::config::FallbackPolicy::Previous,
        "silence" => crate::config::FallbackPolicy::Silence,
        _ => {
            return Err(CommandError::new(
                "outputs.fallback_invalid",
                "Unknown fallback policy.",
            ));
        }
    };
    save_outputs_pref(app, profiles, move |outputs| {
        outputs.fallback = fallback;
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_priority(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    priority: Vec<crate::config::PriorityOutput>,
) -> Result<OutputsState, CommandError> {
    save_outputs_pref(app, profiles, move |outputs| {
        outputs.priority = priority;
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_return_when_reappears(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    enabled: bool,
) -> Result<OutputsState, CommandError> {
    save_outputs_pref(app, profiles, move |outputs| {
        outputs.return_when_reappears = enabled;
    })
    .await
}

#[tauri::command]
pub async fn outputs_change_sample_rate(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    device_id: String,
    rate: f64,
) -> Result<OutputsState, CommandError> {
    output_command(app, profiles, move |service, _, _| {
        if !cfg!(any(target_os = "macos", target_os = "linux")) {
            return Err(CommandError::new(
                "outputs.sample_rate_unsupported",
                "Change this in the OS sound settings.",
            ));
        }
        let devices = service.backend().list_devices()?;
        let device = output_device(&devices, &device_id).ok_or_else(|| {
            CommandError::new("outputs.device_not_found", "That output is not connected.")
        })?;
        if !device.alive {
            return Err(CommandError::new(
                "outputs.device_missing",
                "That output is disconnected.",
            ));
        }
        // On Linux, zero removes Neutrafi's rate and so needs no offered rate.
        let system_default = cfg!(target_os = "linux") && rate == 0.0;
        if !system_default
            && !device
                .available_sample_rates
                .iter()
                .any(|candidate| (candidate - rate).abs() < 0.5)
        {
            return Err(CommandError::new(
                "outputs.sample_rate_invalid",
                "That sample rate is not supported by this device.",
            ));
        }
        service.backend().set_sample_rate(&device_id, rate)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_active_route(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    id: String,
) -> Result<OutputsState, CommandError> {
    let state = output_command(app.clone(), profiles, move |service, settings, profiles| {
        apply_route_id(service, settings, profiles, &id)
    })
    .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}
