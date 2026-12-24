//! Application streams. While Neutrafi runs, every PCM stream that is pinned to
//! another output moves to Neutrafi, the way `pactl move-sink-input` moves it
//! under pipewire-pulse: its `target.object` in the `default` metadata. On stop
//! each goes back to what it was. Encoded bitstreams stay on their device.
//!
//! The session manager saves the output of each app by the app's name, and gives
//! it to the app when it opens again. It goes on saving the user's output, not
//! Neutrafi: see [`crate::conn::Defaults::write_target`].

use super::away::RETURN_WINDOW;
use super::State;
use crate::format::Kind;
use crate::graph::{base_name, points_to_neutrafi, SinkEntry, Target};
use crate::{restore, LinuxAudioError};

/// The metadata type pipewire-pulse writes with a sink serial.
const SERIAL_TYPE: &str = "Spa:Id";

/// What one moved stream had before, and whether the user has since moved it
/// somewhere else.
pub struct Moved {
    previous: Option<Target>,
    /// Base name of the sink it was pinned to.
    sink: String,
    name: String,
    released: bool,
}

/// The target that puts a stream back on `sink`. `previous` is the `target.object`
/// it had. A sink that went away and came back has another serial since then.
pub fn target_on(sink: &SinkEntry, previous: Option<&Target>) -> Option<Target> {
    let (ty, value) = previous?;
    let is_serial = value.trim().parse::<u64>().is_ok();
    let serial = sink.serial.filter(|_| is_serial);
    let value = serial.map_or_else(|| value.clone(), |serial| serial.to_string());
    Some((ty.clone(), value))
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
        let (kind, elsewhere) = {
            let graph = self.graph.borrow();
            if !graph.has_stream(id) {
                return;
            }
            (graph.format(id), graph.pinned_elsewhere(id))
        };
        if elsewhere && self.manager_restored(id) {
            return self.reapply_moves();
        }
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
        match step(kind, elsewhere, self.moves.contains_key(&id)) {
            Step::Move => self.move_stream(id),
            Step::Restore => self.restore_stream(id),
            Step::Keep => {}
        }
    }

    /// The user removed the pin of a moved stream. The older key would now take
    /// it back to the old output.
    pub(super) fn follow_default(&mut self, id: u32) {
        if self.recovering || !self.moves.contains_key(&id) {
            return;
        }
        if let Err(err) = self.write_target(id, None, None) {
            tracing::warn!(%err, id, "could not let a stream follow the default");
        }
        self.forget(id);
    }

    /// Whether a moved stream is on its old output again because the session
    /// manager has just started: it gives each app the output that it saved.
    fn manager_restored(&self, id: u32) -> bool {
        let fresh = self
            .reclaimed_at
            .is_some_and(|at| at.elapsed() < RETURN_WINDOW);
        let graph = self.graph.borrow();
        let sink = graph.pinned_sink(id).map(|sink| base_name(&sink.name));
        fresh
            && self
                .moves
                .get(&id)
                .is_some_and(|moved| !moved.released && sink == Some(moved.sink.as_str()))
    }

    /// Writes the target of a stream and notes it at once. The echo comes later,
    /// and until then the old target would look like a new choice of the user.
    fn write_target(
        &self,
        id: u32,
        target: Option<Target>,
        saved: Option<u32>,
    ) -> Result<(), LinuxAudioError> {
        let written = target
            .as_ref()
            .map(|(ty, value)| (ty.as_str(), value.as_str()));
        self.defaults.write_target(id, written, saved)?;
        let mut graph = self.graph.borrow_mut();
        graph.set_target(id, target);
        graph.set_target_node(id, saved.map(|sink| sink.to_string()).as_deref());
        Ok(())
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
    /// change they undo. During a stop the file stays as it is: see
    /// `State::finish_stop`.
    pub(super) fn save_restore(&self) -> Result<(), LinuxAudioError> {
        if self.stopping {
            return Ok(());
        }
        self.write_restore()
    }

    /// Atomic, on the loop thread only.
    pub(super) fn write_restore(&self) -> Result<(), LinuxAudioError> {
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
        let (serial, moved, saved) = {
            let graph = self.graph.borrow();
            let (Some(serial), Some(sink)) = (graph.neutrafi_serial(), graph.pinned_sink(id))
            else {
                return;
            };
            let moved = Moved {
                previous: graph.target(id).cloned(),
                sink: base_name(&sink.name).to_owned(),
                name: graph.stream_name(id).unwrap_or_default().to_owned(),
                released: false,
            };
            (serial, moved, sink.id)
        };
        self.moves.insert(id, moved);
        if let Err(err) = self.save_restore() {
            self.moves.remove(&id);
            tracing::warn!(%err, id, "could not save the restore file; stream stays put");
            return;
        }
        let target = (SERIAL_TYPE.to_owned(), serial.to_string());
        match self.write_target(id, Some(target), Some(saved)) {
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
        // While that sink is away the stream plays on the default, and the session
        // manager still has the sink saved for the app. A write would undo that.
        let old = self.moves.get(&id).and_then(|moved| {
            let graph = self.graph.borrow();
            let sink = graph.sink(&moved.sink)?;
            Some((target_on(sink, moved.previous.as_ref()), sink.id))
        });
        if let Some((target, saved)) = old {
            if let Err(err) = self.write_target(id, target, Some(saved)) {
                tracing::warn!(%err, id, "could not put a stream back");
                return;
            }
        }
        self.moves.remove(&id);
        if let Err(err) = self.save_restore() {
            tracing::warn!(%err, "could not update the restore file");
        }
    }

    /// Pins the moved streams to Neutrafi again: after a restart of the session
    /// manager, whose metadata is empty then, and when an output appears that the
    /// session manager may have to save for one of them.
    pub(super) fn reapply_moves(&mut self) {
        let Some(serial) = self.graph.borrow().neutrafi_serial() else {
            return;
        };
        for (&id, moved) in self.moves.iter().filter(|(_, moved)| !moved.released) {
            let saved = self.graph.borrow().sink(&moved.sink).map(|sink| sink.id);
            let target = (SERIAL_TYPE.to_owned(), serial.to_string());
            if let Err(err) = self.write_target(id, Some(target), saved) {
                tracing::warn!(%err, id, "could not move a stream again");
            }
        }
    }
}

#[cfg(test)]
mod tests;
