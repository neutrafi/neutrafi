//! Stream helpers for the capture and playback backends: the properties, the
//! flags, the format both sides ask for, and the callback wiring. Everything
//! here runs on the measurement's PipeWire thread.

use super::backend;
use super::worker::Status;
use crate::streams;
use nf_measure::MeasureError;
use pipewire::core::CoreRc;
use pipewire::keys;
use pipewire::properties::{properties, PropertiesBox};
use pipewire::spa;
use pipewire::spa::pod::Pod;
use pipewire::spa::utils::Direction;
use pipewire::stream::{Stream, StreamFlags, StreamListener, StreamRc, StreamState};
use std::sync::Arc;

/// A stream named `name` on `core`, not connected yet.
pub(super) fn stream(
    core: &CoreRc,
    name: &str,
    props: PropertiesBox,
) -> Result<StreamRc, MeasureError> {
    StreamRc::new(core.clone(), name, props).map_err(backend)
}

/// Properties of a stream bound to one device. It never reconnects or falls
/// back to another device: a missing device is an error, not a silent swap.
/// Both streams of a measurement share one group, so PipeWire schedules them
/// on one driver and the sweep and the recording start on the same cycle.
/// The session manager must not put back a volume, a mute or a target that the
/// user once set on such a stream: the level of every later sweep would be wrong.
pub(super) fn props(name: &str, description: &str, target: &str) -> PropertiesBox {
    let group = format!("neutrafi-measure-{}", std::process::id());
    properties! {
        *keys::MEDIA_TYPE => "Audio",
        *keys::NODE_NAME => name,
        *keys::NODE_DESCRIPTION => description,
        *keys::NODE_GROUP => group.as_str(),
        *keys::NODE_LINK_GROUP => group.as_str(),
        *keys::TARGET_OBJECT => target,
        *keys::NODE_DONT_RECONNECT => "true",
        "node.dont-fallback" => "true",
        *keys::STREAM_DONT_REMIX => "true",
        "state.restore-props" => "false",
        "state.restore-target" => "false",
    }
}

/// Realtime streams that the graph schedules without a trigger: each one runs
/// on the driver of the device it is bound to.
pub(super) fn flags() -> StreamFlags {
    StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS
}

/// Flags of the playback stream in a capture: it runs only when the capture
/// callback triggers it, so each sweep block plays in the cycle that records
/// the matching block.
pub(super) fn triggered_flags() -> StreamFlags {
    flags() | StreamFlags::TRIGGER
}

/// Connects `stream` in `direction` as F32 at `rate` with `flags`, and
/// `channels` channels that keep the device's own channel order.
pub(super) fn connect(
    stream: &StreamRc,
    direction: Direction,
    flags: StreamFlags,
    channels: u32,
    rate: u32,
) -> Result<(), MeasureError> {
    let bytes = format_pod(channels, rate)?;
    let pod = Pod::from_bytes(&bytes).ok_or_else(|| backend("the format pod is malformed"))?;
    stream
        .connect(direction, None, flags, &mut [pod])
        .map_err(backend)
}

/// Refuses a channel count that a stream cannot carry.
pub(super) fn check_channels(channels: u32) -> Result<(), MeasureError> {
    if channels == 0 || channels > spa::param::audio::MAX_CHANNELS as u32 {
        return Err(MeasureError::InvalidConfig(format!(
            "{channels} channels cannot be captured or played"
        )));
    }
    Ok(())
}

/// Unnamed positions: the stream passes channel N to device channel N without
/// remixing, since `stream.dont-remix` is set.
fn format_pod(channels: u32, rate: u32) -> Result<Vec<u8>, MeasureError> {
    check_channels(channels)?;
    streams::format_pod(rate, &streams::unnamed(channels)).map_err(backend)
}

/// Undoes a saved volume and mute that WirePlumber 0.4 has put on the stream: it
/// compares `state.restore-props` with a Lua boolean, so the property does
/// nothing there. It does so before it links the stream, so before it streams.
fn full_level(stream: &Stream, channels: u32) {
    let volumes = vec![1.0; channels as usize];
    let level = stream
        .set_control(spa::sys::SPA_PROP_channelVolumes, &volumes)
        .and_then(|()| stream.set_control(spa::sys::SPA_PROP_mute, &[0.0]));
    if let Err(err) = level {
        tracing::warn!(%err, "could not set the level of a measurement stream");
    }
}

/// Registers the state and data callbacks of `stream`, with `data` as the
/// user data `process` receives. A stream that comes up counts once in
/// `status`; an error or a lost device fails it.
pub(super) fn listen<D: 'static>(
    stream: &StreamRc,
    channels: u32,
    data: D,
    status: Arc<Status>,
    mut process: impl FnMut(&Stream, &mut D) + 'static,
) -> Result<StreamListener<D>, MeasureError> {
    let (mut seen, mut streamed) = (false, false);
    stream
        .add_local_listener_with_user_data(data)
        .state_changed(move |stream, _, _, new| match new {
            StreamState::Paused | StreamState::Streaming => {
                if new == StreamState::Streaming && !streamed {
                    streamed = true;
                    full_level(stream, channels);
                }
                if !seen {
                    seen = true;
                    status.set_up();
                }
            }
            StreamState::Error(message) => {
                status.fail(format!("the audio stream failed: {message}"));
            }
            StreamState::Unconnected if seen => {
                status.fail("the device went away during the measurement".to_owned());
            }
            StreamState::Unconnected | StreamState::Connecting => {}
        })
        .process(move |stream, data| process(stream, data))
        .register()
        .map_err(backend)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_no_channels_and_more_than_a_format_carries() {
        assert!(check_channels(1).is_ok());
        assert!(check_channels(spa::param::audio::MAX_CHANNELS as u32).is_ok());
        assert!(matches!(
            check_channels(0),
            Err(MeasureError::InvalidConfig(_))
        ));
        assert!(matches!(
            check_channels(spa::param::audio::MAX_CHANNELS as u32 + 1),
            Err(MeasureError::InvalidConfig(_))
        ));
    }
}
