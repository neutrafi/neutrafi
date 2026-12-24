//! An output that goes away for a moment gets the sound back. A restart of the
//! session manager makes every device again, one after the other, and a
//! Bluetooth headset is gone for about a second while it changes its profile.
//! WirePlumber waits 2 s for such a headset too (`linking/rescan.lua`). An output
//! that is unplugged from a card counts as gone, also when its sink stays.
//!
//! The times here are kept as deadlines, which the loop of the session thread
//! looks at. Nothing blocks it.

use super::State;
use crate::graph::choose_target;
use std::time::{Duration, Instant};

/// How long an output may be away and still get the sound back.
pub(super) const RETURN_WINDOW: Duration = Duration::from_secs(5);
/// How long nothing plays while the output probably comes back at once. A bit
/// longer than the WirePlumber of Ubuntu 24.04 links no other output.
const HOLD: Duration = Duration::from_millis(2200);
/// How long the engine waits before it acts on the routes of a card. A card says
/// "not plugged in" for a moment while it changes between two of its own ports.
const ROUTES_SETTLE: Duration = Duration::from_millis(300);

/// The output that was in use when it went away.
pub(super) struct Away {
    name: String,
    since: Instant,
    /// Nothing plays elsewhere before this time.
    hold_until: Option<Instant>,
}

impl Away {
    fn new(name: String, hold: bool) -> Self {
        let since = Instant::now();
        Self {
            name,
            since,
            hold_until: hold.then(|| since + HOLD),
        }
    }
}

impl State {
    /// The output in use went away. The sound moves on at once, except when a
    /// Bluetooth device left: that one gets a moment to come back.
    pub(super) fn target_removed(&mut self, name: String, bluetooth: bool) {
        self.note_away(name, bluetooth && self.live);
        self.disconnect_playback();
        self.look_for_output();
    }

    /// The session manager went away, and its devices go with it.
    pub(super) fn manager_gone(&mut self) {
        if let Some(target) = self.target.clone() {
            self.note_away(target, false);
        }
    }

    /// Remembers the output that was in use. An output that may still return
    /// stays remembered: the sound was elsewhere only until then.
    fn note_away(&mut self, name: String, hold: bool) {
        if !self.may_return() {
            self.set_away(Some(Away::new(name, hold)));
        }
    }

    /// The output to play on after a restart of the session manager, or `None`
    /// while the one from before the restart is not there yet.
    pub(super) fn target_after_restart(&mut self) -> Option<String> {
        let wanted = self
            .away
            .take()
            .map(|away| away.name)
            .or_else(|| self.target.clone())
            .or_else(|| self.previous.clone());
        let missing = wanted
            .clone()
            .filter(|name| !self.graph.borrow().has_usable(name));
        self.set_away(missing.map(|name| Away::new(name, true)));
        if self.away.is_some() {
            return None;
        }
        choose_target(&self.graph.borrow(), wanted)
    }

    /// Goes back to the output that was away, once it is there again. Without
    /// any output, takes the best one there is, unless the engine still waits.
    pub(super) fn look_for_output(&mut self) {
        let back = self
            .away
            .as_ref()
            .filter(|_| self.may_return())
            .map(|away| away.name.clone())
            .filter(|name| self.graph.borrow().has_usable(name));
        if back.is_some() {
            self.set_away(None);
            self.retarget(back);
        } else if self.target.is_none() && !self.holding() {
            let next = choose_target(&self.graph.borrow(), self.previous.clone());
            self.retarget(next);
        }
    }

    /// The user chose an output. One that is not plugged in gets the sound when
    /// that happens soon; until then the sound stays where it is.
    pub(super) fn play_choice(&mut self, name: String) {
        if self.graph.borrow().has_usable(&name) {
            self.set_away(None);
            self.retarget(Some(name));
        } else {
            self.set_away(Some(Away::new(name, false)));
        }
    }

    pub(super) fn routes_changed(&mut self) {
        self.routes_at
            .get_or_insert_with(|| Instant::now() + ROUTES_SETTLE);
    }

    /// Something was plugged in or out. An output that is not plugged in any
    /// more counts as gone, unless there is no other one.
    fn check_routes(&mut self) {
        self.routes_at = None;
        if self.recovering {
            return self.routes_changed();
        }
        let unplugged = self.target.clone().filter(|name| {
            let graph = self.graph.borrow();
            !graph.has_usable(name)
                && choose_target(&graph, self.previous.clone()).as_ref() != Some(name)
        });
        match unplugged {
            Some(name) => self.target_removed(name, false),
            None => self.look_for_output(),
        }
    }

    fn may_return(&self) -> bool {
        self.away
            .as_ref()
            .is_some_and(|away| away.since.elapsed() < RETURN_WINDOW)
    }

    fn holding(&self) -> bool {
        self.away
            .as_ref()
            .is_some_and(|away| away.hold_until.is_some())
    }

    /// `None` when nobody waits for an output any more: it is back, or the
    /// user chose another one.
    pub(super) fn set_away(&mut self, away: Option<Away>) {
        self.away = away;
        crate::measurement::live::set_waits(self.holding());
    }

    /// When the engine has to act although nothing happens.
    pub(super) fn next_deadline(&self) -> Option<Instant> {
        if self.stopping {
            return self.stop_by;
        }
        let hold = self.away.as_ref().and_then(|away| away.hold_until);
        let next = [hold, self.relink_at, self.routes_at];
        next.into_iter().flatten().min()
    }

    pub(super) fn act_on_deadlines(&mut self) {
        let due = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
        if self.stopping {
            if due(self.stop_by) {
                tracing::warn!("PipeWire did not answer the stop");
                self.stopped.set(true);
            }
            return;
        }
        if due(self.away.as_ref().and_then(|away| away.hold_until)) {
            self.end_hold();
        }
        if due(self.routes_at) {
            self.check_routes();
        }
        if due(self.relink_at) {
            self.retarget(self.target.clone());
        }
    }

    /// Ends a wait that took too long. The output can still get the sound back
    /// until the return window ends.
    fn end_hold(&mut self) {
        let away = self.away.take().map(|away| Away {
            hold_until: None,
            ..away
        });
        self.set_away(away);
        if !self.recovering {
            self.look_for_output();
        }
    }
}
