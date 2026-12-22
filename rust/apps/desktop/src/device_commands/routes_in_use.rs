//! What the live chain needs to know of the saved routes: the one in use of
//! every output. And what the user must know when that one cannot play.

use super::{route_of_output, AudioDevice, BTreeMap, DeviceSettings, OutputsState, StoredRoute};
use nf_live::{Route, RouteMode};

fn live_route(route: &StoredRoute) -> Route {
    let channel = |saved: u32| u16::try_from(saved.saturating_sub(1)).unwrap_or(u16::MAX);
    Route {
        channels: [channel(route.left_channel), channel(route.right_channel)],
        mode: match route.mode.as_str() {
            "swap" => RouteMode::Swap,
            "mono" => RouteMode::Mono,
            "left" => RouteMode::Left,
            "right" => RouteMode::Right,
            _ => RouteMode::Stereo,
        },
        trim_db: route.trim_db as f32,
        balance: route.balance.clamp(-50, 50) as i8,
    }
}

/// The route in use of every output that has one, by device uid.
pub(super) fn of(settings: &DeviceSettings, devices: &[AudioDevice]) -> BTreeMap<String, Route> {
    settings
        .routes
        .iter()
        .filter_map(|route| route_of_output(settings, devices, &route.device_id))
        .map(|route| (route.device_id.clone(), live_route(route)))
        .collect()
}

/// What to tell the user when the output in use no longer has the channels of
/// the route it was used with last: the sound now comes from other speakers.
/// `before` is the route that was in use until now, so it is said once. A device
/// with one channel has no other speakers.
pub(super) fn lost_channels(
    before: Option<&str>,
    settings: &DeviceSettings,
    state: &OutputsState,
) -> Option<String> {
    let now = state.active_route_id.as_deref();
    if now == before {
        return None;
    }
    let find = |id: &str| state.routes.iter().find(|route| route.id == id);
    let playing = now.and_then(find);
    // The system can still name the old output just after a change.
    let output = playing
        .map(|route| &route.device_id)
        .or(state.active_output_id.as_ref())?;
    let lost = settings
        .last_routes
        .get(output)
        .and_then(|id| find(id))
        .filter(|route| route.unavailable)?;
    let device = state
        .devices
        .iter()
        .find(|device| device.id == *output && device.connected && device.channels >= 2)?;
    let now = playing.map_or("channels 1 and 2", |route| route.name.as_str());
    Some(format!(
        "{} has {} channels now, so {} cannot play. Now playing through {now}.",
        device.name, device.channels, lost.name
    ))
}
