//! Device facts, aggregate layout and channel mapping for group playback.
//! Everything here is plain Rust except the Core Audio probe and layout read,
//! and it is unit tested with fixed facts.

use super::{GroupDestination, GroupError, MAX_FRAMES, MAX_STREAMS, RATE_TOLERANCE};
use std::ffi::c_char;

/// What `group.m` reports about one device. `repr(C)` mirrors `NFGroupDevice`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DeviceFacts {
    pub alive: u32,
    pub output_channels: u32,
    pub input_channels: u32,
    pub nominal_rate: f64,
}

/// One aggregate stream (or the tap format). Mirrors `NFGroupStream`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct StreamFacts {
    pub channels: u32,
    pub float32: u32,
    pub sample_rate: f64,
}

#[repr(C)]
pub(super) struct FfiLayout {
    sample_rate: f64,
    buffer_frames: u32,
    output_count: u32,
    input_count: u32,
    tap: StreamFacts,
    outputs: [StreamFacts; MAX_STREAMS],
    inputs: [StreamFacts; MAX_STREAMS],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AggregateLayout {
    pub sample_rate: f64,
    pub buffer_frames: u32,
    pub tap: StreamFacts,
    pub outputs: Vec<StreamFacts>,
    pub inputs: Vec<StreamFacts>,
}

/// Where one output channel lives in the IOProc buffer list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub(super) buffer: usize,
    pub(super) channel: usize,
    pub(super) stride: usize,
}

/// The validated buffer layout the IOProc expects, fixed at start.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mapping {
    /// Channels per output buffer, in buffer-list order.
    pub(super) outputs: Vec<u32>,
    /// Number of input buffers.
    pub(super) inputs: usize,
    /// Input buffer holding the interleaved stereo tap.
    pub(super) tap: usize,
    /// Left and right slot of every destination, in destination order.
    pub(super) destinations: Vec<[Slot; 2]>,
}
unsafe extern "C" {
    pub(super) fn nf_group_probe_device(uid: *const c_char, out: *mut DeviceFacts) -> i32;
    pub(super) fn nf_group_create(
        uids: *const *const c_char,
        count: u32,
        excluded: *const u32,
        excluded_count: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    pub(super) fn nf_group_read_layout(layout: *mut FfiLayout) -> i32;
}

/// Device UIDs in destination order, each once. The first is the clock master.
pub(super) fn unique_devices(destinations: &[GroupDestination]) -> Vec<String> {
    let mut devices: Vec<String> = Vec::new();
    for destination in destinations {
        if !devices.contains(&destination.device_uid) {
            devices.push(destination.device_uid.clone());
        }
    }
    devices
}

pub(super) fn same_rate(left: f64, right: f64) -> bool {
    (left - right).abs() <= RATE_TOLERANCE
}

/// Check the destinations against fresh device facts and return the shared
/// nominal rate. `devices` holds every unique device, `None` when missing.
pub(crate) fn check_devices(
    destinations: &[GroupDestination],
    devices: &[(String, Option<DeviceFacts>)],
) -> Result<f64, GroupError> {
    if destinations.is_empty() {
        return Err(GroupError::TooFewDestinations);
    }
    let mut rate: Option<f64> = None;
    for (uid, facts) in devices {
        let facts = facts.ok_or_else(|| GroupError::DeviceMissing(uid.clone()))?;
        if facts.alive == 0 {
            return Err(GroupError::DeviceDisconnected(uid.clone()));
        }
        if !(facts.nominal_rate.is_finite() && facts.nominal_rate > 0.0) {
            return Err(GroupError::UnsupportedLayout(format!(
                "`{uid}` reports no sample rate"
            )));
        }
        match rate {
            None => rate = Some(facts.nominal_rate),
            Some(first) if !same_rate(first, facts.nominal_rate) => {
                return Err(GroupError::RateMismatch {
                    first,
                    other: facts.nominal_rate,
                });
            }
            Some(_) => {}
        }
    }
    for (index, destination) in destinations.iter().enumerate() {
        let uid = &destination.device_uid;
        let channels = devices
            .iter()
            .find(|(device, _)| device == uid)
            .and_then(|(_, facts)| *facts)
            .map(|facts| facts.output_channels)
            .ok_or_else(|| GroupError::DeviceMissing(uid.clone()))?;
        let (left, right) = (destination.left_channel, destination.right_channel);
        if left == 0 || right == 0 || left > channels || right > channels || left == right {
            return Err(GroupError::ChannelsInvalid {
                uid: uid.clone(),
                left,
                right,
            });
        }
        for earlier in destinations[..index]
            .iter()
            .filter(|earlier| &earlier.device_uid == uid)
        {
            if let Some(channel) = [left, right].into_iter().find(|channel| {
                *channel == earlier.left_channel || *channel == earlier.right_channel
            }) {
                return Err(GroupError::ChannelsOverlap {
                    uid: uid.clone(),
                    channel,
                });
            }
        }
    }
    rate.ok_or(GroupError::TooFewDestinations)
}

/// First aggregate output channel of each device. Streams appear in
/// sub-device order; a stream that straddles two devices, or a channel count
/// that does not add up, makes the layout unmappable.
pub(super) fn device_offsets(streams: &[u32], device_channels: &[u32]) -> Option<Vec<u32>> {
    let mut offsets = Vec::with_capacity(device_channels.len());
    let mut offset = 0_u32;
    let mut next = streams.iter();
    for &expected in device_channels {
        if expected == 0 {
            return None;
        }
        offsets.push(offset);
        let mut consumed = 0_u32;
        while consumed < expected {
            let channels = *next.next()?;
            if channels == 0 || channels > expected - consumed {
                return None;
            }
            consumed += channels;
            offset += channels;
        }
    }
    next.next().is_none().then_some(offsets)
}

/// Buffer and in-buffer channel of an absolute aggregate output channel.
pub(super) fn locate(streams: &[u32], channel: u32) -> Option<Slot> {
    let mut base = 0_u32;
    for (buffer, &channels) in streams.iter().enumerate() {
        if channel < base + channels {
            return Some(Slot {
                buffer,
                channel: (channel - base) as usize,
                stride: channels as usize,
            });
        }
        base += channels;
    }
    None
}

/// Validate the aggregate Core Audio built and map every destination onto it.
pub(crate) fn plan_layout(
    destinations: &[GroupDestination],
    devices: &[(String, DeviceFacts)],
    rate: f64,
    layout: &AggregateLayout,
) -> Result<Mapping, GroupError> {
    let unsupported = |message: String| Err(GroupError::UnsupportedLayout(message));
    if !same_rate(layout.sample_rate, rate) {
        return unsupported(format!(
            "the aggregate runs at {} Hz, not {rate} Hz",
            layout.sample_rate
        ));
    }
    if layout.buffer_frames == 0 || layout.buffer_frames as usize > MAX_FRAMES {
        return unsupported(format!("buffer size of {} frames", layout.buffer_frames));
    }
    if layout.tap.channels != 2 || layout.tap.float32 == 0 {
        return unsupported("the system audio tap is not stereo float".to_string());
    }
    if !same_rate(layout.tap.sample_rate, rate) {
        return Err(GroupError::TapRate {
            tap: layout.tap.sample_rate,
            group: rate,
        });
    }
    if layout
        .outputs
        .iter()
        .any(|stream| stream.float32 == 0 || !same_rate(stream.sample_rate, rate))
    {
        return unsupported("an output stream is not float at the group rate".to_string());
    }
    let streams: Vec<u32> = layout
        .outputs
        .iter()
        .map(|stream| stream.channels)
        .collect();
    let device_channels: Vec<u32> = devices
        .iter()
        .map(|(_, facts)| facts.output_channels)
        .collect();
    let Some(offsets) = device_offsets(&streams, &device_channels) else {
        return unsupported("output streams do not line up with the devices".to_string());
    };

    // Core Audio lists sub-device inputs first and taps last. Require exactly
    // that, so a physical stereo input is never mistaken for the tap.
    let physical: u32 = devices.iter().map(|(_, facts)| facts.input_channels).sum();
    let total: u32 = layout.inputs.iter().map(|stream| stream.channels).sum();
    let tap_stream = layout.inputs.last();
    if total != physical + 2 || tap_stream.is_none_or(|tap| tap.channels != 2 || tap.float32 == 0) {
        return unsupported("the tap input stream is missing or ambiguous".to_string());
    }

    let mut mapped = Vec::with_capacity(destinations.len());
    for destination in destinations {
        let index = devices
            .iter()
            .position(|(uid, _)| *uid == destination.device_uid)
            .ok_or_else(|| GroupError::DeviceMissing(destination.device_uid.clone()))?;
        let slot = |channel: u32| {
            locate(&streams, offsets[index] + channel - 1).ok_or_else(|| {
                GroupError::UnsupportedLayout(format!(
                    "channel {channel} of `{}` is outside the aggregate",
                    destination.device_uid
                ))
            })
        };
        mapped.push([
            slot(destination.left_channel)?,
            slot(destination.right_channel)?,
        ]);
    }
    Ok(Mapping {
        outputs: streams,
        inputs: layout.inputs.len(),
        tap: layout.inputs.len() - 1,
        destinations: mapped,
    })
}
pub(super) fn read_layout() -> Result<AggregateLayout, GroupError> {
    let mut raw = FfiLayout {
        sample_rate: 0.0,
        buffer_frames: 0,
        output_count: 0,
        input_count: 0,
        tap: StreamFacts::default(),
        outputs: [StreamFacts::default(); MAX_STREAMS],
        inputs: [StreamFacts::default(); MAX_STREAMS],
    };
    // SAFETY: `raw` is a local FfiLayout that the shim zeroes before it fills. The shim reads
    // only the aggregate it created and fails when there is none. Its stream counts are capped
    // at MAX_STREAMS, and the `min` below is a second guard.
    if unsafe { nf_group_read_layout(&mut raw) } != 0 {
        return Err(GroupError::CoreAudio(
            "cannot read the group aggregate's streams".to_string(),
        ));
    }
    let outputs = (raw.output_count as usize).min(MAX_STREAMS);
    let inputs = (raw.input_count as usize).min(MAX_STREAMS);
    Ok(AggregateLayout {
        sample_rate: raw.sample_rate,
        buffer_frames: raw.buffer_frames,
        tap: raw.tap,
        outputs: raw.outputs[..outputs].to_vec(),
        inputs: raw.inputs[..inputs].to_vec(),
    })
}
