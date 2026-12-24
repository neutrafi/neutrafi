//! Restart recovery for a new session manager. The old manager is gone, so
//! its links are gone too. On WirePlumber 0.4 an existing stream or device
//! that already has ports and the same routed format never finishes item
//! activation, so the engine reconnects its own streams to get fresh nodes.
//! App streams keep their nodes; their pins are written to the new metadata
//! once the new Neutrafi sink exists.
//!
//! When PipeWire itself goes away the session ends: its connection is gone.

use super::{State, Watch};
use crate::conn::Conn;
use crate::streams::{capture_flags, connect_with_format};
use crate::{LinuxAudioError, SINK_NODE_NAME};
use pipewire::core::{Listener as CoreListener, PW_ID_CORE};
use pipewire::spa::utils::Direction;
use pipewire::stream::{Stream, StreamState};
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Ends the session when the connection to PipeWire breaks, as it does when
/// the sound server restarts. No answer ever comes after that, so a loop that
/// waits for one would never end. The restore file stays for the next start.
pub(super) fn end_when_lost(
    conn: &Conn,
    state: &State,
    watch: &Rc<RefCell<Watch>>,
) -> CoreListener {
    let (ml, running, stopped) = (
        conn.ml.clone(),
        state.running.clone(),
        state.stopped.clone(),
    );
    let watch = watch.clone();
    conn.core
        .add_listener_local()
        .error(move |id, _seq, res, message| {
            let broken = io::Error::from_raw_os_error(-res).kind() == io::ErrorKind::BrokenPipe;
            if id != PW_ID_CORE || !broken {
                return;
            }
            tracing::warn!("PipeWire went away: {message}");
            running.store(false, Ordering::Release);
            stopped.set(true);
            let mut watch = watch.borrow_mut();
            if !watch.done {
                watch.error = Some(LinuxAudioError::Unavailable("PipeWire stopped".into()));
                watch.done = true;
            }
            ml.quit();
        })
        .register()
}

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
        let target = self.target_after_restart();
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
                connect_with_format(capture, Direction::Input, capture_flags(), self.rate, 2)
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
        self.reclaimed_at = Some(Instant::now());
        if self.stopping {
            return;
        }
        let configured = self.graph.borrow().configured_name();
        match configured {
            Some(name) if name == SINK_NODE_NAME => {}
            // The user chose this output while the engine was recovering.
            Some(name) if self.graph.borrow().sink(&name).is_some() => self.follow(name),
            _ => {
                let neutrafi = self.graph.borrow().full_name(SINK_NODE_NAME);
                if let Err(err) = self.defaults.write_configured(Some(&neutrafi)) {
                    tracing::warn!(%err, "could not make neutrafi the default again");
                }
            }
        }
        // Nobody looked at the outputs that came while the engine recovered.
        self.look_for_output();
        self.reapply_moves();
        self.reconcile_all();
        self.publish_streams();
    }
}
