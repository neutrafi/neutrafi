//! Realtime callback tests. The normal path must neither allocate nor free,
//! including after control-side target updates. A panic inside a callback
//! must pass audio through and set the engine's fault flag. The panic tests
//! run outside `assert_no_alloc`: the panic path may allocate.

use crate::app_mix::{AppMixShared, AppMixer, AudioBuffer, AudioBufferList};
use crate::test_alloc::assert_no_alloc;
use crate::{callback, fail_point, mix_block, CallbackContext, StereoProcessor};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

const FRAMES: usize = 64;
const RATE: f64 = 48_000.0;

/// The processing step under test: an atomic gain, read every block like a
/// published filter bank. Allocates nothing.
struct Gain {
    level: Arc<AtomicU32>,
    calls: Arc<AtomicUsize>,
}

impl StereoProcessor for Gain {
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let gain = f32::from_bits(self.level.load(Ordering::Relaxed));
        for (out, sample) in output[..frames * 2].iter_mut().zip(input) {
            *out = sample * gain;
        }
    }
}

struct Harness {
    context: Box<CallbackContext>,
    level: Arc<AtomicU32>,
    calls: Arc<AtomicUsize>,
}

impl Harness {
    fn new(gain: f32) -> Self {
        let level = Arc::new(AtomicU32::new(gain.to_bits()));
        let calls = Arc::new(AtomicUsize::new(0));
        let context = Box::new(CallbackContext {
            processor: Box::new(Gain {
                level: Arc::clone(&level),
                calls: Arc::clone(&calls),
            }),
            mixer: AppMixer::new(),
            faulted: AtomicBool::new(false),
        });
        Self {
            context,
            level,
            calls,
        }
    }

    fn ptr(&mut self) -> *mut c_void {
        (&mut *self.context as *mut CallbackContext).cast()
    }

    fn faulted(&self) -> bool {
        self.context.faulted.load(Ordering::Relaxed)
    }
}

/// Two stereo buffers in the shape Core Audio hands the IOProc: the main tap
/// first, then one app pair. `count` and `buffers` match `AudioBufferList`.
#[repr(C)]
#[allow(dead_code)] // read by the callbacks through a pointer cast
struct StereoPair {
    count: u32,
    buffers: [AudioBuffer; 2],
}

impl StereoPair {
    fn new(main: &mut [f32], app: &mut [f32]) -> Self {
        let bytes = (FRAMES * 2 * size_of::<f32>()) as u32;
        Self {
            count: 2,
            buffers: [
                AudioBuffer {
                    channels: 2,
                    bytes,
                    data: main.as_mut_ptr(),
                },
                AudioBuffer {
                    channels: 2,
                    bytes,
                    data: app.as_mut_ptr(),
                },
            ],
        }
    }

    fn as_list(&self) -> *const AudioBufferList {
        (self as *const Self).cast()
    }
}

fn published_layout() -> AppMixShared {
    let shared = AppMixShared::new();
    // Main tap at channel 0, one app pair at channel 2, four channels total.
    shared.publish(0, &[2], 4, RATE).expect("layout");
    shared
}

#[test]
fn process_callback_does_not_allocate_across_blocks() {
    let mut harness = Harness::new(0.5);
    let input = vec![0.25_f32; FRAMES * 2];
    let mut output = vec![0.0_f32; FRAMES * 2];
    let ptr = harness.ptr();
    for block in 0..8 {
        // A filter-bank update between blocks: one atomic store, as the
        // control side publishes it.
        harness
            .level
            .store((0.5 + 0.05 * block as f32).to_bits(), Ordering::Relaxed);
        // SAFETY: `ptr` is the harness's context pointer, alive for the whole test, and `input` and
        // `output` hold FRAMES * 2 samples as `callback` requires.
        assert_no_alloc(|| unsafe {
            callback(ptr, input.as_ptr(), output.as_mut_ptr(), FRAMES as u32)
        });
    }
    assert!(!harness.faulted());
    assert_eq!(harness.calls.load(Ordering::Relaxed), 8);
    // The last block ran at gain 0.5 + 7 * 0.05.
    let last = 0.5 + 0.05 * 7.0_f32;
    assert!((output[0] - 0.25 * last).abs() < 1e-6);
}

#[test]
fn mix_callback_does_not_allocate_across_blocks_or_layout_updates() {
    let mut harness = Harness::new(1.0);
    let shared = published_layout();
    let mut main = vec![0.3_f32; FRAMES * 2];
    let mut app = vec![0.2_f32; FRAMES * 2];
    let list = StereoPair::new(&mut main, &mut app);
    let mut mixed = vec![0.0_f32; FRAMES * 2];
    for block in 0..8 {
        // Live control updates between blocks: per-app gain, mute and ducking.
        shared.set_slot(0, 1.0 - 0.1 * block as f32, block % 2 == 1, block % 3 == 0);
        shared.set_ducking(block % 2 == 0, 0.5);
        // SAFETY: `list` is a `StereoPair` that lives for the call and is laid out as an
        // AudioBufferList, and `harness.context` is a live CallbackContext.
        let frames = assert_no_alloc(|| unsafe {
            mix_block(&mut harness.context, &shared, list.as_list(), &mut mixed)
        });
        assert_eq!(frames, FRAMES as u32);
    }
    assert!(!harness.faulted());
}

#[test]
fn a_panicking_process_block_passes_audio_through_and_faults() {
    let mut harness = Harness::new(0.0);
    let input: Vec<f32> = (0..FRAMES * 2).map(|i| i as f32 * 0.01).collect();
    let mut output = vec![9.0_f32; FRAMES * 2];
    let ptr = harness.ptr();

    fail_point::arm();
    // SAFETY: `ptr` is the harness's live context, and `input` and `output` hold FRAMES * 2
    // samples as `callback` requires.
    unsafe { callback(ptr, input.as_ptr(), output.as_mut_ptr(), FRAMES as u32) };
    assert!(harness.faulted());
    assert_eq!(output, input, "the panicked block passes through");

    // Later blocks skip processing and keep passing audio through, even with
    // a gain of zero that would otherwise silence them.
    output.fill(9.0);
    // SAFETY: as above: `ptr` is the harness's live context, and both buffers hold FRAMES * 2
    // samples.
    unsafe { callback(ptr, input.as_ptr(), output.as_mut_ptr(), FRAMES as u32) };
    assert_eq!(output, input, "faulted blocks pass through");
    assert_eq!(harness.calls.load(Ordering::Relaxed), 0);
}

#[test]
fn a_panicking_mix_block_copies_the_main_tap_and_faults() {
    let mut harness = Harness::new(1.0);
    let shared = published_layout();
    let mut main = vec![0.3_f32; FRAMES * 2];
    let mut app = vec![0.9_f32; FRAMES * 2];
    let list = StereoPair::new(&mut main, &mut app);
    let mut mixed = vec![0.0_f32; FRAMES * 2];

    fail_point::arm();
    // SAFETY: `list` is a live `StereoPair` laid out as an AudioBufferList, and `harness.context`
    // is a live CallbackContext.
    let frames = unsafe { mix_block(&mut harness.context, &shared, list.as_list(), &mut mixed) };
    assert_eq!(frames, FRAMES as u32);
    assert!(harness.faulted());
    assert!(
        mixed.iter().all(|sample| *sample == 0.3),
        "only the main tap passes; the app pair is left out"
    );

    // Still main-only on the next block, whatever the app levels say.
    shared.set_slot(0, 1.0, false, false);
    mixed.fill(0.0);
    // SAFETY: as above: `list` is a live `StereoPair` and `harness.context` is a live
    // CallbackContext.
    let frames = unsafe { mix_block(&mut harness.context, &shared, list.as_list(), &mut mixed) };
    assert_eq!(frames, FRAMES as u32);
    assert!(mixed.iter().all(|sample| *sample == 0.3));
}

unsafe extern "C" {
    fn nf_live_write_output(output: *mut AudioBufferList, stereo: *const f32, frames: u32) -> u32;
}

/// Writes one stereo block to two output buffers of `channels` channels each,
/// or only to the first when `buffers` is 1. Returns both buffers.
fn written(channels: u32, buffers: u32) -> (Vec<f32>, Vec<f32>) {
    let stereo: Vec<f32> = (0..FRAMES)
        .flat_map(|frame| [frame as f32, frame as f32 + 0.5])
        .collect();
    let samples = FRAMES * channels as usize;
    let (mut first, mut second) = (vec![0.0_f32; samples], vec![0.0_f32; samples]);
    let buffer = |data: &mut Vec<f32>| AudioBuffer {
        channels,
        bytes: (samples * size_of::<f32>()) as u32,
        data: data.as_mut_ptr(),
    };
    let mut list = StereoPair {
        count: buffers,
        buffers: [buffer(&mut first), buffer(&mut second)],
    };
    // SAFETY: `list` is laid out as an AudioBufferList with `buffers` entries, whose
    // data lives for the call, and `stereo` holds FRAMES stereo frames.
    let wanted = unsafe {
        nf_live_write_output(
            (&mut list as *mut StereoPair).cast(),
            stereo.as_ptr(),
            FRAMES as u32,
        )
    };
    assert_eq!(wanted, FRAMES as u32);
    (first, second)
}

#[test]
fn the_output_is_written_whatever_its_channel_layout() {
    let (stereo, _) = written(2, 1);
    assert_eq!(stereo[..4], [0.0, 0.5, 1.0, 1.5]);

    let (four, _) = written(4, 1);
    assert_eq!(four[..8], [0.0, 0.5, 0.0, 0.0, 1.0, 1.5, 0.0, 0.0]);

    let (left, right) = written(1, 2);
    assert_eq!((left[1], right[1]), (1.0, 1.5), "one stream per channel");

    let (mono, _) = written(1, 1);
    assert_eq!(mono[..2], [0.25, 1.25], "a mono output gets both channels");
}
