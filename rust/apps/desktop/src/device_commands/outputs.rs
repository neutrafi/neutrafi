//! Build the outputs state and run output changes against the settings store.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) fn build_outputs_state(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    profiles: &ProfileStore,
    outputs_config: &crate::config::OutputsConfig,
) -> Result<OutputsState, CommandError> {
    let backend = service.backend();
    let devices = backend.list_devices()?;
    let mut default_output = backend.default_output_uid()?;
    let first_output = devices
        .iter()
        .find(|device| device.is_output() && device.alive)
        .map(|device| device.uid.clone());
    if default_output
        .as_deref()
        .and_then(|uid| output_device(&devices, uid))
        .is_none_or(|device| !device.alive)
    {
        default_output = first_output.clone();
    }

    seed_routes(settings, &devices);

    if settings
        .active_route_id
        .as_deref()
        .and_then(|id| route_with_id(&settings.routes, id))
        .is_none_or(|route| route_unavailable(route, &devices))
    {
        settings.active_route_id = default_output
            .as_deref()
            .and_then(|uid| default_route_for(&settings.routes, &devices, uid))
            .map(|route| route.id.clone());
    }

    let profiles = profile_choices(profiles)?;
    let ui_devices = devices
        .iter()
        .map(|device| {
            let volume = device
                .volume
                .as_ref()
                .map(|volume| {
                    // "system": the sound server scales the samples, no device control.
                    if !volume.writable {
                        "read-only".to_string()
                    } else if volume.path == "system" {
                        "system".to_string()
                    } else {
                        "hardware".to_string()
                    }
                })
                .unwrap_or_else(|| "none".to_string());
            let capabilities = DeviceCapabilities {
                volume: device.volume.as_ref().is_some_and(|volume| volume.writable),
                mute: device.mute.as_ref().is_some_and(|mute| mute.writable),
                sample_rate: cfg!(any(target_os = "macos", target_os = "linux"))
                    && device.is_output()
                    && !device.available_sample_rates.is_empty()
                    && device.sample_rate_reason.is_none(),
                default_output: device.is_output() && device.alive,
            };
            UiDevice {
                id: device.uid.clone(),
                name: device.name.clone(),
                kind: if device.is_output() {
                    "output".to_string()
                } else {
                    "input".to_string()
                },
                transport: transport_label(device.transport).to_string(),
                sample_rate: device.nominal_sample_rate,
                volume,
                connected: device.alive,
                channels: if device.is_output() {
                    device.output_channels
                } else {
                    device.input_channels
                },
                volume_level: device.volume.as_ref().map(|volume| volume.level),
                volume_writable: device.volume.as_ref().is_some_and(|volume| volume.writable),
                mute_writable: device.mute.as_ref().is_some_and(|mute| mute.writable),
                muted: device.mute.as_ref().is_some_and(|mute| mute.muted),
                sample_rates: device.available_sample_rates.clone(),
                sample_rate_reason: device.sample_rate_reason.clone(),
                default_output: default_output.as_deref() == Some(device.uid.as_str()),
                capabilities,
            }
        })
        .collect();

    let ui_routes = settings
        .routes
        .iter()
        .map(|route| UiRoute {
            id: route.id.clone(),
            name: route.name.clone(),
            device_id: route.device_id.clone(),
            left_channel: route.left_channel,
            right_channel: route.right_channel,
            mode: route.mode.clone(),
            trim_db: route.trim_db,
            balance: route.balance,
            unavailable: route_unavailable(route, &devices),
        })
        .collect();

    let ui_groups = settings
        .groups
        .iter()
        .map(|group| {
            let rates: Vec<f64> = group
                .destinations
                .iter()
                .filter_map(|destination| {
                    let route = route_with_id(&settings.routes, &destination.route_id)?;
                    output_device(&devices, &route.device_id)
                        .map(|device| device.nominal_sample_rate)
                })
                .collect();
            let error = rates
                .iter()
                .find(|rate| (**rate - rates[0]).abs() >= 0.5)
                .map(|other| RateMismatch {
                    rates: [rates[0], *other],
                });
            UiGroup {
                id: group.id.clone(),
                name: group.name.clone(),
                sample_rate: group.sample_rate,
                destinations: group
                    .destinations
                    .iter()
                    .map(|destination| UiDestination {
                        route_id: destination.route_id.clone(),
                        muted: destination.muted,
                        // Trims only attenuate; an older saved boost plays at unity.
                        trim_db: destination.trim_db.min(0.0),
                    })
                    .collect(),
                playing: group.playing,
                error,
                notice: group.notice.clone(),
            }
        })
        .collect();

    let capabilities = OutputCapabilities {
        default_output: true,
        sample_rate_change: cfg!(any(target_os = "macos", target_os = "linux")),
        volume: devices
            .iter()
            .any(|device| device.volume.as_ref().is_some_and(|volume| volume.writable)),
        mute: devices
            .iter()
            .any(|device| device.mute.as_ref().is_some_and(|mute| mute.writable)),
        groups: cfg!(target_os = "macos"),
        // Experimental: one private aggregate drives every destination.
        group_playback: cfg!(target_os = "macos"),
        notifications: cfg!(target_os = "macos"),
    };

    Ok(OutputsState {
        platform: service.platform().as_str(),
        devices: ui_devices,
        routes: ui_routes,
        groups: ui_groups,
        profiles,
        active_output_id: default_output,
        active_route_id: settings.active_route_id.clone(),
        ab_pair: settings.ab_pair.clone(),
        follow_system_output: outputs_config.follow_system_output,
        fallback: outputs_config.fallback.as_str().to_string(),
        priority: outputs_config.priority.clone(),
        return_when_reappears: outputs_config.return_when_reappears,
        survey_active: false,
        capabilities,
    })
}

// ---------------------------------------------------------------------------
// Output commands
// ---------------------------------------------------------------------------

/// Next or previous connected output id in listed order, wrapping around.
/// When `current` is not in the list, next starts at the first item and
/// previous at the last.
pub(crate) fn neighbor_output(
    outputs: &[(String, String)],
    current: Option<&str>,
    delta: i32,
) -> Option<String> {
    if outputs.is_empty() {
        return None;
    }
    let len = outputs.len() as i32;
    let index = current
        .and_then(|id| outputs.iter().position(|(item_id, _)| item_id == id))
        .map(|index| index as i32);
    let next = match index {
        Some(index) => (index + delta).rem_euclid(len),
        None if delta >= 0 => 0,
        None => len - 1,
    };
    outputs.get(next as usize).map(|(id, _)| id.clone())
}

pub(super) async fn output_command<F>(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    change: F,
) -> Result<OutputsState, CommandError>
where
    F: FnOnce(&DeviceService, &mut DeviceSettings, &ProfileStore) -> Result<(), CommandError>
        + Send
        + 'static,
{
    output_command_with_store(app, profiles.inner().clone(), change).await
}

pub(super) fn finish_output_change<F>(
    app: &AppHandle,
    profiles: &ProfileStore,
    change: F,
) -> Result<OutputsState, CommandError>
where
    F: FnOnce(&DeviceService, &mut DeviceSettings, &ProfileStore) -> Result<(), CommandError>,
{
    let path = device_settings_path(app)?;
    let config = crate::config::manager(app);
    let _guard = settings_guard();
    let outputs_config = config.config().outputs;
    let mut settings = DeviceSettings::load(&path)?;
    let route_before = settings.active_route_id.clone();
    if let Ok(Some(uid)) = service().backend().default_output_uid() {
        follow_output_in_use(&mut settings, &uid);
    }
    let mut deleted: Vec<String> = settings.groups.iter().map(|g| g.id.clone()).collect();
    change(service(), &mut settings, profiles)?;
    deleted.retain(|id| settings.groups.iter().all(|group| group.id != *id));
    reconcile_group_playback(app, service(), &mut settings);
    let state = build_outputs_state(service(), &mut settings, profiles, &outputs_config)?;
    settings.save(&path)?;
    drop(_guard);
    if let Some(notice) = routes_in_use::lost_channels(route_before.as_deref(), &state) {
        let _ = app.emit(crate::output_fallback::OUTPUT_NOTICE_EVENT, notice);
    }
    crate::correction_commands::use_routes(
        app,
        routes_in_use::of(&state),
        state.active_output_id.as_deref(),
    );
    crate::correction_commands::load_output_in_use(app, state.active_output_id.clone());
    if let Ok(mut control) = app.state::<AppState>().correction.lock() {
        // A new group can get the id of a deleted one, and it starts flat.
        for id in &deleted {
            control.forget_output(id);
        }
        let devices = state
            .devices
            .iter()
            .filter(|device| device.kind == "output");
        let groups = state.groups.iter();
        control.name_outputs(
            devices
                .map(|device| (device.id.as_str(), device.name.as_str()))
                .chain(groups.map(|group| (group.id.as_str(), group.name.as_str()))),
        );
    }
    Ok(state)
}

pub(super) async fn output_command_with_store<F>(
    app: AppHandle,
    profiles: ProfileStore,
    change: F,
) -> Result<OutputsState, CommandError>
where
    F: FnOnce(&DeviceService, &mut DeviceSettings, &ProfileStore) -> Result<(), CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || finish_output_change(&app, &profiles, change))
        .await
        .map_err(|error| CommandError::internal(format!("device worker failed: {error}")))?
}

/// Give the live chain the saved routes once the app starts. Blocking.
pub(crate) fn load_routes(app: &AppHandle) {
    let profiles = app.state::<ProfileStore>();
    if let Err(error) = finish_output_change(app, &profiles, |_, _, _| Ok(())) {
        tracing::warn!("Could not read the routes: {}", error.message);
    }
}

pub(crate) async fn outputs_state_for(
    app: AppHandle,
    profiles: ProfileStore,
) -> Result<OutputsState, CommandError> {
    output_command_with_store(app, profiles, |_, _, _| Ok(())).await
}
