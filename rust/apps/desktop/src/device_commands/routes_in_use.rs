//! What the live chain needs to know of the saved routes: the one in use of
//! every output. And what the user must know when that one cannot play.

use super::{BTreeMap, OutputsState, UiRoute};
use nf_live::{Route, RouteMode};

fn live_route(route: &UiRoute) -> Route {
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

/// By device uid: the active route on its own device, and on every other one the
/// first route it can play, which is the one it gets when the system moves there.
/// A device that is not connected keeps its route for its return.
pub(super) fn of(state: &OutputsState) -> BTreeMap<String, Route> {
    let connected = |uid: &str| {
        state
            .devices
            .iter()
            .any(|device| device.kind == "output" && device.connected && device.id == uid)
    };
    let mut routes = BTreeMap::new();
    for route in &state.routes {
        if route.unavailable && connected(&route.device_id) {
            continue;
        }
        if state.active_route_id.as_deref() == Some(route.id.as_str()) {
            routes.insert(route.device_id.clone(), live_route(route));
        } else {
            routes
                .entry(route.device_id.clone())
                .or_insert_with(|| live_route(route));
        }
    }
    routes
}

/// What to tell the user when the output in use no longer has the channels of
/// its route: the sound now comes from other speakers. `before` is the route
/// that was in use. A device with one channel has no other speakers.
pub(super) fn lost_channels(before: Option<&str>, state: &OutputsState) -> Option<String> {
    let find = |id: Option<&str>| {
        state
            .routes
            .iter()
            .find(|route| Some(route.id.as_str()) == id)
    };
    let lost = find(before).filter(|route| route.unavailable)?;
    let device = state.devices.iter().find(|device| {
        device.id == lost.device_id
            && device.connected
            && device.channels >= 2
            && state.active_output_id.as_deref() == Some(device.id.as_str())
    })?;
    let now = find(state.active_route_id.as_deref())
        .map_or("channels 1 and 2", |route| route.name.as_str());
    Some(format!(
        "{} has {} channels now, so {} cannot play. Now playing through {now}.",
        device.name, device.channels, lost.name
    ))
}
