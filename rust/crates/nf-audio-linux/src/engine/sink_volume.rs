//! The Neutrafi sink's volume on the session thread. The capture stream is the
//! sink: when its Props change (a `pactl set-sink-volume neutrafi`, or the
//! caller's `set_sink_volume`) the engine keeps the software volume at unity and
//! reports user changes to the caller. The caller applies them to the device.

use super::State;
use crate::streams::write_props;
use crate::volume::{read_props, Level, SinkVolume};
use pipewire::spa;
use pipewire::spa::pod::Pod;
use pipewire::stream::Stream;
use std::cell::RefCell;

/// The caller's reaction to a change the user made on the sink.
pub type OnChange = Box<dyn Fn(SinkVolume) + Send>;

pub struct Link {
    level: Level,
    on_change: Option<OnChange>,
    settling: bool,
}

impl Link {
    pub fn new(on_change: Option<OnChange>) -> Self {
        Self {
            level: Level::default(),
            on_change,
            settling: false,
        }
    }

    /// Ignores the sink's reports until the new stream has its volume back.
    pub fn begin_settle(&mut self) {
        self.settling = true;
    }

    /// Writes the last known volume onto a reconnected sink stream and starts
    /// listening for the user's changes again. Loop thread only.
    pub fn end_settle(&mut self, stream: &Stream) {
        if let Some(volume) = self.level.known() {
            if let Err(err) = write_props(stream, volume) {
                tracing::warn!(%err, "could not restore the neutrafi sink volume");
            }
        }
        self.settling = false;
    }
}

/// The capture stream's `param_changed`. Only the Props param matters.
pub fn on_param(link: &RefCell<Link>, stream: &Stream, id: u32, param: Option<&Pod>) {
    if id != spa::sys::SPA_PARAM_Props {
        return;
    }
    let Some(props) = param.and_then(|pod| read_props(pod.as_bytes())) else {
        return;
    };
    if link.borrow().settling {
        return;
    }
    let report = link.borrow_mut().level.report(props);
    let Some(volume) = report else {
        return;
    };
    // Unity first, so the new level never reaches the audio twice.
    if let Err(err) = write_props(stream, &volume) {
        tracing::warn!(%err, "could not keep the neutrafi sink at unity");
    }
    if let Some(on_change) = link.borrow().on_change.as_ref() {
        on_change(volume);
    }
}

impl State {
    /// Mirrors the device volume onto the Neutrafi sink, before the sink's
    /// level is ever read as a user change.
    pub(super) fn mirror_volume(&mut self) {
        if let Some(volume) = self.initial_volume.take() {
            self.set_volume(volume);
        }
    }

    /// Writes `volume` on the sink, unless it already holds it. Never calls the
    /// caller back: the caller set it.
    pub(super) fn set_volume(&self, volume: SinkVolume) {
        let Some(capture) = self.capture.as_ref() else {
            return;
        };
        if !self.volume.borrow_mut().level.set(volume.clone()) {
            return;
        }
        if let Err(err) = write_props(capture, &volume) {
            tracing::warn!(%err, "could not set the neutrafi sink volume");
        }
    }
}
