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
/// published filter bank, that is the software volume too. Allocates nothing.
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

    fn volume(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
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
            channels: [0, 1],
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
    let mut input = vec![0.25_f32; FRAMES * 2];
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
            callback(ptr, input.as_mut_ptr(), output.as_mut_ptr(), FRAMES as u32)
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
fn a_panicking_process_block_passes_audio_through_at_the_volume_and_faults() {
    let mut harness = Harness::new(0.25);
    let mut input: Vec<f32> = (0..FRAMES * 2).map(|i| i as f32 * 0.01).collect();
    let mut output = vec![9.0_f32; FRAMES * 2];
    let ptr = harness.ptr();

    fail_point::arm();
    // SAFETY: `ptr` is the harness's live context, and `input` and `output` hold FRAMES * 2
    // samples as `callback` requires.
    unsafe { callback(ptr, input.as_mut_ptr(), output.as_mut_ptr(), FRAMES as u32) };
    assert!(harness.faulted());
    let at = |level: f32| {
        input
            .iter()
            .map(|sample| sample * level)
            .collect::<Vec<_>>()
    };
    let (quarter, half) = (at(0.25), at(0.5));
    assert_eq!(output, quarter, "the panicked block passes through");

    // Later blocks skip processing, and the volume and the mute still work.
    for (level, expected) in [(0.5, half), (0.0, vec![0.0; FRAMES * 2])] {
        harness.level.store(f32::to_bits(level), Ordering::Relaxed);
        output.fill(9.0);
        // SAFETY: as above: `ptr` is the harness's live context, and both buffers hold
        // FRAMES * 2 samples.
        assert_no_alloc(|| unsafe {
            callback(ptr, input.as_mut_ptr(), output.as_mut_ptr(), FRAMES as u32)
        });
        assert_eq!(output, expected, "faulted blocks pass through at {level}");
    }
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

/// A route that leaves for channels 3 and 4 with the second block.
struct Moving(u16);

impl StereoProcessor for Moving {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        self.0 += 1;
        output.copy_from_slice(input);
    }

    fn channels(&self) -> [u16; 2] {
        if self.0 > 1 {
            [2, 3]
        } else {
            [0, 1]
        }
    }
}

#[test]
fn a_block_goes_to_the_channels_of_its_processor_also_after_a_fault() {
    let mut harness = Harness::new(1.0);
    harness.context.processor = Box::new(Moving(0));
    let mut input = vec![0.5_f32; FRAMES * 2];
    let mut output = vec![0.0_f32; FRAMES * 2];
    let ptr = harness.ptr();
    let mut seen = Vec::new();
    for block in 0..3 {
        if block == 2 {
            fail_point::arm();
        }
        // SAFETY: `ptr` is the harness's live context, and both buffers hold FRAMES * 2 samples.
        unsafe { callback(ptr, input.as_mut_ptr(), output.as_mut_ptr(), FRAMES as u32) };
        // SAFETY: as above; the callback is over, so nothing else uses the context.
        seen.push(unsafe { (*ptr.cast::<CallbackContext>()).channels });
    }
    assert_eq!(seen, [[0, 1], [2, 3], [2, 3]]);
    assert!(harness.faulted());
}
