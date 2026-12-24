//! The playback stream: which output it plays on, and with how many channels.

use super::State;
use crate::graph::{base_name, check_target};
use crate::streams::{connect_with_format, playback_channels, playback_flags, target_props};
use crate::LinuxAudioError;
use pipewire::spa::utils::Direction;
use pipewire::stream::StreamState;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How often a lost playback stream connects again, and how long it waits for
/// that. Together they are longer than the 2 s after a Bluetooth output left,
/// in which the WirePlumber of Ubuntu 24.04 destroys every such stream.
const RELINKS: u32 = 6;
const RELINK_AFTER: Duration = Duration::from_millis(500);

impl State {
    /// Moves the playback stream to `next`, or leaves it idle for `None`.
    pub(super) fn retarget(&mut self, next: Option<String>) {
        self.disconnect_playback();
        if let Some(name) = next {
            if let Err(err) = self.connect_playback(&name) {
                tracing::warn!(%err, "could not move the output");
            }
        }
    }

    /// The session manager destroys the playback stream when it cannot link it at
    /// that moment, for example because it does not know a new output yet. So the
    /// stream connects again a few times before the session counts as ended. Its
    /// own `disconnect` and `connect` do not get here: the state is borrowed then.
    pub(super) fn on_playback_state(&mut self, new: &StreamState) {
        match new {
            StreamState::Streaming => self.relinks = 0,
            StreamState::Error(_) | StreamState::Unconnected if self.live => {
                if self.relinks < RELINKS {
                    self.relinks += 1;
                    self.relink_at = Some(Instant::now() + RELINK_AFTER);
                } else {
                    self.running.store(false, Ordering::Release);
                }
            }
            _ => {}
        }
    }

    /// An output said how many channels it has: connect again when it is the
    /// one in use and the playback stream has another number.
    pub(super) fn match_channels(&mut self, name: String) {
        if self.recovering || self.target.as_deref() != Some(name.as_str()) {
            return;
        }
        let wanted = self.graph.borrow().sink(&name).map_or(0, |s| s.channels);
        if playback_channels(wanted) != self.shared.channels.load(Ordering::Acquire) {
            self.retarget(Some(name));
        }
    }

    /// Points the playback stream at `name` and connects it. The guard refuses
    /// Neutrafi's own sink. The stream is disconnected here, so nothing plays
    /// until the owner has loaded this output's sound.
    pub(super) fn connect_playback(&mut self, name: &str) -> Result<(), LinuxAudioError> {
        check_target(name)?;
        let (full, description, channels) = {
            let graph = self.graph.borrow();
            let full = graph.full_name(name);
            let sink = graph.sink(name);
            let channels = playback_channels(sink.map_or(0, |sink| sink.channels));
            let description = sink.map_or_else(|| full.clone(), |sink| sink.description.clone());
            (full, description, channels)
        };
        let playback = self
            .playback
            .as_ref()
            .ok_or_else(|| LinuxAudioError::PipeWire("no playback stream".into()))?;
        let target = base_name(&full).to_owned();
        if let Some(on_output) = &self.on_output {
            on_output(&target);
        }
        let props = target_props(&full);
        // SAFETY: `playback` is a live stream owned by this thread, and the
        // dictionary is valid for the duration of the call.
        let updated = unsafe {
            pipewire::sys::pw_stream_update_properties(playback.as_raw_ptr(), props.dict().as_raw())
        };
        if updated < 0 {
            return Err(LinuxAudioError::PipeWire(format!(
                "target update failed: {updated}"
            )));
        }
        // The stream is not connected here, so no callback reads the old count.
        self.shared.channels.store(channels, Ordering::Release);
        connect_with_format(
            playback,
            Direction::Output,
            playback_flags(),
            self.rate,
            channels,
        )?;
        self.shared
            .playback
            .store(playback.as_raw_ptr(), Ordering::Release);
        self.target = Some(target.clone());
        self.publish(Some(&target), &description);
        Ok(())
    }

    pub(super) fn disconnect_playback(&mut self) {
        self.shared
            .playback
            .store(std::ptr::null_mut(), Ordering::Release);
        if let Some(playback) = &self.playback {
            let _ = playback.disconnect();
        }
        self.relink_at = None;
        self.target = None;
        self.publish(None, "");
    }
}
