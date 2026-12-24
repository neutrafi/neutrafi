//! Output groups: the compare pair, group destinations and the group commands.

#[allow(clippy::wildcard_imports)]
use super::*;
use std::time::Instant;

/// Store an empty, single or complete Compare pair. Switching still needs both.
pub(super) fn normalize_compare_pair(
    ids: Vec<String>,
    routes: &[StoredRoute],
) -> Result<Vec<String>, CommandError> {
    let mut unique = Vec::new();
    for id in ids {
        if !unique.contains(&id) {
            unique.push(id);
        }
    }
    if unique.len() > 2 {
        return Err(CommandError::new(
            "outputs.compare_pair_size",
            "Select at most two routes.",
        ));
    }
    for id in &unique {
        if route_with_id(routes, id).is_none() {
            return Err(CommandError::new(
                "outputs.route_not_found",
                "That route no longer exists.",
            ));
        }
    }
    Ok(unique)
}

#[tauri::command]
pub async fn outputs_set_compare_pair(
    app: AppHandle,
    ids: Vec<String>,
) -> Result<OutputsState, CommandError> {
    output_command(app, move |_, settings| {
        settings.compare_pair = normalize_compare_pair(ids, &settings.routes)?;
        Ok(())
    })
    .await
}

/// The route of the Compare pair that is not in use now, or the first one when
/// neither is. The refusal has the words of the Switch button.
pub(super) fn other_of_compare_pair(settings: &DeviceSettings) -> Result<String, CommandError> {
    let [first, second] = settings.compare_pair.as_slice() else {
        return Err(CommandError::new(
            "outputs.compare_pair_size",
            "Select exactly two routes to enable Compare.",
        ));
    };
    let first_plays = settings.active_route_id.as_ref() == Some(first);
    Ok(if first_plays { second } else { first }.clone())
}

#[tauri::command]
pub async fn outputs_switch_pair(app: AppHandle) -> Result<OutputsState, CommandError> {
    let first = routes_first(&app);
    let engine_app = app.clone();
    let state = output_command(app.clone(), move |service, settings| {
        let target = other_of_compare_pair(settings)?;
        apply_route_id(service, settings, &target, &first)?;
        leave_group(&engine_app);
        Ok(())
    })
    .await?;
    crate::output_fallback::user_chose(&app);
    Ok(state)
}

#[tauri::command]
pub async fn outputs_set_group_destination_muted(
    app: AppHandle,
    group_id: String,
    route_id: String,
    muted: bool,
) -> Result<OutputsState, CommandError> {
    output_command(app, move |_, settings| {
        let group = settings
            .groups
            .iter_mut()
            .find(|group| group.id == group_id)
            .ok_or_else(|| {
                CommandError::new("outputs.group_not_found", "That group no longer exists.")
            })?;
        let destination = group
            .destinations
            .iter_mut()
            .find(|destination| destination.route_id == route_id)
            .ok_or_else(|| {
                CommandError::new(
                    "outputs.destination_not_found",
                    "That destination was removed.",
                )
            })?;
        destination.muted = muted;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_group_destination_trim(
    app: AppHandle,
    group_id: String,
    route_id: String,
    trim_db: f64,
) -> Result<OutputsState, CommandError> {
    output_command(app, move |_, settings| {
        let group = settings
            .groups
            .iter_mut()
            .find(|group| group.id == group_id)
            .ok_or_else(|| {
                CommandError::new("outputs.group_not_found", "That group no longer exists.")
            })?;
        let destination = group
            .destinations
            .iter_mut()
            .find(|destination| destination.route_id == route_id)
            .ok_or_else(|| {
                CommandError::new(
                    "outputs.destination_not_found",
                    "That destination was removed.",
                )
            })?;
        destination.trim_db = group_trim(trim_db);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn outputs_set_group_playing(
    app: AppHandle,
    group_id: String,
    playing: bool,
) -> Result<OutputsState, CommandError> {
    let engine_app = app.clone();
    output_command(app, move |service, settings| {
        let group = settings
            .groups
            .iter_mut()
            .find(|group| group.id == group_id)
            .ok_or_else(|| {
                CommandError::new("outputs.group_not_found", "That group no longer exists.")
            })?;
        group.notice = None;
        let running = running_group_id().as_deref() == Some(group_id.as_str());
        if !playing {
            if running {
                stop_group_engine(&engine_app);
            }
            return Ok(());
        }
        if running {
            return Ok(());
        }
        let devices = service.backend().list_devices()?;
        let targets = group_targets(settings, &devices, &group_id)?;
        start_group_engine(&engine_app, &group_id, targets)
    })
    .await
}

#[tauri::command]
pub async fn outputs_create_group(
    app: AppHandle,
    name: String,
    route_ids: Vec<String>,
) -> Result<OutputsState, CommandError> {
    output_command(app, move |service, settings| {
        if !cfg!(target_os = "macos") {
            return Err(CommandError::new(
                "outputs.groups_unsupported",
                "Multi-device output groups are macOS-only.",
            ));
        }
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CommandError::new(
                "outputs.group_name_required",
                "Give the group a name.",
            ));
        }
        let mut unique = Vec::new();
        for id in route_ids {
            if !unique.contains(&id) {
                unique.push(id);
            }
        }
        if unique.len() < 2 {
            return Err(CommandError::new(
                "outputs.group_destinations",
                "Pick at least two routes.",
            ));
        }
        let devices = service.backend().list_devices()?;
        let mut rates = Vec::new();
        for id in &unique {
            let route = route_with_id(&settings.routes, id).ok_or_else(|| {
                CommandError::new("outputs.route_not_found", "That route no longer exists.")
            })?;
            let device = output_device(&devices, &route.device_id).ok_or_else(|| {
                CommandError::new("outputs.device_missing", "A destination is disconnected.")
            })?;
            refuse_combined(device)?;
            rates.push(device.nominal_sample_rate);
        }
        if let Some(error) = clock_mismatch(&rates) {
            return Err(error);
        }
        let id = unique_id(
            "group",
            &name,
            settings.groups.iter().map(|group| group.id.clone()),
        );
        settings.groups.push(StoredGroup {
            id,
            name,
            sample_rate: rates[0],
            destinations: unique
                .into_iter()
                .map(|route_id| StoredDestination {
                    route_id,
                    muted: false,
                    trim_db: 0.0,
                    extra: BTreeMap::new(),
                })
                .collect(),
            playing: false,
            notice: None,
            extra: BTreeMap::new(),
        });
        Ok(())
    })
    .await
}

/// Forget a group. A group never changes the output of the system, so the sound
/// goes back to that one when the group was playing.
pub(super) fn delete_group(settings: &mut DeviceSettings, id: &str) -> Result<(), CommandError> {
    if !settings.groups.iter().any(|group| group.id == id) {
        return Err(CommandError::new(
            "outputs.group_not_found",
            "That group no longer exists.",
        ));
    }
    settings.groups.retain(|group| group.id != id);
    Ok(())
}

#[tauri::command]
pub async fn outputs_delete_group(
    app: AppHandle,
    id: String,
) -> Result<OutputsState, CommandError> {
    output_command(app, move |_, settings| delete_group(settings, &id)).await
}

// ---------------------------------------------------------------------------
// Group playback (experimental)
// ---------------------------------------------------------------------------

/// Destination trims only attenuate: -24..=0 dB in 0.1 dB steps.
pub(super) fn group_trim(trim_db: f64) -> f64 {
    (trim_db.clamp(-24.0, 0.0) * 10.0).round() / 10.0
}

fn clock_mismatch(rates: &[f64]) -> Option<CommandError> {
    let first = *rates.first()?;
    rates
        .iter()
        .find(|rate| (*rate - first).abs() >= 0.5)
        .map(|other| {
            CommandError::new(
                "outputs.group_clock_mismatch",
                format!(
                    "Devices disagree on sample rate: {:.1} kHz and {:.1} kHz.",
                    first / 1000.0,
                    other / 1000.0
                ),
            )
        })
}

/// macOS does not play a device of Audio MIDI Setup that combines others inside
/// the private device of a group.
fn refuse_combined(device: &AudioDevice) -> Result<(), CommandError> {
    if device.transport != Transport::Aggregate {
        return Ok(());
    }
    Err(CommandError::new(
        "outputs.group_combined_device",
        format!(
            "{} already combines several outputs. Use routes on those outputs instead.",
            device.name
        ),
    ))
}

/// One group destination resolved to its device and channel pair.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GroupTarget {
    pub(super) route_id: String,
    pub(super) device_uid: String,
    pub(super) left_channel: u32,
    pub(super) right_channel: u32,
    pub(super) sample_rate: f64,
    pub(super) trim_db: f64,
    pub(super) muted: bool,
}

/// What the engine can play of a saved group right now. Destinations whose
/// route or device is unavailable are left out, each with the reason; channel
/// overlaps and clock mismatches among the rest refuse the whole group.
pub(super) fn resolve_group(
    settings: &DeviceSettings,
    devices: &[AudioDevice],
    group_id: &str,
) -> Result<(Vec<GroupTarget>, Vec<CommandError>), CommandError> {
    let group = settings
        .groups
        .iter()
        .find(|group| group.id == group_id)
        .ok_or_else(|| {
            CommandError::new("outputs.group_not_found", "That group no longer exists.")
        })?;
    let mut targets: Vec<GroupTarget> = Vec::new();
    let mut unavailable = Vec::new();
    for destination in &group.destinations {
        let Some(route) = route_with_id(&settings.routes, &destination.route_id) else {
            unavailable.push(CommandError::new(
                "outputs.route_not_found",
                "A destination route no longer exists.",
            ));
            continue;
        };
        let Some(device) =
            output_device(devices, &route.device_id).filter(|_| !route_unavailable(route, devices))
        else {
            unavailable.push(CommandError::new(
                "outputs.group_device_missing",
                why_unavailable(route, devices),
            ));
            continue;
        };
        refuse_combined(device)?;
        let pair = [route.left_channel, route.right_channel];
        if targets.iter().any(|target| {
            target.device_uid == device.uid
                && (pair.contains(&target.left_channel) || pair.contains(&target.right_channel))
        }) {
            return Err(CommandError::new(
                "outputs.group_channels_overlap",
                format!(
                    "Two destinations share output channels on {}. Give each its own pair.",
                    device.name
                ),
            ));
        }
        targets.push(GroupTarget {
            route_id: route.id.clone(),
            device_uid: device.uid.clone(),
            left_channel: route.left_channel,
            right_channel: route.right_channel,
            sample_rate: device.nominal_sample_rate,
            trim_db: group_trim(destination.trim_db),
            muted: destination.muted,
        });
    }
    let rates: Vec<f64> = targets.iter().map(|target| target.sample_rate).collect();
    if let Some(error) = clock_mismatch(&rates) {
        return Err(error);
    }
    Ok((targets, unavailable))
}

/// Resolve a group for Play. Refuses, with the message the UI shows, anything
/// the engine would refuse, and any destination that cannot play.
pub(super) fn group_targets(
    settings: &DeviceSettings,
    devices: &[AudioDevice],
    group_id: &str,
) -> Result<Vec<GroupTarget>, CommandError> {
    let (targets, unavailable) = resolve_group(settings, devices, group_id)?;
    if let Some(error) = unavailable.into_iter().next() {
        return Err(error);
    }
    if targets.len() < 2 {
        return Err(CommandError::new(
            "outputs.group_destinations",
            "Pick at least two routes.",
        ));
    }
    Ok(targets)
}

/// What a running group needs after its devices or settings changed.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) enum GroupChange {
    /// Nothing the engine depends on changed.
    Keep,
    /// Rebuild the aggregate for `targets`. `notice` names the destinations
    /// left out because they cannot play; `None` once every one is back.
    Rebuild {
        targets: Vec<GroupTarget>,
        notice: Option<String>,
    },
    /// Nothing can play; stop and say why.
    Stop(String),
}

/// What the running engine says about its buffers.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) enum Fault {
    None,
    /// They left the layout it started with. It plays silence since then.
    Changed,
    /// Again, right after a rebuild for the same reason.
    Again,
}

impl Fault {
    /// A fault this soon after a rebuild for a fault is no accident: another
    /// rebuild would only go on in a circle.
    const SOON: Duration = Duration::from_secs(10);

    /// `repaired` is when the last rebuild for a fault began to play.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn of(faulted: bool, repaired: Option<Instant>) -> Self {
        match repaired {
            _ if !faulted => Self::None,
            Some(at) if at.elapsed() < Self::SOON => Self::Again,
            _ => Self::Changed,
        }
    }
}

/// Look after a running group until `faulted` says it is gone. Core Audio may
/// send no device event with a fault, so nothing else would notice the silence.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn watch_group(
    pause: Duration,
    faulted: impl Fn() -> Option<bool>,
    mut reconcile: impl FnMut(),
) {
    while let Some(faulted) = faulted() {
        if faulted {
            reconcile();
        }
        std::thread::sleep(pause);
    }
}

/// Follow the saved group: drop destinations that went away and keep the
/// rest playing, take them back when they return, pick up rewired routes,
/// and rebuild when the engine saw its buffers change. Trim and mute never
/// rebuild; they apply live.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn group_change(
    settings: &DeviceSettings,
    devices: &[AudioDevice],
    group_id: &str,
    running: &[GroupTarget],
    fault: Fault,
) -> GroupChange {
    let (targets, unavailable) = match resolve_group(settings, devices, group_id) {
        Ok(resolved) => resolved,
        Err(error) => return GroupChange::Stop(format!("{} The group stopped.", error.message)),
    };
    if targets.is_empty() {
        let reason = unavailable
            .first()
            .map_or("No destination can play.", |error| error.message.as_str());
        return GroupChange::Stop(format!("{reason} The group stopped."));
    }
    let wiring = |targets: &[GroupTarget]| {
        targets
            .iter()
            .map(|target| {
                (
                    target.route_id.clone(),
                    target.device_uid.clone(),
                    target.left_channel,
                    target.right_channel,
                    target.sample_rate,
                )
            })
            .collect::<Vec<_>>()
    };
    if wiring(&targets) == wiring(running) {
        match fault {
            Fault::None => return GroupChange::Keep,
            Fault::Again => {
                return GroupChange::Stop(
                    "The outputs of this group keep changing their format. The group stopped."
                        .to_string(),
                )
            }
            Fault::Changed => {}
        }
    }
    let notice = (!unavailable.is_empty()).then(|| {
        let reasons: Vec<&str> = unavailable
            .iter()
            .map(|error| error.message.as_str())
            .collect();
        format!("{} Playing on the remaining outputs.", reasons.join(" "))
    });
    GroupChange::Rebuild { targets, notice }
}
