//! Application streams. While Neutrafi runs, every PCM stream that is pinned to
//! another output moves to Neutrafi, the way `pactl move-sink-input` moves it
//! under pipewire-pulse: its `target.object` in the `default` metadata. On stop
//! each goes back to what it was. Encoded bitstreams stay on their device.

use super::State;
use crate::format::Kind;
use crate::graph::{points_elsewhere, points_to_neutrafi};

/// The metadata type pipewire-pulse writes with a sink serial.
const SERIAL_TYPE: &str = "Spa:Id";

/// What one moved stream had before, and the value Neutrafi wrote for it.
pub struct Moved {
    previous: Option<(String, String)>,
    written: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Move,
    Restore,
    Keep,
}

/// What to do with one stream: a PCM stream pinned to another output moves; a
/// moved stream that turns out encoded comes back; anything else stays.
pub fn step(kind: Option<Kind>, pinned_elsewhere: bool, moved: bool) -> Step {
    match (kind, pinned_elsewhere, moved) {
        (Some(Kind::Encoded), _, true) => Step::Restore,
        (Some(Kind::Pcm), true, false) => Step::Move,
        _ => Step::Keep,
    }
}

impl State {
    /// Brings every stream in line with [`step`].
    pub(super) fn reconcile_all(&mut self) {
        let ids: Vec<u32> = self.graph.borrow().streams().collect();
        for id in ids {
            self.reconcile(id);
        }
    }

    pub(super) fn reconcile(&mut self, id: u32) {
        if !self.live || self.stopping || self.recovering {
            return;
        }
        let (kind, pinned) = {
            let graph = self.graph.borrow();
            if !graph.has_stream(id) {
                return;
            }
            let pinned = graph
                .target(id)
                .is_some_and(|(_, value)| points_elsewhere(value, graph.neutrafi_serial()));
            (graph.format(id), pinned)
        };
        match step(kind, pinned, self.moves.contains_key(&id)) {
            Step::Move => self.move_stream(id),
            Step::Restore => self.restore_stream(id),
            Step::Keep => {}
        }
    }

    /// A stream went away: forget it, there is nothing to put back.
    pub(super) fn forget(&mut self, id: u32) {
        self.moves.remove(&id);
    }

    /// Pins stream `id` to Neutrafi, remembering its previous target. Waits
    /// until the Neutrafi sink has a serial, which the graph learns on add.
    fn move_stream(&mut self, id: u32) {
        let (serial, previous) = {
            let graph = self.graph.borrow();
            let Some(serial) = graph.neutrafi_serial() else {
                return;
            };
            (serial.to_string(), graph.target(id).cloned())
        };
        match self.defaults.write_target(id, Some((SERIAL_TYPE, &serial))) {
            Ok(()) => {
                self.moves.insert(
                    id,
                    Moved {
                        previous,
                        written: serial,
                    },
                );
            }
            Err(err) => tracing::warn!(%err, id, "could not move a stream to neutrafi"),
        }
    }

    /// True while this stream's `target.object` still points at Neutrafi.
    pub(super) fn still_ours(&self, id: u32) -> bool {
        let graph = self.graph.borrow();
        graph
            .target(id)
            .is_some_and(|(_, value)| points_to_neutrafi(value, graph.neutrafi_serial()))
    }

    /// Puts a moved stream back on its previous target, or clears the key
    /// when it had none. A stream the user moved elsewhere while the session
    /// ran keeps that choice: only a stream still pointing at Neutrafi is
    /// ours to restore.
    pub(super) fn restore_stream(&mut self, id: u32) {
        let Some(moved) = self.moves.remove(&id) else {
            return;
        };
        if !self.still_ours(id) {
            return;
        }
        let previous = moved
            .previous
            .as_ref()
            .map(|(ty, value)| (ty.as_str(), value.as_str()));
        if let Err(err) = self.defaults.write_target(id, previous) {
            tracing::warn!(%err, id, "could not put a stream back");
        }
    }

    /// After the session manager restarts its metadata is empty: pins the moved
    /// streams to Neutrafi again. Their remembered previous targets stay.
    pub(super) fn reapply_moves(&mut self) {
        let Some(serial) = self.graph.borrow().neutrafi_serial() else {
            return;
        };
        let serial = serial.to_string();
        for (id, moved) in &mut self.moves {
            moved.written.clone_from(&serial);
            if let Err(err) = self
                .defaults
                .write_target(*id, Some((SERIAL_TYPE, &serial)))
            {
                tracing::warn!(%err, id, "could not move a stream again");
            }
        }
    }
}

#[cfg(test)]
mod tests;
