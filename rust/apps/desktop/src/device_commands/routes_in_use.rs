//! What the live chain needs to know of the saved routes: the one in use of
//! every output.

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
