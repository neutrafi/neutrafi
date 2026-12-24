//! Whether a sink's device is plugged in. Some ALSA profiles show every output
//! of a card as a sink, also the HDMI port without a monitor. The routes of the
//! card say which of them is connected. WirePlumber never makes a sink without
//! an available route the default (`haveAvailableRoutes` in its scripts), and
//! the rule here is the same one.

use pipewire::spa::param::ParamType;
use pipewire::spa::pod::deserialize::PodDeserializer;
use pipewire::spa::pod::{Value, ValueArray};
use pipewire::spa::sys;
use pipewire::spa::utils::Id;

/// The params a device lists its routes with: the ones in use, and all of them.
pub const PARAMS: [ParamType; 2] = [ParamType::Route, ParamType::EnumRoute];

/// One route of a card, such as its HDMI port.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    /// The devices of the card's profile that this route leads to. For a route
    /// in use that is one device.
    devices: Vec<i32>,
    /// False only when the card says that nothing is plugged in. Many cards
    /// cannot tell, and say "unknown".
    available: bool,
}

/// One list of routes and the answer it came with.
#[derive(Debug, Default)]
struct List {
    seq: i32,
    routes: Vec<Route>,
}

/// The routes of one card.
#[derive(Debug, Default)]
pub struct Routes {
    active: List,
    all: List,
}

impl Routes {
    /// Stores one route that the device sent in answer `seq`. The first route of
    /// another answer replaces the list.
    pub fn note(&mut self, seq: i32, kind: ParamType, pod: &[u8]) {
        let list = match kind {
            ParamType::Route => &mut self.active,
            ParamType::EnumRoute => &mut self.all,
            _ => return,
        };
        if list.seq != seq {
            *list = List {
                seq,
                routes: Vec::new(),
            };
        }
        list.routes.extend(read(kind, pod));
    }

    /// Whether the sink on `device` of the card's profile can be heard: its
    /// route in use decides, then any route that leads to it. A sink without a
    /// route counts as available.
    pub fn available(&self, device: i32) -> bool {
        let leads_there = |route: &&Route| route.devices.contains(&device);
        if let Some(route) = self.active.routes.iter().find(leads_there) {
            return route.available;
        }
        let mut routes = self.all.routes.iter().filter(leads_there).peekable();
        routes.peek().is_none() || routes.any(|route| route.available)
    }
}

/// Reads a `Route` or `EnumRoute` object. `None` for anything else.
fn read(kind: ParamType, pod: &[u8]) -> Option<Route> {
    let (_, value) = PodDeserializer::deserialize_any_from(pod).ok()?;
    let Value::Object(object) = value else {
        return None;
    };
    let mut route = Route {
        devices: Vec::new(),
        available: true,
    };
    for property in object.properties {
        match (property.key, property.value) {
            (sys::SPA_PARAM_ROUTE_device, Value::Int(device)) if kind == ParamType::Route => {
                route.devices = vec![device];
            }
            (sys::SPA_PARAM_ROUTE_devices, Value::ValueArray(ValueArray::Int(devices)))
                if kind == ParamType::EnumRoute =>
            {
                route.devices = devices;
            }
            (sys::SPA_PARAM_ROUTE_available, Value::Id(Id(available))) => {
                route.available = available != sys::SPA_PARAM_AVAILABILITY_no;
            }
            _ => {}
        }
    }
    Some(route)
}

#[cfg(test)]
pub mod tests;
