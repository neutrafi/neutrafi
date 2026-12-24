//! Tauri commands that change the active output and its sample rate.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::device_commands::format_commands::refuse_in_a_measurement;

#[tauri::command]
pub async fn outputs_state(app: AppHandle) -> Result<OutputsState, CommandError> {
    outputs_state_for(app).await
}

pub(super) fn select_output_in_change(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    id: &str,
    routes_first: RoutesFirst,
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
    seed_route_for_device(settings, &device);
    settings.active_route_id =
        route_of_output(settings, &devices, &device.uid).map(|route| route.id.clone());
    switch_output(service, settings, &devices, &device.uid, routes_first)
}

/// Select an output on the current thread, on the same path as the Outputs
/// page and the phone's `switch_output`. Blocking.
pub(crate) fn select_output_blocking(
    app: &AppHandle,
    id: String,
) -> Result<OutputsState, CommandError> {
    // The phone calls this from async code. Leaving a group waits for a start and
    // starts system audio, and both panic there.
    std::thread::scope(|threads| threads.spawn(|| select_output_now(app, id)).join())
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn select_output_now(app: &AppHandle, id: String) -> Result<OutputsState, CommandError> {
    if running_group_id().as_deref() == Some(id.as_str()) {
        return finish_output_change(app, |_, _| Ok(()));
    }
    let first = routes_first(app);
    let state = finish_output_change(app, |service, settings| {
        select_output_in_change(service, settings, &id, &first)?;
        leave_group(app);
        Ok(())
    })?;
    crate::output_fallback::user_chose(app);
    Ok(state)
}

pub(crate) async fn select_output(
    app: AppHandle,
    id: String,
) -> Result<OutputsState, CommandError> {
    tauri::async_runtime::spawn_blocking(move || select_output_blocking(&app, id))
        .await
        .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))?
}

/// Automatic fallback switch: same output path without counting as a user choice.
pub(crate) async fn select_output_automatic(
    app: AppHandle,
    id: String,
) -> Result<OutputsState, CommandError> {
    let first = routes_first(&app);
    output_command(app, move |service, settings| {
        select_output_in_change(service, settings, &id, &first)
    })
    .await
}

pub(crate) async fn step_output(
    app: AppHandle,
    forward: bool,
) -> Result<OutputsState, CommandError> {
    let first = routes_first(&app);
    let engine_app = app.clone();
    let state = output_command(app.clone(), move |service, settings| {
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
        let target = neighbor_output(&connected, current.as_deref(), if forward { 1 } else { -1 })
            .ok_or_else(|| {
                CommandError::new("outputs.none_connected", "No output is connected.")
            })?;
        select_output_in_change(service, settings, &target, &first)?;
        leave_group(&engine_app);
        Ok(())
    })
    .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_select_device(
    app: AppHandle,
    id: String,
) -> Result<OutputsState, CommandError> {
    select_output(app, id).await
}

async fn save_outputs_pref(
    app: AppHandle,
    change: impl FnOnce(&mut crate::config::OutputsConfig),
) -> Result<OutputsState, CommandError> {
    crate::config::change_outputs(&app, change)?;
    output_command(app, |_, _| Ok(())).await
}

#[tauri::command]
pub async fn outputs_set_follow_system(
    app: AppHandle,
    enabled: bool,
) -> Result<OutputsState, CommandError> {
    let state = save_outputs_pref(app, move |outputs| {
        outputs.follow_system_output = enabled;
    })
    .await?;
    crate::output_fallback::follow_system_changed(enabled);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_set_fallback(
    app: AppHandle,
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
    save_outputs_pref(app, move |outputs| {
        outputs.fallback = fallback;
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_priority(
    app: AppHandle,
    priority: Vec<crate::config::PriorityOutput>,
) -> Result<OutputsState, CommandError> {
    save_outputs_pref(app, move |outputs| {
        outputs.priority = priority;
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_return_when_reappears(
    app: AppHandle,
    enabled: bool,
) -> Result<OutputsState, CommandError> {
    save_outputs_pref(app, move |outputs| {
        outputs.return_when_reappears = enabled;
    })
    .await
}

pub(super) fn change_sample_rate(
    service: &DeviceService,
    device_id: &str,
    rate: f64,
    measuring: bool,
) -> Result<(), CommandError> {
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        return Err(CommandError::new(
            "outputs.sample_rate_unsupported",
            "Change this in the OS sound settings.",
        ));
    }
    refuse_in_a_measurement(measuring)?;
    let devices = service.backend().list_devices()?;
    let device = output_device(&devices, device_id).ok_or_else(|| {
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
    service.backend().set_sample_rate(device_id, rate)?;
    Ok(())
}

#[tauri::command]
pub async fn outputs_change_sample_rate(
    app: AppHandle,
    device_id: String,
    rate: f64,
) -> Result<OutputsState, CommandError> {
    output_command(app, move |service, _| {
        let measuring = crate::output_fallback::survey_running();
        change_sample_rate(service, &device_id, rate, measuring)
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_active_route(
    app: AppHandle,
    id: String,
) -> Result<OutputsState, CommandError> {
    let first = routes_first(&app);
    let engine_app = app.clone();
    let state = output_command(app.clone(), move |service, settings| {
        apply_route_id(service, settings, &id, &first)?;
        leave_group(&engine_app);
        Ok(())
    })
    .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}
