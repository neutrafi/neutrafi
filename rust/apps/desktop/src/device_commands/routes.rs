//! Route lookup, seeding and profile binding for the output routes.

#[allow(clippy::wildcard_imports)]
use super::*;

fn slug(value: &str) -> String {
    let mut output = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
        } else if !output.ends_with('-') {
            output.push('-');
        }
    }
    let trimmed = output.trim_matches('-');
    if trimmed.is_empty() {
        "item".to_string()
    } else {
        trimmed.chars().take(40).collect()
    }
}

pub(super) fn unique_id(
    prefix: &str,
    base: &str,
    existing: impl Iterator<Item = String>,
) -> String {
    let used: HashSet<String> = existing.collect();
    let stem = format!("{prefix}-{}", slug(base));
    if !used.contains(&stem) {
        return stem;
    }
    for suffix in 2..10_000 {
        let candidate = format!("{stem}-{suffix}");
        if !used.contains(&candidate) {
            return candidate;
        }
    }
    format!("{stem}-{}", std::process::id())
}

pub(super) fn output_device<'a>(devices: &'a [AudioDevice], uid: &str) -> Option<&'a AudioDevice> {
    devices
        .iter()
        .find(|device| device.uid == uid && device.is_output())
}

pub(super) fn route_unavailable(route: &StoredRoute, devices: &[AudioDevice]) -> bool {
    let Some(device) = output_device(devices, &route.device_id) else {
        return true;
    };
    if !device.alive || device.output_channels < 2 {
        return true;
    }
    route.left_channel < 1
        || route.right_channel < 1
        || route.left_channel > device.output_channels
        || route.right_channel > device.output_channels
        || route.left_channel == route.right_channel
}

pub(super) fn default_route_for<'a>(
    routes: &'a [StoredRoute],
    devices: &[AudioDevice],
    uid: &str,
) -> Option<&'a StoredRoute> {
    routes
        .iter()
        .find(|route| route.device_id == uid && !route_unavailable(route, devices))
}

pub(super) fn route_with_id<'a>(routes: &'a [StoredRoute], id: &str) -> Option<&'a StoredRoute> {
    routes.iter().find(|route| route.id == id)
}

/// The system or another app may have switched the output since Neutrafi did.
/// The route in use is then one of that output's routes, or none. Runs before
/// a change, never after it: the system can still report the old output then.
pub(super) fn follow_output_in_use(settings: &mut DeviceSettings, uid: &str) {
    let on_it = |route: &&StoredRoute| route.device_id == uid;
    let active = settings
        .active_route_id
        .as_deref()
        .and_then(|id| route_with_id(&settings.routes, id))
        .filter(on_it)
        .or_else(|| settings.routes.iter().find(on_it));
    settings.active_route_id = active.map(|route| route.id.clone());
}

pub(super) fn seed_routes(settings: &mut DeviceSettings, devices: &[AudioDevice]) {
    if !settings.routes.is_empty() {
        return;
    }
    let mut existing = HashSet::new();
    for device in devices
        .iter()
        .filter(|device| device.is_output() && device.alive && device.output_channels >= 2)
    {
        let id = unique_id("route", &device.uid, existing.iter().cloned());
        existing.insert(id.clone());
        settings.routes.push(StoredRoute {
            id,
            name: format!("{} 1-2", device.name),
            device_id: device.uid.clone(),
            left_channel: 1,
            right_channel: 2,
            mode: "stereo".to_string(),
            trim_db: 0.0,
            balance: 0,
            extra: BTreeMap::new(),
        });
    }
}

pub(super) fn seed_route_for_device(
    settings: &mut DeviceSettings,
    device: &AudioDevice,
) -> Result<String, CommandError> {
    if device.output_channels < 2 {
        return Err(CommandError::new(
            "outputs.route_unavailable",
            format!(
                "{} exposes {} output channel(s); a stereo route needs two.",
                device.name, device.output_channels
            ),
        ));
    }
    if let Some(route) = settings
        .routes
        .iter()
        .find(|route| route.device_id == device.uid)
    {
        return Ok(route.id.clone());
    }
    let id = unique_id(
        "route",
        &device.uid,
        settings.routes.iter().map(|r| r.id.clone()),
    );
    settings.routes.push(StoredRoute {
        id: id.clone(),
        name: format!("{} 1-2", device.name),
        device_id: device.uid.clone(),
        left_channel: 1,
        right_channel: 2,
        mode: "stereo".to_string(),
        trim_db: 0.0,
        balance: 0,
        extra: BTreeMap::new(),
    });
    Ok(id)
}

pub(super) fn profile_choices(profiles: &ProfileStore) -> Result<Vec<ProfileChoice>, CommandError> {
    let list: ProfileList = profiles.list()?;
    Ok(list
        .profiles
        .into_iter()
        .map(|summary| ProfileChoice {
            id: summary.id,
            name: summary.name,
        })
        .collect())
}

pub(super) fn activate_device_profile(
    profiles: &ProfileStore,
    settings: &mut DeviceSettings,
    device_uid: &str,
) -> Result<(), CommandError> {
    let profile_id = settings.device_profiles.get(device_uid).cloned().flatten();
    let Some(profile_id) = profile_id else {
        return Ok(());
    };
    match profiles.activate(&profile_id) {
        Ok(_) => Ok(()),
        Err(crate::profile_store::StoreError::NotFound(_)) => {
            // A profile deleted since it was bound must not block audio.
            settings.device_profiles.remove(device_uid);
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

pub(super) fn apply_route_id(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    profiles: &ProfileStore,
    route_id: &str,
) -> Result<(), CommandError> {
    let route = route_with_id(&settings.routes, route_id)
        .cloned()
        .ok_or_else(|| {
            CommandError::new("outputs.route_not_found", "That route no longer exists.")
        })?;
    let devices = service.backend().list_devices()?;
    if route_unavailable(&route, &devices) {
        return Err(CommandError::new(
            "outputs.route_unavailable",
            "Device not connected. Rebind this route first.",
        ));
    }
    service.backend().set_default_output(&route.device_id)?;
    settings.active_route_id = Some(route.id);
    activate_device_profile(profiles, settings, &route.device_id)?;
    Ok(())
}
