//! How each output is used: the channels, the mode, the trim and the balance of
//! its route. The Outputs page owns the routes; the control keeps the one in use
//! of every output, so an output that starts to play brings its own.

use super::{BTreeMap, CorrectionControl};
use nf_live::Route;

impl CorrectionControl {
    /// The route of any output. One without a route, or a group, is used plain.
    pub fn route_of(&self, output: &str) -> Route {
        self.routes.get(output).copied().unwrap_or_default()
    }

    /// Whether any output has a route that changes the sound.
    pub fn has_route(&self) -> bool {
        self.routes.values().any(|route| !route.is_plain())
    }

    /// Take over the route in use of every output, by device uid. `in_use` is
    /// the output the system uses now. While another one still plays, that one
    /// keeps its route until the sound has left it. Returns whether any route
    /// changed.
    pub fn set_routes(&mut self, routes: BTreeMap<String, Route>, in_use: Option<&str>) -> bool {
        let changed = routes != self.routes;
        self.routes = routes;
        if in_use == Some(self.output.as_str()) {
            self.play_route();
        }
        if changed {
            // An app can play on any output, and each has its own route.
            self.sound_changed(None);
        }
        changed
    }

    /// A sweep that checks the Correction plays on the channels of the route and
    /// leaves out the rest: it measures one speaker at a time, at one level.
    pub fn set_checking(&mut self, checking: bool) {
        self.checking = checking;
        self.play_route();
    }

    /// Hand the route of the output that plays to the live chain.
    pub(super) fn play_route(&self) {
        let mut route = self.route_of(&self.output);
        if self.checking {
            route = Route {
                channels: route.channels,
                ..Route::default()
            };
        }
        if self.route.get() != route {
            self.route.set(route);
            self.publish_live_params();
        }
    }
}

#[cfg(test)]
mod tests;
