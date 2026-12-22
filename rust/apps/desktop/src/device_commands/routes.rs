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

/// Why `route` cannot play, for a route that is [`route_unavailable`].
pub(super) fn why_unavailable(route: &StoredRoute, devices: &[AudioDevice]) -> String {
    match output_device(devices, &route.device_id).filter(|device| device.alive) {
        None => format!("{} cannot play: its device is not connected.", route.name),
        Some(device) => format!(
            "{} cannot play: it needs channels {} and {}, and {} has {}.",
            route.name,
            route.left_channel,
            route.right_channel,
            device.name,
            device.output_channels
        ),
    }
}

/// The route an output plays with: the last one it was used with, or else its
/// first one. A connected output needs one that it can play. One that is not in
/// `devices` keeps its route for its return.
pub(super) fn route_of_output<'a>(
    settings: &'a DeviceSettings,
    devices: &[AudioDevice],
    uid: &str,
) -> Option<&'a StoredRoute> {
    let connected = output_device(devices, uid).is_some_and(|device| device.alive);
    let fits = |route: &&StoredRoute| {
        route.device_id == uid && !(connected && route_unavailable(route, devices))
    };
    settings
        .last_routes
        .get(uid)
        .and_then(|id| route_with_id(&settings.routes, id))
        .filter(fits)
        .or_else(|| settings.routes.iter().find(fits))
}

pub(super) fn route_with_id<'a>(routes: &'a [StoredRoute], id: &str) -> Option<&'a StoredRoute> {
    routes.iter().find(|route| route.id == id)
}

/// The system or another app may have switched the output since Neutrafi did.
/// The route in use is then one of that output's routes, or none. Runs before
/// a change, never after it: the system can still report the old output then.
pub(super) fn follow_output_in_use(settings: &mut DeviceSettings, uid: &str) {
    let active = settings
        .active_route_id
        .as_deref()
        .and_then(|id| route_with_id(&settings.routes, id))
        .filter(|route| route.device_id == uid)
        .or_else(|| route_of_output(settings, &[], uid));
    settings.active_route_id = active.map(|route| route.id.clone());
}

/// Settle the route in use on the output it is on, or else on the one that
/// plays. The last route of an output changes only when the user takes another
/// one: a stand-in for lost channels must not replace it.
pub(super) fn settle_route_in_use(
    settings: &mut DeviceSettings,
    devices: &[AudioDevice],
    playing: Option<&str>,
) {
    // A deleted route, or one that was moved to another device.
    let routes = &settings.routes;
    settings
        .last_routes
        .retain(|uid, id| route_with_id(routes, id).is_some_and(|route| route.device_id == *uid));
    let active = settings
        .active_route_id
        .as_deref()
        .and_then(|id| route_with_id(&settings.routes, id))
        .filter(|route| !route_unavailable(route, devices))
        .map(|route| route.device_id.as_str())
        .or(playing)
        .and_then(|uid| route_of_output(settings, devices, uid))
        .cloned();
    settings.active_route_id = active.as_ref().map(|route| route.id.clone());
    if let Some(route) = active {
        settings
            .last_routes
            .entry(route.device_id)
            .or_insert(route.id);
    }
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

/// Give an output its first route. One with a single channel, such as a headset
/// during a call, plays without a route.
pub(super) fn seed_route_for_device(settings: &mut DeviceSettings, device: &AudioDevice) {
    if device.output_channels < 2
        || settings
            .routes
            .iter()
            .any(|route| route.device_id == device.uid)
    {
        return;
    }
    let id = unique_id(
        "route",
        &device.uid,
        settings.routes.iter().map(|r| r.id.clone()),
    );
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

/// Hands the routes to the live chain while the output that plays keeps its own.
pub(super) type RoutesFirst<'a> = &'a dyn Fn(BTreeMap<String, nf_live::Route>);

/// Make `uid` the default output once its route is in place. On Windows an app
/// can play there already, and would hear the earlier route for a moment.
pub(super) fn switch_output(
    service: &DeviceService,
    settings: &DeviceSettings,
    devices: &[AudioDevice],
    uid: &str,
    routes_first: RoutesFirst,
) -> Result<(), CommandError> {
    let backend = service.backend();
    if backend.default_output_uid().ok().flatten().as_deref() != Some(uid) {
        routes_first(routes_in_use::of(settings, devices));
    }
    backend.set_default_output(uid)?;
    Ok(())
}

pub(super) fn apply_route_id(
    service: &DeviceService,
    settings: &mut DeviceSettings,
    route_id: &str,
    routes_first: RoutesFirst,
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
            format!(
                "{} Rebind this route first.",
                why_unavailable(&route, &devices)
            ),
        ));
    }
    settings.active_route_id = Some(route.id.clone());
    settings
        .last_routes
        .insert(route.device_id.clone(), route.id);
    switch_output(service, settings, &devices, &route.device_id, routes_first)
}
