//! Experimental group playback: one processed stereo signal on several outputs.
//!
//! One private aggregate holds every destination device plus a global process
//! tap. The first destination's device is the clock master; Core Audio drift
//! compensates the other devices and the tap. A single IOProc runs the shared
//! [`StereoProcessor`] once per block and writes the result into each
//! destination's channel pair, so there is no second independently clocked
//! callback. Per-destination trim and mute are atomics the IOProc reads every
//! block; they only attenuate.
//!
//! Everything that can be decided without Core Audio (device checks, channel
//! mapping, gains, the render itself) is plain Rust here and unit tested with
//! offline buffers. `group.m` only creates the tap and aggregate, reports their
//! layout and runs the IOProc.
//!
//! The engine accepts a single destination so the app can keep playing on the
//! remaining outputs after a device goes away (it rebuilds the aggregate
//! without that device); starting a group from the UI still needs two.
//!
//! Limits: devices must already share a sample rate (nothing here changes a
//! rate or the default output), there is no delay alignment between devices,
//! and drift compensation resamples the non-master devices.

use crate::audio_callback::AudioCallbackGuard;
use crate::dropouts;
use crate::{
    excluded_bundles, exclusions_supported, last_error, resolve_bundles, LiveInfo, StereoProcessor,
    ACTIVE,
};
use std::ffi::{c_char, c_void, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_STREAMS: usize = 64;
const MAX_FRAMES: usize = 8192;
const RATE_TOLERANCE: f64 = 0.5;
/// How long the new aggregate may take to reach the group rate and publish
/// the tap stream before the start is refused.
const LAYOUT_TIMEOUT: Duration = Duration::from_secs(3);

static GROUP_ACTIVE: AtomicBool = AtomicBool::new(false);

/// True while a [`GroupSession`] owns the audio engine.
pub fn group_playing() -> bool {
    GROUP_ACTIVE.load(Ordering::SeqCst)
}

/// One stereo destination of a group: a device and a one-based channel pair.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupDestination {
    pub device_uid: String,
    pub left_channel: u32,
    pub right_channel: u32,
    pub trim_db: f64,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum GroupError {
    #[error("a group needs at least one destination")]
    TooFewDestinations,
    #[error("output device `{0}` is not connected")]
    DeviceMissing(String),
    #[error("output device `{0}` is disconnected")]
    DeviceDisconnected(String),
    #[error("devices disagree on sample rate: {first} Hz and {other} Hz")]
    RateMismatch { first: f64, other: f64 },
    #[error("system audio runs at {tap} Hz but the group devices run at {group} Hz")]
    TapRate { tap: f64, group: f64 },
    #[error("channels {left} and {right} are not a stereo pair on `{uid}`")]
    ChannelsInvalid { uid: String, left: u32, right: u32 },
    #[error("two destinations share output channel {channel} on `{uid}`")]
    ChannelsOverlap { uid: String, channel: u32 },
    #[error("unsupported group layout: {0}")]
    UnsupportedLayout(String),
    #[error("system audio processing is already running; stop it before playing a group")]
    EngineBusy,
    #[error("Core Audio: {0}")]
    CoreAudio(String),
}

/// Linear gain for a destination trim. Attenuation only: a positive trim is
/// unity, mute and a non-finite trim are silence.
pub fn destination_gain(trim_db: f64, muted: bool) -> f32 {
    if muted || !trim_db.is_finite() {
        return 0.0;
    }
    10f64.powf(trim_db.min(0.0) / 20.0) as f32
}

/// The gain the IOProc applies for a stored target. Never above unity.
fn gain_target(bits: u32) -> f32 {
    let gain = f32::from_bits(bits);
    if gain.is_finite() && gain > 0.0 {
        gain.min(1.0)
    } else {
        0.0
    }
}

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
struct FfiLayout {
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
    buffer: usize,
    channel: usize,
    stride: usize,
}

/// The validated buffer layout the IOProc expects, fixed at start.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mapping {
    /// Channels per output buffer, in buffer-list order.
    outputs: Vec<u32>,
    /// Number of input buffers.
    inputs: usize,
    /// Input buffer holding the interleaved stereo tap.
    tap: usize,
    /// Left and right slot of every destination, in destination order.
    destinations: Vec<[Slot; 2]>,
}

/// Mirrors Core Audio's `AudioBuffer`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct AudioBuffer {
    pub channels: u32,
    pub bytes: u32,
    pub data: *mut c_void,
}

/// Mirrors Core Audio's `AudioBufferList` (a counted flexible array).
#[repr(C)]
struct AudioBufferList {
    count: u32,
    buffers: [AudioBuffer; 1],
}

unsafe extern "C" {
    fn nf_group_probe_device(uid: *const c_char, out: *mut DeviceFacts) -> i32;
    fn nf_group_create(
        uids: *const *const c_char,
        count: u32,
        excluded: *const u32,
        excluded_count: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_group_read_layout(layout: *mut FfiLayout) -> i32;
    fn nf_group_start(
        render: Option<
            unsafe extern "C" fn(*mut c_void, *const AudioBufferList, *mut AudioBufferList),
        >,
        ctx: *mut c_void,
        input_streams: u32,
        tap_stream: u32,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_group_stop();
}

/// Device UIDs in destination order, each once. The first is the clock master.
fn unique_devices(destinations: &[GroupDestination]) -> Vec<String> {
    let mut devices: Vec<String> = Vec::new();
    for destination in destinations {
        if !devices.contains(&destination.device_uid) {
            devices.push(destination.device_uid.clone());
        }
    }
    devices
}

fn same_rate(left: f64, right: f64) -> bool {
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
fn device_offsets(streams: &[u32], device_channels: &[u32]) -> Option<Vec<u32>> {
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
fn locate(streams: &[u32], channel: u32) -> Option<Slot> {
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

/// Realtime state owned by the IOProc. `render` never allocates, locks or
/// makes a system call.
pub(crate) struct GroupRenderer {
    processor: Box<dyn StereoProcessor>,
    mapping: Mapping,
    gains: Arc<[AtomicU32]>,
    current: Vec<f32>,
    input: Vec<f32>,
    output: Vec<f32>,
    fault: Arc<AtomicBool>,
    /// Set when `render` panicked. Output then passes through uncorrected.
    panicked: Arc<AtomicBool>,
}

impl GroupRenderer {
    fn new(
        mapping: Mapping,
        mut processor: Box<dyn StereoProcessor>,
        gains: Arc<[AtomicU32]>,
        fault: Arc<AtomicBool>,
        panicked: Arc<AtomicBool>,
        sample_rate: f64,
    ) -> Self {
        processor.prepare(sample_rate, MAX_FRAMES);
        let current = gains
            .iter()
            .map(|gain| gain_target(gain.load(Ordering::Relaxed)))
            .collect();
        Self {
            processor,
            mapping,
            gains,
            current,
            input: vec![0.0; MAX_FRAMES * 2],
            output: vec![0.0; MAX_FRAMES * 2],
            fault,
            panicked,
        }
    }

    /// Frames in this callback, or `None` when the buffers no longer match
    /// the layout validated at start (a device went away or reconfigured).
    fn frames(&self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) -> Option<usize> {
        if outputs.len() != self.mapping.outputs.len() || inputs.len() != self.mapping.inputs {
            return None;
        }
        let tap = &inputs[self.mapping.tap];
        if tap.channels != 2 || tap.data.is_null() {
            return None;
        }
        let frames = tap.bytes as usize / (2 * size_of::<f32>());
        if frames > MAX_FRAMES {
            return None;
        }
        for (buffer, &channels) in outputs.iter().zip(&self.mapping.outputs) {
            if buffer.channels != channels
                || buffer.data.is_null()
                || (buffer.bytes as usize) < frames * channels as usize * size_of::<f32>()
            {
                return None;
            }
        }
        Some(frames)
    }

    /// Silence every output, process the tap once, then write it to each
    /// destination with its gain ramped linearly across the block. An
    /// unexpected layout leaves silence and raises the fault flag.
    pub(crate) fn render(&mut self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        silence(outputs);
        let Some(frames) = self.frames(inputs, outputs) else {
            self.fault.store(true, Ordering::Relaxed);
            return;
        };
        if frames == 0 {
            dropouts::note_underrun();
            return;
        }
        if self.short_of_output(outputs, frames) {
            // The tap delivered fewer frames than the destinations asked for;
            // the tail stays silent.
            dropouts::note_underrun();
        }
        let count = frames * 2;
        // SAFETY: `frames` checked the tap holds `count` interleaved floats.
        let tap = unsafe {
            std::slice::from_raw_parts(inputs[self.mapping.tap].data.cast::<f32>(), count)
        };
        self.input[..count].copy_from_slice(tap);
        self.output[..count].fill(0.0);
        self.processor
            .process(&self.input[..count], &mut self.output[..count], frames);

        for (index, slots) in self.mapping.destinations.iter().enumerate() {
            let target = gain_target(self.gains[index].load(Ordering::Relaxed));
            let start = self.current[index];
            let step = (target - start) / frames as f32;
            for (side, slot) in slots.iter().enumerate() {
                let data = outputs[slot.buffer].data.cast::<f32>();
                for frame in 0..frames {
                    let gain = if frame + 1 == frames {
                        target
                    } else {
                        start + step * (frame + 1) as f32
                    };
                    // SAFETY: `frames` checked this buffer's channel count and
                    // capacity; `slot.channel < slot.stride`.
                    unsafe {
                        *data.add(frame * slot.stride + slot.channel) =
                            self.output[frame * 2 + side] * gain;
                    }
                }
            }
            self.current[index] = target;
        }
    }

    /// True when some destination has room for more frames than the tap
    /// delivered. `frames` was checked against the layout, so capacity is at
    /// least `frames`.
    fn short_of_output(&self, outputs: &[AudioBuffer], frames: usize) -> bool {
        outputs
            .iter()
            .zip(&self.mapping.outputs)
            .any(|(buffer, &channels)| {
                let frame_bytes = channels as usize * size_of::<f32>();
                frame_bytes > 0 && buffer.bytes as usize / frame_bytes > frames
            })
    }

    /// `render` behind a panic guard. After a panic, or once panicked, each
    /// destination gets the tap unprocessed at its trim and mute gain.
    fn render_guarded(&mut self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        let finished = !self.panicked.load(Ordering::Relaxed)
            && catch_unwind(AssertUnwindSafe(|| {
                let _audio = AudioCallbackGuard::enter();
                #[cfg(test)]
                crate::fail_point::hit();
                self.render(inputs, outputs)
            }))
            .is_ok();
        if !finished {
            dropouts::note_panic();
            self.panicked.store(true, Ordering::Relaxed);
            self.pass_through(inputs, outputs);
        }
    }

    /// Uncorrected pass-through. Silence where the buffers do not match the
    /// layout, as in `render`.
    fn pass_through(&self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        silence(outputs);
        let Some(frames) = self.frames(inputs, outputs) else {
            return;
        };
        // SAFETY: `frames` checked the tap holds `frames * 2` interleaved floats.
        let tap = unsafe {
            std::slice::from_raw_parts(inputs[self.mapping.tap].data.cast::<f32>(), frames * 2)
        };
        for (index, slots) in self.mapping.destinations.iter().enumerate() {
            let gain = gain_target(self.gains[index].load(Ordering::Relaxed));
            for (side, slot) in slots.iter().enumerate() {
                let data = outputs[slot.buffer].data.cast::<f32>();
                for frame in 0..frames {
                    // SAFETY: as in `render`, the channel and capacity were checked.
                    unsafe {
                        *data.add(frame * slot.stride + slot.channel) =
                            tap[frame * 2 + side] * gain;
                    }
                }
            }
        }
    }
}

/// Zero every output buffer. Core Audio owns the writable bytes at `data`.
fn silence(outputs: &[AudioBuffer]) {
    for buffer in outputs {
        if !buffer.data.is_null() {
            // SAFETY: Core Audio owns `bytes` writable bytes at `data`.
            unsafe { std::ptr::write_bytes(buffer.data.cast::<u8>(), 0, buffer.bytes as usize) };
        }
    }
}

unsafe fn buffer_slice<'a>(list: *const AudioBufferList) -> &'a [AudioBuffer] {
    // SAFETY: `list` is valid for `'a`, per the caller contract.
    unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*list).buffers).cast::<AudioBuffer>(),
            (*list).count as usize,
        )
    }
}

unsafe extern "C" fn render_callback(
    ctx: *mut c_void,
    input: *const AudioBufferList,
    output: *mut AudioBufferList,
) {
    if ctx.is_null() || output.is_null() {
        return;
    }
    // SAFETY: the render context and both buffer lists are valid for this
    // callback, as the HAL guarantees.
    unsafe {
        let renderer = &mut *ctx.cast::<GroupRenderer>();
        let inputs = if input.is_null() {
            &[][..]
        } else {
            buffer_slice(input)
        };
        renderer.render_guarded(inputs, buffer_slice(output));
    }
}

fn read_layout() -> Result<AggregateLayout, GroupError> {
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

/// A running group. Dropping it stops playback.
pub struct GroupSession {
    // The IOProc holds a raw pointer to this; it is freed only after stop.
    _renderer: Box<GroupRenderer>,
    gains: Arc<[AtomicU32]>,
    fault: Arc<AtomicBool>,
    panicked: Arc<AtomicBool>,
    info: LiveInfo,
    stopped: AtomicBool,
}

impl GroupSession {
    /// Validate the destinations, build the aggregate and start the IOProc.
    /// Refuses while the single-output live session runs. On any failure the
    /// tap and aggregate are destroyed and nothing else has changed.
    pub fn start(
        destinations: Vec<GroupDestination>,
        processor: Box<dyn StereoProcessor>,
    ) -> Result<Self, GroupError> {
        if ACTIVE.swap(true, Ordering::SeqCst) {
            return Err(GroupError::EngineBusy);
        }
        GROUP_ACTIVE.store(true, Ordering::SeqCst);
        let started = Self::start_engine(destinations, processor);
        if started.is_err() {
            // SAFETY: nf_group_stop takes no pointers and does nothing when no group is running, so
            // it is safe after a failed start_engine.
            unsafe { nf_group_stop() };
            GROUP_ACTIVE.store(false, Ordering::SeqCst);
            ACTIVE.store(false, Ordering::SeqCst);
        }
        started
    }

    fn start_engine(
        destinations: Vec<GroupDestination>,
        processor: Box<dyn StereoProcessor>,
    ) -> Result<Self, GroupError> {
        let uids = unique_devices(&destinations);
        let mut names = Vec::with_capacity(uids.len());
        let mut probed = Vec::with_capacity(uids.len());
        for uid in &uids {
            let name =
                CString::new(uid.as_str()).map_err(|_| GroupError::DeviceMissing(uid.clone()))?;
            let mut facts = DeviceFacts::default();
            // SAFETY: `name` is a NUL-terminated CString kept alive in `names` for the rest of this
            // function. `facts` is a local that the shim zeroes before filling and that is read
            // only when the probe returns 0.
            let found = unsafe { nf_group_probe_device(name.as_ptr(), &mut facts) } == 0;
            probed.push((uid.clone(), found.then_some(facts)));
            names.push(name);
        }
        let rate = check_devices(&destinations, &probed)?;
        let devices: Vec<(String, DeviceFacts)> = probed
            .into_iter()
            .filter_map(|(uid, facts)| facts.map(|facts| (uid, facts)))
            .collect();

        // shortcut: exclusions are resolved once at start, so an excluded app
        // launched mid-session is tapped until the group is played again;
        // reuse the live watcher if groups leave the experimental label.
        let excluded = if exclusions_supported() {
            resolve_bundles(&excluded_bundles()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let pointers: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).collect();
        let mut err = [0_i8; 512];
        // SAFETY: each entry of `pointers` is the buffer of a CString in `names`, and `names` lives
        // past the call. `excluded` is a live slice for its length. `err` is a 512-byte local.
        let created = unsafe {
            nf_group_create(
                pointers.as_ptr(),
                pointers.len() as u32,
                excluded.as_ptr(),
                excluded.len() as u32,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if created != 0 {
            return Err(GroupError::CoreAudio(last_error(&err)));
        }

        // The aggregate settles its rate and publishes the tap stream
        // asynchronously; poll until the layout validates or time runs out.
        let deadline = Instant::now() + LAYOUT_TIMEOUT;
        let (mapping, layout) = loop {
            let layout = read_layout()?;
            match plan_layout(&destinations, &devices, rate, &layout) {
                Ok(mapping) => break (mapping, layout),
                Err(error) if Instant::now() >= deadline => return Err(error),
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        };

        let gains: Arc<[AtomicU32]> = destinations
            .iter()
            .map(|destination| {
                AtomicU32::new(destination_gain(destination.trim_db, destination.muted).to_bits())
            })
            .collect();
        let fault = Arc::new(AtomicBool::new(false));
        let panicked = Arc::new(AtomicBool::new(false));
        let tap = mapping.tap as u32;
        let mut renderer = Box::new(GroupRenderer::new(
            mapping,
            processor,
            Arc::clone(&gains),
            Arc::clone(&fault),
            Arc::clone(&panicked),
            layout.sample_rate,
        ));
        let ctx = (&mut *renderer as *mut GroupRenderer).cast::<c_void>();
        let mut err = [0_i8; 512];
        // SAFETY: `renderer` is boxed, so its address is fixed, and it is stored in the session.
        // `ctx` therefore stays valid until nf_group_stop runs in stop or on the failure path
        // below. `render_callback` matches the shim's callback type, and `err` is a local with its
        // length.
        let started = unsafe {
            nf_group_start(
                Some(render_callback),
                ctx,
                layout.inputs.len() as u32,
                tap,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if started != 0 {
            // Tear down before `renderer` is freed.
            // SAFETY: nf_group_stop takes no pointers and returns only after the IOProc has
            // stopped, so no callback can use `renderer` once it is dropped.
            unsafe { nf_group_stop() };
            return Err(GroupError::CoreAudio(last_error(&err)));
        }
        Ok(Self {
            _renderer: renderer,
            gains,
            fault,
            panicked,
            info: LiveInfo {
                sample_rate: layout.sample_rate,
                buffer_frames: layout.buffer_frames,
            },
            stopped: AtomicBool::new(false),
        })
    }

    pub fn info(&self) -> LiveInfo {
        self.info
    }

    /// Set one destination's trim and mute; the IOProc ramps to it within one
    /// block. Returns false for an index outside the group.
    pub fn set_destination(&self, index: usize, trim_db: f64, muted: bool) -> bool {
        let Some(gain) = self.gains.get(index) else {
            return false;
        };
        gain.store(
            destination_gain(trim_db, muted).to_bits(),
            Ordering::Relaxed,
        );
        true
    }

    /// True once the IOProc saw buffers that no longer match the start
    /// layout. Output is silent from then on; the caller should stop.
    pub fn faulted(&self) -> bool {
        self.fault.load(Ordering::Relaxed)
    }

    /// True once processing panicked. Destinations have carried the tap
    /// uncorrected since then; start the group again to correct.
    pub fn panicked(&self) -> bool {
        self.panicked.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        !self.stopped.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        // SAFETY: nf_group_stop takes no pointers. `stopped` makes this run at most once, and
        // `renderer` is still owned by self and is freed only after this returns.
        unsafe { nf_group_stop() };
        GROUP_ACTIVE.store(false, Ordering::SeqCst);
        ACTIVE.store(false, Ordering::SeqCst);
    }
}

impl Drop for GroupSession {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fail_point;
    use crate::test_alloc::assert_no_alloc;

    fn destination(uid: &str, left: u32, right: u32) -> GroupDestination {
        GroupDestination {
            device_uid: uid.to_string(),
            left_channel: left,
            right_channel: right,
            trim_db: 0.0,
            muted: false,
        }
    }

    fn facts(outputs: u32, inputs: u32, rate: f64) -> DeviceFacts {
        DeviceFacts {
            alive: 1,
            output_channels: outputs,
            input_channels: inputs,
            nominal_rate: rate,
        }
    }

    fn stream(channels: u32, rate: f64) -> StreamFacts {
        StreamFacts {
            channels,
            float32: 1,
            sample_rate: rate,
        }
    }

    #[test]
    fn trim_is_attenuation_only_and_mute_is_silence() {
        assert_eq!(destination_gain(0.0, false), 1.0);
        assert!((destination_gain(-6.020_6, false) - 0.5).abs() < 1e-4);
        assert_eq!(destination_gain(6.0, false), 1.0);
        assert_eq!(destination_gain(-3.0, true), 0.0);
        assert_eq!(destination_gain(f64::NAN, false), 0.0);
        assert_eq!(destination_gain(f64::NEG_INFINITY, false), 0.0);
        assert_eq!(gain_target(2.0_f32.to_bits()), 1.0);
        assert_eq!(gain_target(f32::NAN.to_bits()), 0.0);
        assert_eq!(gain_target((-0.5_f32).to_bits()), 0.0);
    }

    #[test]
    fn devices_must_be_present_alive_and_share_a_rate() {
        let pair = [destination("a", 1, 2), destination("b", 1, 2)];
        let ok = [
            ("a".to_string(), Some(facts(2, 0, 48_000.0))),
            ("b".to_string(), Some(facts(2, 0, 48_000.2))),
        ];
        assert_eq!(check_devices(&pair, &ok), Ok(48_000.0));

        let missing = [ok[0].clone(), ("b".to_string(), None)];
        assert_eq!(
            check_devices(&pair, &missing),
            Err(GroupError::DeviceMissing("b".to_string()))
        );

        let mut dead = ok.clone();
        dead[1].1.as_mut().unwrap().alive = 0;
        assert_eq!(
            check_devices(&pair, &dead),
            Err(GroupError::DeviceDisconnected("b".to_string()))
        );

        let mut mismatch = ok.clone();
        mismatch[1].1.as_mut().unwrap().nominal_rate = 44_100.0;
        assert_eq!(
            check_devices(&pair, &mismatch),
            Err(GroupError::RateMismatch {
                first: 48_000.0,
                other: 44_100.0
            })
        );

        // One destination is a degraded group; none is nothing to play.
        assert_eq!(check_devices(&pair[..1], &ok[..1]), Ok(48_000.0));
        assert_eq!(check_devices(&[], &[]), Err(GroupError::TooFewDestinations));
    }

    #[test]
    fn channel_pairs_must_exist_and_not_overlap_on_one_device() {
        let devices = [("box".to_string(), Some(facts(8, 2, 48_000.0)))];
        let split = [destination("box", 1, 2), destination("box", 3, 4)];
        assert_eq!(check_devices(&split, &devices), Ok(48_000.0));

        let overlap = [destination("box", 1, 2), destination("box", 2, 3)];
        assert_eq!(
            check_devices(&overlap, &devices),
            Err(GroupError::ChannelsOverlap {
                uid: "box".to_string(),
                channel: 2
            })
        );

        for (left, right) in [(0, 1), (7, 9), (3, 3)] {
            let invalid = [destination("box", 1, 2), destination("box", left, right)];
            assert_eq!(
                check_devices(&invalid, &devices),
                Err(GroupError::ChannelsInvalid {
                    uid: "box".to_string(),
                    left,
                    right
                })
            );
        }
    }

    #[test]
    fn device_offsets_follow_streams_and_reject_straddling_layouts() {
        assert_eq!(device_offsets(&[2, 2], &[2, 2]), Some(vec![0, 2]));
        assert_eq!(device_offsets(&[2, 6, 2], &[8, 2]), Some(vec![0, 8]));
        assert_eq!(
            device_offsets(&[4], &[2, 2]),
            None,
            "stream straddles devices"
        );
        assert_eq!(device_offsets(&[2, 2, 2], &[2, 2]), None, "extra stream");
        assert_eq!(device_offsets(&[2], &[2, 2]), None, "missing stream");
    }

    fn two_device_layout() -> (
        Vec<GroupDestination>,
        Vec<(String, DeviceFacts)>,
        AggregateLayout,
    ) {
        let destinations = vec![destination("speakers", 1, 2), destination("box", 4, 3)];
        let devices = vec![
            ("speakers".to_string(), facts(2, 0, 48_000.0)),
            ("box".to_string(), facts(4, 2, 48_000.0)),
        ];
        let layout = AggregateLayout {
            sample_rate: 48_000.0,
            buffer_frames: 512,
            tap: stream(2, 48_000.0),
            outputs: vec![stream(2, 48_000.0), stream(4, 48_000.0)],
            inputs: vec![stream(2, 48_000.0), stream(2, 48_000.0)],
        };
        (destinations, devices, layout)
    }

    #[test]
    fn destinations_map_to_their_device_channel_pairs() {
        let (destinations, devices, layout) = two_device_layout();
        let mapping = plan_layout(&destinations, &devices, 48_000.0, &layout).expect("mapping");
        assert_eq!(mapping.outputs, vec![2, 4]);
        assert_eq!(mapping.tap, 1, "the tap is the last input stream");
        assert_eq!(
            mapping.destinations[0],
            [
                Slot {
                    buffer: 0,
                    channel: 0,
                    stride: 2
                },
                Slot {
                    buffer: 0,
                    channel: 1,
                    stride: 2
                }
            ]
        );
        // Swapped pair 4/3 on the second device.
        assert_eq!(
            mapping.destinations[1],
            [
                Slot {
                    buffer: 1,
                    channel: 3,
                    stride: 4
                },
                Slot {
                    buffer: 1,
                    channel: 2,
                    stride: 4
                }
            ]
        );
    }

    #[test]
    fn layout_validation_fails_closed() {
        let (destinations, devices, layout) = two_device_layout();
        let check =
            |layout: &AggregateLayout| plan_layout(&destinations, &devices, 48_000.0, layout);

        let mut tap_rate = layout.clone();
        tap_rate.tap.sample_rate = 44_100.0;
        assert_eq!(
            check(&tap_rate),
            Err(GroupError::TapRate {
                tap: 44_100.0,
                group: 48_000.0
            })
        );

        let mut not_float = layout.clone();
        not_float.outputs[1].float32 = 0;
        assert!(matches!(
            check(&not_float),
            Err(GroupError::UnsupportedLayout(_))
        ));

        let mut no_tap = layout.clone();
        no_tap.inputs.pop();
        assert!(matches!(
            check(&no_tap),
            Err(GroupError::UnsupportedLayout(_))
        ));

        let mut mono_tap = layout.clone();
        mono_tap.tap.channels = 1;
        assert!(matches!(
            check(&mono_tap),
            Err(GroupError::UnsupportedLayout(_))
        ));

        let mut settling = layout.clone();
        settling.sample_rate = 44_100.0;
        assert!(matches!(
            check(&settling),
            Err(GroupError::UnsupportedLayout(_))
        ));

        let mut huge = layout;
        huge.buffer_frames = 16_384;
        assert!(matches!(
            check(&huge),
            Err(GroupError::UnsupportedLayout(_))
        ));
    }

    struct Halve;

    impl StereoProcessor for Halve {
        fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
            for (out, sample) in output[..frames * 2].iter_mut().zip(input) {
                *out = sample * 0.5;
            }
        }
    }

    struct Buffers {
        storage: Vec<Vec<f32>>,
        channels: Vec<u32>,
    }

    impl Buffers {
        fn new(channels: &[u32], frames: usize, fill: f32) -> Self {
            Self {
                storage: channels
                    .iter()
                    .map(|count| vec![fill; *count as usize * frames])
                    .collect(),
                channels: channels.to_vec(),
            }
        }

        fn list(&mut self) -> Vec<AudioBuffer> {
            self.storage
                .iter_mut()
                .zip(&self.channels)
                .map(|(data, channels)| AudioBuffer {
                    channels: *channels,
                    bytes: (data.len() * size_of::<f32>()) as u32,
                    data: data.as_mut_ptr().cast(),
                })
                .collect()
        }
    }

    fn renderer(gains: &[f32]) -> (GroupRenderer, Arc<[AtomicU32]>, Arc<AtomicBool>) {
        renderer_with(Box::new(Halve), gains)
    }

    fn renderer_with(
        processor: Box<dyn StereoProcessor>,
        gains: &[f32],
    ) -> (GroupRenderer, Arc<[AtomicU32]>, Arc<AtomicBool>) {
        let (destinations, devices, layout) = two_device_layout();
        let mapping = plan_layout(&destinations, &devices, 48_000.0, &layout).expect("mapping");
        let gains: Arc<[AtomicU32]> = gains
            .iter()
            .map(|gain| AtomicU32::new(gain.to_bits()))
            .collect();
        let fault = Arc::new(AtomicBool::new(false));
        let renderer = GroupRenderer::new(
            mapping,
            processor,
            Arc::clone(&gains),
            Arc::clone(&fault),
            Arc::new(AtomicBool::new(false)),
            48_000.0,
        );
        (renderer, gains, fault)
    }

    const FRAMES: usize = 4;

    fn tap_input() -> Buffers {
        let mut input = Buffers::new(&[2, 2], FRAMES, 0.0);
        // Physical input stream holds noise that must never be played.
        input.storage[0].fill(0.9);
        for frame in 0..FRAMES {
            input.storage[1][frame * 2] = 0.2 * (frame + 1) as f32;
            input.storage[1][frame * 2 + 1] = -0.4;
        }
        input
    }

    #[test]
    fn a_tap_shorter_than_the_output_counts_an_underrun() {
        // Relaxed global counter: other tests may add to it, so only require growth.
        let (mut renderer, _, _) = renderer(&[1.0, 0.0]);
        let mut short = Buffers::new(&[2, 2], FRAMES - 1, 0.0);
        let mut output = Buffers::new(&[2, 4], FRAMES, 9.0);
        let before = dropouts::snapshot().underruns;
        let (inputs, outputs) = (short.list(), output.list());
        renderer.render(&inputs, &outputs);
        assert!(dropouts::snapshot().underruns > before);
    }

    #[test]
    fn processed_tap_reaches_each_pair_and_nothing_else() {
        let (mut renderer, _, fault) = renderer(&[1.0, 0.0]);
        let mut input = tap_input();
        let mut output = Buffers::new(&[2, 4], FRAMES, 9.0);
        let (inputs, outputs) = (input.list(), output.list());
        renderer.render(&inputs, &outputs);
        assert!(!fault.load(Ordering::Relaxed));
        for frame in 0..FRAMES {
            let left = 0.1 * (frame + 1) as f32;
            assert_eq!(output.storage[0][frame * 2], left);
            assert_eq!(output.storage[0][frame * 2 + 1], -0.2);
        }
        // The muted second destination and its unmapped channels are silent.
        assert!(output.storage[1].iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn trim_and_mute_ramp_across_one_block_then_hold_exactly() {
        let (mut renderer, gains, _) = renderer(&[1.0, 0.0]);
        let mut input = tap_input();
        let mut output = Buffers::new(&[2, 4], FRAMES, 0.0);
        gains[1].store(0.5_f32.to_bits(), Ordering::Relaxed);
        gains[0].store(0.0_f32.to_bits(), Ordering::Relaxed);

        let (inputs, outputs) = (input.list(), output.list());
        renderer.render(&inputs, &outputs);
        // Second destination: channels 4/3 (index 3 = left, 2 = right) ramp up.
        let ramp: Vec<f32> = (0..FRAMES)
            .map(|frame| output.storage[1][frame * 4 + 2])
            .collect();
        assert!(ramp.windows(2).all(|pair| pair[1].abs() >= pair[0].abs()));
        assert_eq!(ramp[FRAMES - 1], -0.2 * 0.5);
        // First destination ramps down to exact silence on the last frame.
        assert_eq!(output.storage[0][(FRAMES - 1) * 2 + 1], 0.0);

        renderer.render(&inputs, &outputs);
        for frame in 0..FRAMES {
            assert_eq!(
                output.storage[1][frame * 4 + 3],
                0.1 * (frame + 1) as f32 * 0.5
            );
            assert_eq!(output.storage[1][frame * 4 + 2], -0.2 * 0.5);
            assert_eq!(output.storage[0][frame * 2], 0.0);
        }
    }

    #[test]
    fn a_changed_buffer_layout_is_silent_and_faults() {
        let (mut renderer, _, fault) = renderer(&[1.0, 1.0]);
        let mut input = tap_input();
        // The second device disappeared: one output stream left.
        let mut output = Buffers::new(&[2], FRAMES, 9.0);
        let (inputs, outputs) = (input.list(), output.list());
        renderer.render(&inputs, &outputs);
        assert!(fault.load(Ordering::Relaxed));
        assert!(output.storage[0].iter().all(|sample| *sample == 0.0));
    }

    /// A buffer list in Core Audio's shape: a count, then the buffers. Read
    /// by `render_callback` through a pointer cast.
    #[repr(C)]
    #[allow(dead_code)]
    struct RawList<const N: usize> {
        count: u32,
        buffers: [AudioBuffer; N],
    }

    fn raw_list<const N: usize>(buffers: Vec<AudioBuffer>) -> RawList<N> {
        RawList {
            count: N as u32,
            buffers: buffers.try_into().expect("buffer count"),
        }
    }

    #[test]
    fn render_callback_does_not_allocate_across_blocks() {
        let (mut renderer, gains, _) = renderer(&[1.0, 1.0]);
        let mut input = tap_input();
        let mut output = Buffers::new(&[2, 4], FRAMES, 0.0);
        let input_list = raw_list::<2>(input.list());
        let mut output_list = raw_list::<2>(output.list());
        let ctx = (&mut renderer as *mut GroupRenderer).cast::<c_void>();
        for block in 0..8 {
            // A trim or mute change between blocks: one atomic store.
            gains[1].store((0.5 + 0.05 * block as f32).to_bits(), Ordering::Relaxed);
            // SAFETY: `ctx` points at `renderer`, which lives for the whole test. `input_list` and
            // `output_list` are locals that outlive the call and match the layout `render_callback`
            // reads.
            assert_no_alloc(|| unsafe {
                render_callback(
                    ctx,
                    (&input_list as *const RawList<2>).cast(),
                    (&mut output_list as *mut RawList<2>).cast(),
                )
            });
        }
        assert!(!renderer.panicked.load(Ordering::Relaxed));
        // The tap reached the first destination through the halving processor.
        assert_eq!(output.storage[0][0], 0.1);
    }

    #[test]
    fn a_panic_passes_the_tap_through_unprocessed_and_flags_it() {
        let (mut renderer, _, _) = renderer(&[1.0, 0.0]);
        let mut input = tap_input();
        let mut output = Buffers::new(&[2, 4], FRAMES, 9.0);
        let (inputs, outputs) = (input.list(), output.list());

        fail_point::arm();
        renderer.render_guarded(&inputs, &outputs);
        assert!(renderer.panicked.load(Ordering::Relaxed));
        // Unprocessed: the halving processor did not run, so the tap is intact.
        for frame in 0..FRAMES {
            assert_eq!(output.storage[0][frame * 2], 0.2 * (frame + 1) as f32);
            assert_eq!(output.storage[0][frame * 2 + 1], -0.4);
        }
        // The muted destination stays silent on the pass-through path.
        assert!(output.storage[1].iter().all(|sample| *sample == 0.0));

        // Later blocks keep passing through.
        renderer.render_guarded(&inputs, &outputs);
        assert_eq!(output.storage[0][0], 0.2);
    }
}
