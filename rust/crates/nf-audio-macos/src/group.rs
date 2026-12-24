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

use crate::mute::MuteGuard;
use crate::shim::{
    nf_group_create, nf_group_follow_buffer, nf_group_probe_device, nf_group_start, nf_group_stop,
};
use crate::{
    excluded_bundles, exclusions_supported, last_error, lock, resolve_bundles, LiveInfo,
    StereoProcessor, ACTIVE,
};
use std::ffi::{c_char, c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) mod layout;
mod render;
#[cfg(test)]
mod tests;

use layout::{check_devices, plan_layout, read_layout, unique_devices, DeviceFacts};
use render::{render_callback, GroupRenderer};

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
pub(crate) struct AudioBufferList {
    count: u32,
    buffers: [AudioBuffer; 1],
}

/// A running group. Dropping it stops playback.
pub struct GroupSession {
    // The IOProc holds a raw pointer to this; it is freed only after stop.
    _renderer: Box<GroupRenderer>,
    gains: Arc<[AtomicU32]>,
    fault: Arc<AtomicBool>,
    panicked: Arc<AtomicBool>,
    info: Mutex<LiveInfo>,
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
        // SAFETY: the shim takes no pointers. The aggregate exists and no IOProc runs yet.
        unsafe { nf_group_follow_buffer() };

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
            info: Mutex::new(LiveInfo {
                sample_rate: layout.sample_rate,
                buffer_frames: layout.buffer_frames,
            }),
            stopped: AtomicBool::new(false),
        })
    }

    pub fn info(&self) -> LiveInfo {
        *lock(&self.info)
    }

    /// Play with the buffer size now set on the first output, without a restart.
    /// Call it with no stop in progress.
    pub fn follow_buffer(&self) {
        // SAFETY: the shim takes no pointers, and only a running group has the ids it uses.
        let frames = unsafe { nf_group_follow_buffer() };
        if frames > 0 {
            lock(&self.info).buffer_frames = frames;
        }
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

    /// As [`stop_muted`](crate::MacAudioSession::stop_muted) of the live session.
    pub fn stop_muted(&self) -> Option<MuteGuard> {
        let muted = MuteGuard::with_saved_exclusions();
        self.stop();
        muted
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
