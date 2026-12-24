use super::layout::*;
use super::*;
use crate::dropouts;
use crate::fail_point;
use crate::shim::double::{mac, turn};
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
    let check = |layout: &AggregateLayout| plan_layout(&destinations, &devices, 48_000.0, layout);

    let mut tap_rate = layout.clone();
    tap_rate.tap.sample_rate = 44_100.0;
    assert!(check(&tap_rate).is_ok());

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

#[test]
fn a_group_plays_with_the_buffer_chosen_for_its_first_output() {
    let _turn = turn();
    mac().output.buffer_frames = 128;
    let destinations = vec![destination("speakers", 1, 2), destination("box", 1, 2)];
    let group = GroupSession::start(destinations, Box::new(Halve)).expect("the double starts");
    assert_eq!(group.info().buffer_frames, 128, "at the start");
    mac().output.buffer_frames = 1024;
    group.follow_buffer();
    assert_eq!(group.info().buffer_frames, 1024, "while it plays");
}

struct Halve;

impl StereoProcessor for Halve {
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        for (out, sample) in output[..frames * 2].iter_mut().zip(input) {
            *out = sample * 0.5;
        }
    }

    fn volume(&self) -> f32 {
        0.25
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
fn a_panic_passes_the_tap_through_unprocessed_at_the_volume_and_flags_it() {
    let (mut renderer, _, _) = renderer(&[1.0, 0.0]);
    let mut input = tap_input();
    let mut output = Buffers::new(&[2, 4], FRAMES, 9.0);
    let (inputs, outputs) = (input.list(), output.list());

    fail_point::arm();
    renderer.render_guarded(&inputs, &outputs);
    assert!(renderer.panicked.load(Ordering::Relaxed));
    // The halving processor did not run: only its volume, a quarter, applies.
    for frame in 0..FRAMES {
        assert_eq!(
            output.storage[0][frame * 2],
            0.2 * (frame + 1) as f32 * 0.25
        );
        assert_eq!(output.storage[0][frame * 2 + 1], -0.1);
    }
    // The muted destination stays silent on the pass-through path.
    assert!(output.storage[1].iter().all(|sample| *sample == 0.0));

    // Later blocks keep passing through.
    renderer.render_guarded(&inputs, &outputs);
    assert_eq!(output.storage[0][0], 0.2 * 0.25);
}
