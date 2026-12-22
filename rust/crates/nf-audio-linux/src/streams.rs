//! The capture and playback streams: their properties, the format they ask
//! for, and the data-thread callbacks. The callbacks are the realtime path, so
//! they only use `rt` helpers and never allocate beyond what PipeWire does.

use crate::rt::{stream_ref, CallbackGuard, Render, Shared, SAMPLE_BYTES};
use crate::volume::{props_pod, SinkVolume};
use crate::{LinuxAudioError, OUTPUT_NODE_NAME, SINK_NODE_NAME};
use pipewire::buffer::Buffer;
use pipewire::keys;
use pipewire::properties::{properties, PropertiesBox};
use pipewire::spa;
use pipewire::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pipewire::spa::pod::{serialize::PodSerializer, Object, Pod, Value};
use pipewire::spa::utils::Direction;
use pipewire::stream::{Stream, StreamFlags, StreamListener, StreamRc, StreamState};
use std::io::Cursor;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// One group for both streams, as module-loopback does: the graph then
/// schedules the sink side with the output's driver, and the session manager
/// never links the two to each other.
fn group() -> String {
    format!("neutrafi-{}", std::process::id())
}

/// The Neutrafi sink: an Audio/Sink whose input the graph drives.
pub fn capture_props() -> PropertiesBox {
    let group = group();
    properties! {
        *keys::MEDIA_TYPE => "Audio",
        *keys::MEDIA_CLASS => "Audio/Sink",
        *keys::NODE_NAME => SINK_NODE_NAME,
        *keys::NODE_DESCRIPTION => "Neutrafi",
        *keys::NODE_GROUP => group.as_str(),
        *keys::NODE_LINK_GROUP => group.as_str(),
        "audio.position" => "[ FL FR ]",
        // WirePlumber would re-apply a volume and target saved for this node name.
        "state.restore-props" => "false",
        "state.restore-target" => "false",
        // WirePlumber 0.4 checks the Lua boolean false, not the string
        // "false"; a value that matches neither of its restore interests
        // keeps the saved Neutrafi volume out of its state.
        "device.routes" => "1",
    }
}

/// The output stream. It never reconnects or falls back on its own: the
/// session moves it when its target goes away.
pub fn playback_props(target: &str) -> PropertiesBox {
    let group = group();
    properties! {
        *keys::MEDIA_TYPE => "Audio",
        *keys::NODE_GROUP => group.as_str(),
        *keys::NODE_LINK_GROUP => group.as_str(),
        *keys::NODE_NAME => OUTPUT_NODE_NAME,
        *keys::NODE_DESCRIPTION => "Neutrafi output",
        *keys::TARGET_OBJECT => target,
        *keys::NODE_DONT_RECONNECT => "true",
        "node.dont-fallback" => "true",
        *keys::STREAM_DONT_REMIX => "true",
        "state.restore-props" => "false",
        "state.restore-target" => "false",
    }
}

/// The target property alone, for `pw_stream_update_properties`.
pub fn target_props(target: &str) -> PropertiesBox {
    properties! { *keys::TARGET_OBJECT => target }
}

fn base_flags() -> StreamFlags {
    StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS
}

/// ASYNC (PipeWire 0.3.73+): the capture buffers are dequeued in the
/// playback stream's process(), which capture's process() triggers.
pub fn capture_flags() -> StreamFlags {
    base_flags()
        | StreamFlags::from_bits_retain(pipewire::sys::pw_stream_flags_PW_STREAM_FLAG_ASYNC)
}

pub fn playback_flags() -> StreamFlags {
    base_flags() | StreamFlags::TRIGGER
}

/// The channels of the playback stream for a device with `channels`: the same,
/// so a route reaches each of them. Two while the device has not said.
pub fn playback_channels(channels: u32) -> u32 {
    match channels {
        0 => 2,
        channels => channels.min(spa::param::audio::MAX_CHANNELS as u32),
    }
}

/// The position names of a stream with `channels` channels. Above two they are
/// unnamed: the session manager then links channel N to device channel N, since
/// `stream.dont-remix` is set.
fn positions(channels: u32) -> Vec<u32> {
    match channels {
        1 => vec![spa::sys::SPA_AUDIO_CHANNEL_MONO],
        2 => vec![
            spa::sys::SPA_AUDIO_CHANNEL_FL,
            spa::sys::SPA_AUDIO_CHANNEL_FR,
        ],
        _ => unnamed(channels),
    }
}

/// Channels without a place in the room, in the device's own order.
pub fn unnamed(channels: u32) -> Vec<u32> {
    (0..channels)
        .map(|index| spa::sys::SPA_AUDIO_CHANNEL_AUX0 + index)
        .collect()
}

/// The serialized F32LE format of a stream at `rate`, one channel for each of
/// `positions`.
pub fn format_pod(rate: u32, positions: &[u32]) -> Result<Vec<u8>, LinuxAudioError> {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(rate);
    info.set_channels(positions.len() as u32);
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    for (slot, name) in position.iter_mut().zip(positions) {
        *slot = *name;
    }
    info.set_position(position);
    let value = Value::Object(Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Format,
        id: spa::sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    });
    let (cursor, _) = PodSerializer::serialize(Cursor::new(Vec::new()), &value)
        .map_err(|err| LinuxAudioError::PipeWire(format!("format pod: {err:?}")))?;
    Ok(cursor.into_inner())
}

/// Connects a stream with one format parameter.
pub fn connect_with_format(
    stream: &StreamRc,
    direction: Direction,
    flags: StreamFlags,
    rate: u32,
    channels: u32,
) -> Result<(), LinuxAudioError> {
    let bytes = format_pod(rate, &positions(channels))?;
    let pod = Pod::from_bytes(&bytes)
        .ok_or_else(|| LinuxAudioError::PipeWire("format pod is malformed".into()))?;
    stream
        .connect(direction, None, flags, &mut [pod])
        .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))
}

/// Capture callback: triggers the playback stream, the way PipeWire's
/// module-loopback does. With no playback connected it drops the input, so
/// the sink never stalls the graph.
pub fn capture_process(stream: &Stream, rt: &Shared) {
    let _guard = CallbackGuard::enter();
    // SAFETY: `rt.playback` is non-null only while the playback stream is
    // connected, and the session disconnects it before it destroys the stream.
    match unsafe { stream_ref(rt.playback.load(Ordering::Acquire)) } {
        Some(playback) => {
            if playback.trigger_process().is_err() {
                // As module-loopback does: give the buffers back so the sink keeps flowing.
                while stream.dequeue_buffer().is_some() {}
            }
        }
        None => {
            // Dropping the buffer queues it back to the stream.
            let _ = stream.dequeue_buffer();
        }
    }
}

/// Playback callback: takes the newest capture block (queueing older ones
/// back), renders one playback block from it and queues both buffers.
pub fn playback_process(out_stream: &Stream, render: &mut Render, rt: &Shared) {
    let _guard = CallbackGuard::enter();
    let Some(mut out) = out_stream.dequeue_buffer() else {
        return;
    };
    let mut newest: Option<Buffer<'_>> = None;
    // SAFETY: `rt.capture` is set before the capture stream connects and is
    // cleared only after it disconnects. This callback runs only while the
    // capture stream is connected, because the capture callback triggers it.
    if let Some(capture) = unsafe { stream_ref(rt.capture.load(Ordering::Acquire)) } {
        while let Some(buffer) = capture.dequeue_buffer() {
            newest = Some(buffer);
        }
    }
    let input: &[u8] = match newest
        .as_mut()
        .and_then(|buffer| buffer.datas_mut().first_mut())
    {
        Some(data) => {
            let (offset, size) = {
                let chunk = data.chunk();
                (chunk.offset() as usize, chunk.size() as usize)
            };
            match data.data() {
                Some(bytes) => bytes.get(offset..offset + size).unwrap_or(&[]),
                None => &[],
            }
        }
        None => &[],
    };
    let requested = out.requested() as usize;
    let Some(data) = out.datas_mut().first_mut() else {
        return;
    };
    let Some(bytes) = data.data() else {
        return;
    };
    let channels = rt.channels.load(Ordering::Relaxed) as usize;
    let stride = channels * SAMPLE_BYTES;
    let capacity = bytes.len() / stride;
    let frames = if requested == 0 {
        capacity
    } else {
        requested.min(capacity)
    };
    render.render(&rt.faulted, input, &mut bytes[..frames * stride], channels);
    rt.buffer_frames.store(frames as u32, Ordering::Relaxed);
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = stride as i32;
    *chunk.size_mut() = (frames * stride) as u32;
}

/// Sets the sink's channel volume and mute on the capture stream, with the
/// software volume at unity (see `volume::props_pod`). Loop thread only.
pub fn write_props(stream: &Stream, volume: &SinkVolume) -> Result<(), LinuxAudioError> {
    let bytes = props_pod(volume)?;
    let pod = Pod::from_bytes(&bytes)
        .ok_or_else(|| LinuxAudioError::PipeWire("volume pod is malformed".into()))?;
    // SAFETY: `stream` is a live stream on the loop thread, and `pod` points into
    // `bytes`, which lives until the call returns. PipeWire copies the Props.
    let status = unsafe {
        pipewire::sys::pw_stream_set_param(
            stream.as_raw_ptr(),
            spa::sys::SPA_PARAM_Props,
            pod.as_raw_ptr(),
        )
    };
    if status < 0 {
        return Err(LinuxAudioError::PipeWire(format!(
            "setting the volume failed: {status}"
        )));
    }
    Ok(())
}

/// Registers the capture stream's callbacks. `on_state` runs on the loop
/// thread, as does `on_params` for every param change of the stream.
pub fn capture_listener(
    stream: &StreamRc,
    rt: Arc<Shared>,
    on_state: impl FnMut(&Stream, StreamState) + 'static,
    on_params: impl FnMut(&Stream, u32, Option<&Pod>) + 'static,
) -> Result<StreamListener<()>, LinuxAudioError> {
    let (mut on_state, mut on_params) = (on_state, on_params);
    stream
        .add_local_listener_with_user_data(())
        .state_changed(move |stream, _, _, new| on_state(stream, new))
        .param_changed(move |stream, _, id, param| on_params(stream, id, param))
        .process(move |stream, _| capture_process(stream, &rt))
        .register()
        .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))
}

/// Registers the playback stream's callbacks, moving the renderer in.
pub fn playback_listener(
    stream: &StreamRc,
    render: Render,
    rt: Arc<Shared>,
    on_state: impl FnMut(StreamState) + 'static,
) -> Result<StreamListener<Render>, LinuxAudioError> {
    let mut on_state = on_state;
    stream
        .add_local_listener_with_user_data(render)
        .state_changed(move |_, _, _, new| on_state(new))
        .process(move |stream, render| playback_process(stream, render, &rt))
        .register()
        .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))
}

#[cfg(test)]
mod tests;
