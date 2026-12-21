//! Application streams. While Neutrafi runs, every PCM stream that is pinned to
//! another output moves to Neutrafi, the way `pactl move-sink-input` moves it
//! under pipewire-pulse: its `target.object` in the `default` metadata. On stop
//! each goes back to what it was. Encoded bitstreams stay on their device.

use super::State;
use crate::format::Kind;
use crate::graph::{points_elsewhere, points_to_neutrafi};
use crate::{restore, LinuxAudioError};

/// The metadata type pipewire-pulse writes with a sink serial.
const SERIAL_TYPE: &str = "Spa:Id";

/// What one moved stream had before, the value Neutrafi wrote for it, and
/// whether the user has since moved it somewhere else.
pub struct Moved {
    previous: Option<(String, String)>,
    written: String,
    name: String,
    released: bool,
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
        let elsewhere = {
            let graph = self.graph.borrow();
            graph
                .target(id)
                .is_some_and(|(_, value)| points_elsewhere(value, graph.neutrafi_serial()))
        };
        let release_changed = self
            .moves
            .get(&id)
            .is_some_and(|moved| moved.released != elsewhere);
        if release_changed {
            if let Some(moved) = self.moves.get_mut(&id) {
                moved.released = elsewhere;
            }
            if let Err(err) = self.save_restore() {
                tracing::warn!(%err, "could not update the restore file");
            }
        }
        match step(kind, pinned, self.moves.contains_key(&id)) {
            Step::Move => self.move_stream(id),
            Step::Restore => self.restore_stream(id),
            Step::Keep => {}
        }
    }

    /// A stream went away: forget it, there is nothing to put back.
    pub(super) fn forget(&mut self, id: u32) {
        if self.moves.remove(&id).is_some() {
            if let Err(err) = self.save_restore() {
                tracing::warn!(%err, "could not update the restore file");
            }
        }
    }

    /// Writes the default and the pins the engine still owns before the
    /// change they undo. Atomic, on the loop thread only.
    pub(super) fn save_restore(&self) -> Result<(), LinuxAudioError> {
        let pins = self
            .moves
            .iter()
            .filter(|(_, moved)| !moved.released)
            .map(|(&node, moved)| restore::Pin {
                node,
                name: moved.name.clone(),
                previous: moved.previous.clone(),
            })
            .collect();
        restore::write(
            &self.restore_file,
            &restore::Saved {
                previous: self.previous.clone(),
                pins,
            },
        )
    }

    /// Pins stream `id` to Neutrafi, remembering its previous target. Waits
    /// until the Neutrafi sink has a serial, which the graph learns on add.
    fn move_stream(&mut self, id: u32) {
        let (serial, previous, name) = {
            let graph = self.graph.borrow();
            let Some(serial) = graph.neutrafi_serial() else {
                return;
            };
            (
                serial.to_string(),
                graph.target(id).cloned(),
                graph.stream_name(id).unwrap_or_default().to_owned(),
            )
        };
        self.moves.insert(
            id,
            Moved {
                previous,
                written: serial.clone(),
                name,
                released: false,
            },
        );
        if let Err(err) = self.save_restore() {
            self.moves.remove(&id);
            tracing::warn!(%err, id, "could not save the restore file; stream stays put");
            return;
        }
        match self.defaults.write_target(id, Some((SERIAL_TYPE, &serial))) {
            Ok(()) => {}
            Err(err) => {
                self.moves.remove(&id);
                let _ = self.save_restore();
                tracing::warn!(%err, id, "could not move a stream to neutrafi");
            }
        }
    }

    /// True while this stream's `target.object` still points at Neutrafi.
    pub(super) fn still_ours(&self, id: u32) -> bool {
        let graph = self.graph.borrow();
        graph
            .target(id)
            .is_some_and(|(_, value)| points_to_neutrafi(value, graph.neutrafi_serial()))
    }

    /// Number of streams the engine still moved into Neutrafi.
    pub(super) fn moved_count(&self) -> usize {
        self.moves.values().filter(|moved| !moved.released).count()
    }

    /// Puts a moved stream back on its previous target, or clears the key
    /// when it had none. A stream the user moved elsewhere while the session
    /// ran keeps that choice: only a stream still pointing at Neutrafi is
    /// ours to restore.
    pub(super) fn restore_stream(&mut self, id: u32) {
        if !self.moves.contains_key(&id) {
            return;
        }
        if !self.still_ours(id) {
            self.moves.remove(&id);
            if let Err(err) = self.save_restore() {
                tracing::warn!(%err, "could not update the restore file");
            }
            return;
        }
        let previous = self
            .moves
            .get(&id)
            .and_then(|moved| moved.previous.as_ref())
            .map(|(ty, value)| (ty.as_str(), value.as_str()));
        if let Err(err) = self.defaults.write_target(id, previous) {
            tracing::warn!(%err, id, "could not put a stream back");
            return;
        }
        self.moves.remove(&id);
        if let Err(err) = self.save_restore() {
            tracing::warn!(%err, "could not update the restore file");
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
            if moved.released {
                continue;
            }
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
