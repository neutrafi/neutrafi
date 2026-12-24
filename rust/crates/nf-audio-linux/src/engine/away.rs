//! An output that goes away for a moment gets the sound back. A restart of the
//! session manager makes every device again, one after the other, and a
//! Bluetooth headset is gone for about a second while it changes its profile.
//! WirePlumber waits 2 s for such a headset too (`linking/rescan.lua`).

use super::State;
use crate::graph::choose_target;
use std::time::{Duration, Instant};

/// How long an output may be away and still get the sound back.
const RETURN_WINDOW: Duration = Duration::from_secs(5);
/// How long nothing plays while the output probably comes back at once.
const HOLD: Duration = Duration::from_secs(2);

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
            .filter(|name| self.graph.borrow().sink(name).is_none());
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
            .filter(|name| self.graph.borrow().sink(name).is_some());
        if back.is_some() {
            self.set_away(None);
            self.retarget(back);
        } else if self.target.is_none() && !self.holding() {
            let next = choose_target(&self.graph.borrow(), self.previous.clone());
            self.retarget(next);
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

    /// How long the engine may sleep while nothing happens.
    pub(super) fn hold_left(&self) -> Option<Duration> {
        let until = self.away.as_ref()?.hold_until?;
        (!self.stopping).then(|| until.saturating_duration_since(Instant::now()))
    }

    /// Ends a wait that took too long. The output can still get the sound back
    /// until the return window ends.
    pub(super) fn end_hold_when_due(&mut self) {
        if self.hold_left() != Some(Duration::ZERO) {
            return;
        }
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
