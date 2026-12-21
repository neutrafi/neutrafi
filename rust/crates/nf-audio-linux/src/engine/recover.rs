//! Restart recovery for a new session manager. The old manager is gone, so
//! its links are gone too. On WirePlumber 0.4 an existing stream or device
//! that already has ports and the same routed format never finishes item
//! activation, so the engine reconnects its own streams to get fresh nodes.
//! App streams keep their nodes; their pins are written to the new metadata
//! once the new Neutrafi sink exists.

use super::State;
use crate::graph::choose_target;
use crate::streams::{capture_flags, connect_with_format};
use crate::SINK_NODE_NAME;
use pipewire::spa::utils::Direction;
use pipewire::stream::{Stream, StreamState};

impl State {
    /// After a restart of the session manager: reconnect the engine's own
    /// streams, then wait for the new capture stream before writing the
    /// default and the app moves into the new metadata. The restore file
    /// keeps the output the user had before the takeover.
    pub(super) fn reclaim(&mut self) {
        if self.stopping {
            return;
        }
        self.recovering = true;
        let target = {
            let graph = self.graph.borrow();
            self.target
                .as_ref()
                .filter(|name| graph.sink(name).is_some())
                .cloned()
                .or_else(|| choose_target(&graph, self.previous.clone()))
        };
        self.disconnect_playback();
        self.volume_rewrite = true;
        self.volume.borrow_mut().begin_settle();
        if let Some(target) = target {
            if let Err(err) = self.connect_playback(&target) {
                tracing::warn!(%err, "could not reconnect the output after a session manager restart");
            }
        }
        if let Some(capture) = &self.capture {
            let _ = capture.disconnect();
            if let Err(err) =
                connect_with_format(capture, Direction::Input, capture_flags(), self.rate)
            {
                tracing::warn!(%err, "could not reconnect the sink after a session manager restart");
            }
        }
        self.pending_reclaim = true;
    }

    /// The reconnected capture stream has a node again. Publish the default
    /// and the app moves in the new metadata, then check the streams.
    pub(super) fn on_capture_state(&mut self, stream: &Stream, new: StreamState) {
        if matches!(new, StreamState::Paused | StreamState::Streaming) && self.pending_reclaim {
            self.finish_reclaim();
        }
        if matches!(new, StreamState::Streaming) && self.volume_rewrite {
            self.volume_rewrite = false;
            self.volume.borrow_mut().end_settle(stream);
        }
    }

    fn finish_reclaim(&mut self) {
        self.pending_reclaim = false;
        self.recovering = false;
        if self.stopping {
            return;
        }
        if self.graph.borrow().configured_name().as_deref() != Some(SINK_NODE_NAME) {
            let neutrafi = self.graph.borrow().full_name(SINK_NODE_NAME);
            if let Err(err) = self.defaults.write_configured(Some(&neutrafi)) {
                tracing::warn!(%err, "could not make neutrafi the default again");
            }
        }
        self.reapply_moves();
        self.reconcile_all();
        self.publish_streams();
    }
}
