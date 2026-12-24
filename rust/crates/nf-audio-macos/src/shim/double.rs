//! Stands in for Core Audio in the unit tests: it keeps the order of the calls
//! and answers from a few fields.

use super::{FfiLiveProcess, ProcessFn, RenderFn};
use crate::group::layout::{DeviceFacts, FfiLayout, StreamFacts};
use crate::{lock, LiveInfo, MacAudioSession, StereoProcessor};
use std::ffi::{c_char, c_void};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub(crate) struct Mac {
    /// The calls that change what is heard, in order.
    pub(crate) calls: Vec<&'static str>,
    /// Calls that fail.
    pub(crate) broken: Vec<&'static str>,
    /// What the output has.
    pub(crate) output: LiveInfo,
    /// The output takes this rate while the next rebuild runs.
    pub(crate) rate_in_rebuild: Option<f64>,
    /// The processes the last mute tap left audible.
    pub(crate) audible: Vec<u32>,
    running: bool,
    group_outputs: u32,
    /// The buffer size of the aggregate: its own until it follows the output.
    group_frames: u32,
}

const NEW: Mac = Mac {
    calls: Vec::new(),
    broken: Vec::new(),
    output: LiveInfo {
        sample_rate: 48_000.0,
        buffer_frames: 512,
    },
    rate_in_rebuild: None,
    audible: Vec::new(),
    running: false,
    group_outputs: 0,
    group_frames: 0,
};

static MAC: Mutex<Mac> = Mutex::new(NEW);
static TURN: Mutex<()> = Mutex::new(());

/// Bundles and process objects of the apps that run.
pub(crate) const PLAYER: (&str, u32) = ("com.example.player", 41);
pub(crate) const RECORDER: (&str, u32) = ("com.example.recorder", 42);

/// A new Mac for one test. The others that use it, or a list the whole process
/// shares, wait for their turn.
pub(crate) fn turn() -> MutexGuard<'static, ()> {
    let turn = lock(&TURN);
    *mac() = NEW;
    turn
}

/// Lets the sound through as it is.
pub(crate) struct Through;

impl StereoProcessor for Through {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }
}

pub(crate) fn session() -> MacAudioSession {
    MacAudioSession::start(Box::new(Through)).expect("the double starts")
}

pub(crate) fn mac() -> MutexGuard<'static, Mac> {
    lock(&MAC)
}

/// Wait until another thread made the calls, and return them.
pub(crate) fn calls_after(last: &str) -> Vec<&'static str> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while mac().calls.last() != Some(&last) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    mac().calls.clone()
}

impl Mac {
    fn call(&mut self, name: &'static str) -> i32 {
        self.calls.push(name);
        if self.broken.contains(&name) {
            -1
        } else {
            0
        }
    }
}

pub(crate) unsafe fn nf_live_probe(info: *mut LiveInfo, _err: *mut c_char, _len: usize) -> i32 {
    // SAFETY: the caller passes a live record, as to the shim.
    unsafe { *info = mac().output };
    0
}

pub(crate) unsafe fn nf_live_start_excluding(
    _objects: *const u32,
    _count: u32,
    _process: Option<ProcessFn>,
    _ctx: *mut c_void,
    info: *mut LiveInfo,
    _err: *mut c_char,
    _len: usize,
) -> i32 {
    let mut mac = mac();
    let code = mac.call("start");
    mac.running = code == 0;
    // SAFETY: the caller passes a live record, as to the shim.
    unsafe { *info = mac.output };
    code
}

pub(crate) unsafe fn nf_live_rebuild(
    _objects: *const u32,
    _count: u32,
    info: *mut LiveInfo,
    _err: *mut c_char,
    _len: usize,
) -> i32 {
    let mut mac = mac();
    let code = mac.call("rebuild");
    mac.running = code == 0;
    if let Some(rate) = mac.rate_in_rebuild.take() {
        mac.output.sample_rate = rate;
    }
    // SAFETY: the caller passes a live record, as to the shim.
    unsafe { *info = mac.output };
    code
}

pub(crate) unsafe fn nf_live_stop() {
    let mut mac = mac();
    mac.call("stop");
    mac.running = false;
}

pub(crate) unsafe fn nf_live_is_running() -> bool {
    mac().running
}

pub(crate) unsafe fn nf_live_output_changed(rate: f64) -> bool {
    let mac = mac();
    mac.running && (mac.output.sample_rate - rate).abs() >= 0.5
}

pub(crate) unsafe fn nf_live_follow_buffer() -> u32 {
    mac().output.buffer_frames
}

pub(crate) unsafe fn nf_live_list_processes(
    out: *mut FfiLiveProcess,
    _capacity: u32,
    count: *mut u32,
    _err: *mut c_char,
    _len: usize,
) -> i32 {
    for (index, (bundle, object_id)) in [PLAYER, RECORDER].into_iter().enumerate() {
        let mut process = FfiLiveProcess {
            object_id,
            ..Default::default()
        };
        for (to, from) in process.bundle_id.iter_mut().zip(bundle.bytes()) {
            *to = from as c_char;
        }
        // SAFETY: the caller passes at least 64 records.
        unsafe { *out.add(index) = process };
    }
    // SAFETY: the caller passes a live counter.
    unsafe { *count = 2 };
    0
}

pub(crate) unsafe fn nf_live_process_listener_start(
    _callback: Option<unsafe extern "C" fn(*mut c_void)>,
    _ctx: *mut c_void,
    _err: *mut c_char,
    _len: usize,
) -> i32 {
    0
}

pub(crate) unsafe fn nf_live_process_listener_stop() {}

pub(crate) unsafe fn nf_mute_create(
    excluded: *const u32,
    count: u32,
    tap: *mut u32,
    _err: *mut c_char,
    _len: usize,
) -> i32 {
    let mut mac = mac();
    let code = mac.call("mute");
    if code == 0 {
        // SAFETY: the caller passes a live slice with its length, as to the shim.
        mac.audible = unsafe { std::slice::from_raw_parts(excluded, count as usize) }.to_vec();
        // SAFETY: the caller passes a live id. The number of calls so far is a new one each time.
        unsafe { *tap = mac.calls.len() as u32 };
    }
    code
}

pub(crate) unsafe fn nf_mute_destroy(_tap: u32) -> i32 {
    mac().call("unmute")
}

pub(crate) unsafe fn nf_group_probe_device(_uid: *const c_char, out: *mut DeviceFacts) -> i32 {
    let facts = DeviceFacts {
        alive: 1,
        output_channels: 2,
        input_channels: 0,
        nominal_rate: mac().output.sample_rate,
    };
    // SAFETY: the caller passes a live record, as to the shim.
    unsafe { *out = facts };
    0
}

pub(crate) unsafe fn nf_group_create(
    _uids: *const *const c_char,
    count: u32,
    _excluded: *const u32,
    _excluded_count: u32,
    _err: *mut c_char,
    _len: usize,
) -> i32 {
    let mut mac = mac();
    mac.group_outputs = count;
    mac.group_frames = 512;
    0
}

pub(crate) unsafe fn nf_group_read_layout(layout: *mut FfiLayout) -> i32 {
    let mac = mac();
    let stream = StreamFacts {
        channels: 2,
        float32: 1,
        sample_rate: mac.output.sample_rate,
    };
    // SAFETY: the caller passes a live record, as to the shim.
    let layout = unsafe { &mut *layout };
    layout.sample_rate = mac.output.sample_rate;
    layout.buffer_frames = mac.group_frames;
    layout.output_count = mac.group_outputs;
    layout.input_count = 1;
    layout.tap = stream;
    layout.outputs[..mac.group_outputs as usize].fill(stream);
    layout.inputs[0] = stream;
    0
}

pub(crate) unsafe fn nf_group_start(
    _render: Option<RenderFn>,
    _ctx: *mut c_void,
    _input_streams: u32,
    _tap_stream: u32,
    _err: *mut c_char,
    _len: usize,
) -> i32 {
    mac().call("group start")
}

pub(crate) unsafe fn nf_group_follow_buffer() -> u32 {
    let mut mac = mac();
    mac.group_frames = mac.output.buffer_frames;
    mac.group_frames
}

pub(crate) unsafe fn nf_group_stop() {
    mac().call("group stop");
}
