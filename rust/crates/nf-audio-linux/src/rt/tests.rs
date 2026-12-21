use super::*;
use crate::StereoProcessor;
use std::sync::{Arc, Mutex};

#[cfg(test)]
#[global_allocator]
static ALLOCATOR: nf_test_support::counting_alloc::CountingAlloc =
    nf_test_support::counting_alloc::CountingAlloc;

/// Multiplies every sample by a gain and records each block's frame count.
struct Gain {
    gain: f32,
    calls: Arc<Mutex<Vec<usize>>>,
}

impl StereoProcessor for Gain {
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.calls.lock().expect("calls").push(frames);
        for (out, sample) in output.iter_mut().zip(input) {
            *out = sample * self.gain;
        }
    }
}

/// Scales samples without recording anything, so no allocation happens.
struct Scale(f32);

impl StereoProcessor for Scale {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        for (out, sample) in output.iter_mut().zip(input) {
            *out = sample * self.0;
        }
    }
}

struct Panics;

impl StereoProcessor for Panics {
    fn process(&mut self, _input: &[f32], _output: &mut [f32], _frames: usize) {
        panic!("injected processor panic");
    }
}

fn bytes(samples: &[f32]) -> Vec<u8> {
    let mut out = vec![0_u8; samples.len() * 4];
    write_f32le(samples, &mut out);
    out
}

fn gain(gain: f32) -> (Box<Gain>, Arc<Mutex<Vec<usize>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    (
        Box::new(Gain {
            gain,
            calls: calls.clone(),
        }),
        calls,
    )
}

#[test]
fn f32_round_trip_and_zero_fill_for_missing_input() {
    let src = bytes(&[0.25, -0.5, 1.0]);
    let mut dst = [9.0_f32; 4];
    read_f32le(&src, &mut dst);
    assert_eq!(dst, [0.25, -0.5, 1.0, 0.0]);
    let mut back = vec![0_u8; 8];
    write_f32le(&dst[..2], &mut back);
    assert_eq!(&back[..4], &0.25_f32.to_le_bytes());
    assert_eq!(&back[4..], &(-0.5_f32).to_le_bytes());
}

#[test]
fn processed_block_is_written_to_the_output_bytes() {
    let (proc_box, _) = gain(0.5);
    let mut render = Render::new(proc_box, 48_000.0);
    let faulted = AtomicBool::new(false);
    let input = bytes(&[1.0, -1.0, 0.5, 0.25]);
    let mut output = vec![0_u8; 16];
    render.render(&faulted, &input, &mut output);
    let mut got = [0.0_f32; 4];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.5, -0.5, 0.25, 0.125]);
    assert!(!faulted.load(Ordering::Relaxed));
}

#[test]
fn missing_input_frames_are_processed_as_silence() {
    let (proc_box, _) = gain(1.0);
    let mut render = Render::new(proc_box, 48_000.0);
    let faulted = AtomicBool::new(false);
    let input = bytes(&[0.5, 0.5]);
    let mut output = vec![0xff_u8; 16];
    render.render(&faulted, &input, &mut output);
    let mut got = [0.0_f32; 4];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.5, 0.5, 0.0, 0.0]);
}

#[test]
fn long_blocks_run_in_chunks_of_max_frames() {
    let (proc_box, calls) = gain(1.0);
    let mut render = Render::new(proc_box, 48_000.0);
    let faulted = AtomicBool::new(false);
    let frames = MAX_FRAMES * 2 + 5;
    let input = vec![0_u8; frames * BYTES_PER_FRAME];
    let mut output = vec![0_u8; frames * BYTES_PER_FRAME];
    render.render(&faulted, &input, &mut output);
    assert_eq!(
        *calls.lock().expect("calls"),
        vec![MAX_FRAMES, MAX_FRAMES, 5]
    );
}

#[test]
fn panic_sets_faulted_and_passes_input_through() {
    let mut render = Render::new(Box::new(Panics), 48_000.0);
    let faulted = AtomicBool::new(false);
    let input = bytes(&[0.1, 0.2, 0.3, 0.4]);
    let mut output = vec![0_u8; 16];
    render.render(&faulted, &input, &mut output);
    assert!(faulted.load(Ordering::Relaxed));
    let mut got = [0.0_f32; 4];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.1, 0.2, 0.3, 0.4]);
}

#[test]
fn faulted_engine_never_calls_the_processor_again() {
    let (proc_box, calls) = gain(0.0);
    let mut render = Render::new(proc_box, 48_000.0);
    let faulted = AtomicBool::new(true);
    let input = bytes(&[0.7, 0.7]);
    let mut output = vec![0_u8; 8];
    render.render(&faulted, &input, &mut output);
    let mut got = [0.0_f32; 2];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.7, 0.7]);
    assert!(calls.lock().expect("calls").is_empty());
}

#[test]
fn normal_block_does_not_allocate() {
    let mut render = Render::new(Box::new(Scale(0.5)), 48_000.0);
    let faulted = AtomicBool::new(false);
    let input = vec![0_u8; 256 * BYTES_PER_FRAME];
    let mut output = vec![0_u8; 256 * BYTES_PER_FRAME];
    nf_test_support::counting_alloc::assert_no_alloc(|| {
        render.render(&faulted, &input, &mut output);
    });
}

#[test]
fn short_or_empty_input_counts_underruns_and_a_panic_counts() {
    let mut render = Render::new(Box::new(Scale(1.0)), 48_000.0);
    let faulted = AtomicBool::new(false);
    let full = vec![0_u8; 16];
    let mut output = vec![0_u8; 16];
    let before = crate::dropout_snapshot();
    render.render(&faulted, &full, &mut output);
    render.render(&faulted, &[], &mut output);
    let after = crate::dropout_snapshot();
    assert!(after.underruns > before.underruns);

    let mut panicking = Render::new(Box::new(Panics), 48_000.0);
    panicking.render(&faulted, &full, &mut output);
    let after_panic = crate::dropout_snapshot();
    assert!(after_panic.panics > after.panics);
    assert_eq!(after_panic.overloads, 0);
}

#[test]
fn callback_flag_follows_the_guard_and_restores_on_drop() {
    std::thread::spawn(|| {
        assert!(!in_audio_callback());
        let outer = CallbackGuard::enter();
        assert!(in_audio_callback());
        {
            let _inner = CallbackGuard::enter();
            assert!(in_audio_callback());
        }
        assert!(in_audio_callback());
        drop(outer);
        assert!(!in_audio_callback());
    })
    .join()
    .expect("thread");
}
