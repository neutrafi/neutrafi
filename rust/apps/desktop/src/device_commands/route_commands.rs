//! Tauri commands that save and delete output routes.

#[allow(clippy::wildcard_imports)]
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Deleting the route in use changes the output, so it counts as a user choice
/// and the fallback watcher must not switch it back.
pub(super) fn route_was_active(active_route_id: Option<&str>, deleted: &str) -> bool {
    active_route_id == Some(deleted)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteDraft {
    pub id: Option<String>,
    pub name: String,
    pub device_id: String,
    pub left_channel: u32,
    pub right_channel: u32,
    pub mode: String,
    pub trim_db: f64,
    pub balance: i32,
}

fn validate_route(draft: &RouteDraft, devices: &[AudioDevice]) -> Result<(), CommandError> {
    if draft.name.trim().is_empty() {
        return Err(CommandError::new(
            "outputs.route_name_required",
            "Give the route a name.",
        ));
    }
    let device = output_device(devices, &draft.device_id).ok_or_else(|| {
        CommandError::new("outputs.device_not_found", "That output is not connected.")
    })?;
    if !device.alive {
        return Err(CommandError::new(
            "outputs.device_missing",
            "That output is disconnected.",
        ));
    }
    if draft.left_channel < 1
        || draft.right_channel < 1
        || draft.left_channel > device.output_channels
        || draft.right_channel > device.output_channels
    {
        return Err(CommandError::new(
            "outputs.route_channel_invalid",
            "Those channels are not on this device.",
        ));
    }
    if draft.left_channel == draft.right_channel {
        return Err(CommandError::new(
            "outputs.route_channels_equal",
            "Choose different channels for left and right.",
        ));
    }
    if !matches!(
        draft.mode.as_str(),
        "stereo" | "swap" | "mono" | "left" | "right"
    ) {
        return Err(CommandError::new(
            "outputs.route_mode_invalid",
            "Unknown channel mode.",
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn outputs_save_route(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    draft: RouteDraft,
) -> Result<OutputsState, CommandError> {
    let state = output_command(app.clone(), profiles, move |service, settings, _| {
        let devices = service.backend().list_devices()?;
        validate_route(&draft, &devices)?;
        let trim_db = (draft.trim_db.clamp(-24.0, 12.0) * 10.0).round() / 10.0;
        let balance = draft.balance.clamp(-50, 50);
        let route_id = match draft.id {
            Some(id) => {
                let route = settings
                    .routes
                    .iter_mut()
                    .find(|route| route.id == id)
                    .ok_or_else(|| {
                        CommandError::new("outputs.route_not_found", "That route no longer exists.")
                    })?;
                route.name = draft.name.trim().to_string();
                route.device_id = draft.device_id;
                route.left_channel = draft.left_channel;
                route.right_channel = draft.right_channel;
                route.mode = draft.mode;
                route.trim_db = trim_db;
                route.balance = balance;
                id
            }
            None => {
                let id = unique_id(
                    "route",
                    &draft.name,
                    settings.routes.iter().map(|route| route.id.clone()),
                );
                settings.routes.push(StoredRoute {
                    id: id.clone(),
                    name: draft.name.trim().to_string(),
                    device_id: draft.device_id,
                    left_channel: draft.left_channel,
                    right_channel: draft.right_channel,
                    mode: draft.mode,
                    trim_db,
                    balance,
                    extra: BTreeMap::new(),
                });
                id
            }
        };
        if settings.active_route_id.as_deref() == Some(route_id.as_str()) {
            apply_route_id(service, settings, &route_id)?;
        }
        Ok(())
    })
    .await?;
    crate::audio_commands::start_for_route(&app);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_delete_route(
    app: AppHandle,
    profiles: State<'_, ProfileStore>,
    id: String,
) -> Result<OutputsState, CommandError> {
    let switched = Arc::new(AtomicBool::new(false));
    let switched_flag = Arc::clone(&switched);
    let state = output_command(app.clone(), profiles, move |service, settings, _| {
        if settings.routes.len() <= 1 {
            return Err(CommandError::new(
                "outputs.last_route",
                "The last route cannot be deleted.",
            ));
        }
        if route_with_id(&settings.routes, &id).is_none() {
            return Err(CommandError::new(
                "outputs.route_not_found",
                "That route no longer exists.",
            ));
        }
        settings.routes.retain(|route| route.id != id);
        settings.ab_pair.retain(|route| route != &id);
        for group in &mut settings.groups {
            group
                .destinations
                .retain(|destination| destination.route_id != id);
        }
        settings
            .groups
            .retain(|group| group.destinations.len() >= 2);
        if route_was_active(settings.active_route_id.as_deref(), &id) {
            switched_flag.store(true, Ordering::Relaxed);
            let devices = service.backend().list_devices()?;
            let next = settings
                .routes
                .iter()
                .find(|route| !route_unavailable(route, &devices))
                .map(|route| route.id.clone());
            settings.active_route_id = next.clone();
            if let Some(next) = next {
                apply_route_id(service, settings, &next)?;
            }
        }
        Ok(())
    })
    .await?;
    if switched.load(Ordering::Relaxed) {
        crate::output_fallback::user_chose(&app);
    }
    Ok(state)
}
