use super::*;

const RATE: f64 = 48_000.0;

fn stream(channels: u32) -> InputStream {
    InputStream {
        channels,
        float32: 1,
        sample_rate: RATE,
    }
}

fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
    left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect()
}

fn published(apps: &[u32], total: u32) -> AppMixShared {
    let shared = AppMixShared::new();
    shared.publish(0, apps, total, RATE).expect("layout");
    shared
}

#[test]
fn app_gain_boosts_to_two_and_duck_stays_at_unity() {
    assert_eq!(clamp_app_gain(1.7), 1.7);
    assert_eq!(clamp_app_gain(3.0), 2.0);
    assert_eq!(clamp_app_gain(-0.2), 0.0);
    assert_eq!(clamp_app_gain(f32::NAN), 0.0);
    assert_eq!(clamp_app_gain(0.55), 0.55);
    assert_eq!(clamp_gain(1.7), 1.0);
    assert_eq!(clamp_gain(-0.2), 0.0);
    assert_eq!(clamp_gain(f32::NAN), 0.0);
    let shared = AppMixShared::new();
    shared.set_slot(0, 3.0, false, false);
    assert_eq!(f32::from_bits(shared.gains[0].load(Ordering::Relaxed)), 2.0);
    shared.set_slot(0, 0.8, true, false);
    assert_eq!(f32::from_bits(shared.gains[0].load(Ordering::Relaxed)), 0.0);
    shared.set_slot(MAX_APP_TAPS, 0.5, false, false); // out of range: ignored
    shared.set_ducking(true, 2.0);
    assert_eq!(
        f32::from_bits(shared.duck_gain.load(Ordering::Relaxed)),
        1.0
    );
}

#[test]
fn taps_are_the_trailing_streams_in_list_order() {
    // A 6-channel device input, then the main tap and two app taps.
    let streams = [stream(6), stream(2), stream(2), stream(2)];
    assert_eq!(
        tap_input_offsets(&streams, 1, 3, RATE),
        Some(vec![6, 8, 10])
    );
}

#[test]
fn device_inputs_that_look_like_taps_use_their_known_count() {
    // A loopback device contributes one stereo float input stream first.
    let one_device = [stream(2), stream(2), stream(2)];
    assert_eq!(tap_input_offsets(&one_device, 1, 2, RATE), Some(vec![2, 4]));
    // Two device input streams first, then the main and one app tap.
    let two_device = [stream(2), stream(2), stream(2), stream(2)];
    assert_eq!(tap_input_offsets(&two_device, 2, 2, RATE), Some(vec![4, 6]));
    // A non-stereo device input still shifts the tap offsets.
    let mono_device = [stream(1), stream(2), stream(2)];
    assert_eq!(
        tap_input_offsets(&mono_device, 1, 2, RATE),
        Some(vec![1, 3])
    );
}

#[test]
fn count_mismatches_are_rejected() {
    // One device input, two expected taps, but only one tap present.
    assert_eq!(tap_input_offsets(&[stream(2), stream(2)], 1, 2, RATE), None);
    // One extra stream beyond N plus taps.
    let extra = [stream(2), stream(2), stream(2), stream(2)];
    assert_eq!(tap_input_offsets(&extra, 1, 2, RATE), None);
    // N was too small, so the leading stereo device stream would be read as a tap.
    assert_eq!(tap_input_offsets(&extra, 0, 2, RATE), None);
    // Zero taps or zero aggregate rate never publishes a layout.
    assert_eq!(tap_input_offsets(&[stream(2)], 0, 0, RATE), None);
    assert_eq!(tap_input_offsets(&[stream(2), stream(2)], 0, 1, 0.0), None);
}

#[test]
fn tap_rate_is_the_taps_own_rate_and_all_taps_must_agree() {
    // Core Audio resamples a 48 kHz tap into a 96 kHz aggregate callback.
    let resampled = [stream(2), stream(2), stream(2)];
    assert_eq!(
        tap_input_offsets(&resampled, 1, 2, 96_000.0),
        Some(vec![2, 4])
    );
    // The tap streams must agree with each other on their native rate.
    let mut disagree = stream(2);
    disagree.sample_rate = 44_100.0;
    assert_eq!(
        tap_input_offsets(&[stream(2), stream(2), disagree], 1, 2, RATE),
        None
    );
    // Non-finite or non-positive tap rates are never taps.
    let mut bad = stream(2);
    bad.sample_rate = 0.0;
    assert_eq!(tap_input_offsets(&[stream(2), bad], 1, 1, RATE), None);
    bad.sample_rate = f64::NAN;
    assert_eq!(tap_input_offsets(&[stream(2), bad], 1, 1, RATE), None);
    // A trailing stream that is not stereo float32 is not a tap.
    let mut int = stream(2);
    int.float32 = 0;
    assert_eq!(tap_input_offsets(&[stream(2), int], 1, 1, RATE), None);
    let mut mono = stream(1);
    mono.float32 = 1;
    assert_eq!(tap_input_offsets(&[stream(2), mono], 1, 1, RATE), None);
}

#[test]
fn layout_validation_rejects_overlap_range_and_count() {
    assert!(validate_layout(0, &[2, 4], 6).is_ok());
    assert!(validate_layout(0, &[], 6).is_err());
    assert!(validate_layout(0, &[2; MAX_APP_TAPS + 1], 64).is_err());
    assert!(
        validate_layout(0, &[1], 6).is_err(),
        "overlaps the main tap"
    );
    assert!(
        validate_layout(0, &[2, 3], 6).is_err(),
        "overlaps another app"
    );
    assert!(validate_layout(0, &[2, 2], 6).is_err(), "duplicate pair");
    assert!(
        validate_layout(0, &[5], 6).is_err(),
        "right channel past the frame"
    );
    assert!(validate_layout(5, &[0], 6).is_err(), "main past the frame");
    assert!(validate_layout(0, &[u32::MAX - 1], u32::MAX).is_err());
}

#[test]
fn the_layout_is_published_once_before_the_first_callback() {
    let shared = AppMixShared::new();
    assert!(shared.publish(0, &[1], 4, RATE).is_err());
    assert!(
        !shared.is_published(),
        "a rejected layout stays unpublished"
    );
    shared.publish(0, &[2], 4, RATE).expect("first publish");
    assert!(shared.publish(0, &[2], 4, RATE).is_err(), "second publish");
    shared.unpublish();
    shared
        .publish(0, &[2], 4, RATE)
        .expect("re-armed after teardown");
    let mut mixer = AppMixer::new();
    let mut out = [0.0; 2];
    mixer.mix(&shared, [Channel::SILENT; 2], &[], &mut out, 1);
    shared.state.store(UNPUBLISHED, Ordering::Release);
    assert!(
        shared.publish(0, &[2], 4, RATE).is_err(),
        "callback already started"
    );
}

#[test]
fn mixing_sums_each_app_at_its_own_gain() {
    let shared = published(&[2, 4], 6);
    shared.set_slot(0, 0.5, false, false);
    shared.set_slot(1, 1.0, true, false);
    let main = interleave(&[0.1; 4], &[0.2; 4]);
    let app_a = interleave(&[0.4; 4], &[-0.4; 4]);
    let app_b = interleave(&[0.9; 4], &[0.9; 4]);
    let mut mixer = AppMixer::new();
    let mut out = [0.0; 8];
    mixer.mix(
        &shared,
        [Channel::new(&main, 2, 0), Channel::new(&main, 2, 1)],
        &[
            [Channel::new(&app_a, 2, 0), Channel::new(&app_a, 2, 1)],
            [Channel::new(&app_b, 2, 0), Channel::new(&app_b, 2, 1)],
        ],
        &mut out,
        4,
    );
    for frame in out.chunks(2) {
        assert!((frame[0] - (0.1 + 0.4 * 0.5)).abs() < 1e-6);
        assert!((frame[1] - (0.2 - 0.4 * 0.5)).abs() < 1e-6);
    }
}

#[test]
fn app_gain_above_unity_mixes_the_boost() {
    let shared = published(&[2], 4);
    shared.set_slot(0, 1.5, false, false);
    let main = interleave(&[0.0; 4], &[0.0; 4]);
    let app_data = interleave(&[0.4; 4], &[0.4; 4]);
    let mut mixer = AppMixer::new();
    let mut out = [0.0; 8];
    mixer.mix(
        &shared,
        [Channel::new(&main, 2, 0), Channel::new(&main, 2, 1)],
        &[[Channel::new(&app_data, 2, 0), Channel::new(&app_data, 2, 1)]],
        &mut out,
        4,
    );
    for frame in out.chunks(2) {
        assert!((frame[0] - 0.6).abs() < 1e-6);
        assert!((frame[1] - 0.6).abs() < 1e-6);
    }
}

#[test]
fn a_level_change_is_smoothed_not_stepped() {
    let shared = published(&[2], 4);
    let main: &'static [f32] = vec![0.0; 960].leak();
    let app: &'static [f32] = vec![1.0; 960].leak();
    let mut mixer = AppMixer::new();
    let mut out = vec![0.0; 960];
    let pairs = |data: &'static [f32]| [Channel::new(data, 2, 0), Channel::new(data, 2, 1)];
    mixer.mix(&shared, pairs(main), &[pairs(app)], &mut out, 480);
    assert!((out[0] - 1.0).abs() < 1e-6, "starts at the published gain");
    shared.set_slot(0, 0.0, true, false);
    mixer.mix(&shared, pairs(main), &[pairs(app)], &mut out, 480);
    let steps: Vec<f32> = out.chunks(2).map(|frame| frame[0]).collect();
    assert!(steps[0] > 0.9, "no jump on the first sample: {}", steps[0]);
    assert!(
        steps.windows(2).all(|pair| pair[1] <= pair[0]),
        "monotonic fade"
    );
    assert!(
        steps.windows(2).all(|pair| pair[0] - pair[1] < 0.01),
        "no zipper step"
    );
    // One 10 ms time constant: about 37 % left.
    assert!(steps[479] < 0.4, "follows the target: {}", steps[479]);
}

#[test]
fn talk_app_ducks_everything_else_with_attack_hold_and_release() {
    let shared = published(&[2, 4], 6);
    shared.set_slot(0, 1.0, false, true); // talk app
    shared.set_slot(1, 1.0, false, false); // music
    shared.set_ducking(true, 0.25);
    let block = 480; // 10 ms
    let main: &'static [f32] = vec![0.5; block * 2].leak();
    let music: &'static [f32] = vec![0.5; block * 2].leak();
    let speech: &'static [f32] = vec![0.3; block * 2].leak();
    let quiet: &'static [f32] = vec![0.0; block * 2].leak();
    let pair = |data: &'static [f32]| [Channel::new(data, 2, 0), Channel::new(data, 2, 1)];
    let mut mixer = AppMixer::new();
    let mut out = vec![0.0; block * 2];

    mixer.mix(
        &shared,
        pair(main),
        &[pair(quiet), pair(music)],
        &mut out,
        block,
    );
    assert_eq!(mixer.duck(), 1.0, "silence never ducks");

    let mut previous = 1.0;
    for _ in 0..30 {
        mixer.mix(
            &shared,
            pair(main),
            &[pair(speech), pair(music)],
            &mut out,
            block,
        );
        assert!(mixer.duck() <= previous);
        previous = mixer.duck();
        let steps: Vec<f32> = out.chunks(2).map(|frame| frame[0]).collect();
        assert!(
            steps
                .windows(2)
                .all(|pair| (pair[0] - pair[1]).abs() < 0.01),
            "smooth"
        );
    }
    assert!(
        (mixer.duck() - 0.25).abs() < 0.01,
        "settles at the duck level"
    );
    // The talk app itself is never ducked: main 0.5*d + music 0.5*d + speech 0.3.
    let expected = 0.5 * mixer.duck() * 2.0 + 0.3;
    assert!((out[block * 2 - 2] - expected).abs() < 1e-3);

    // Hold: a 100 ms pause between words keeps the duck engaged.
    for _ in 0..10 {
        mixer.mix(
            &shared,
            pair(main),
            &[pair(quiet), pair(music)],
            &mut out,
            block,
        );
    }
    assert!(
        mixer.duck() < 0.3,
        "held through a short pause: {}",
        mixer.duck()
    );
    // Release: back to unity once the call goes quiet.
    for _ in 0..400 {
        mixer.mix(
            &shared,
            pair(main),
            &[pair(quiet), pair(music)],
            &mut out,
            block,
        );
    }
    assert!(
        (mixer.duck() - 1.0).abs() < 1e-3,
        "released: {}",
        mixer.duck()
    );
}

#[test]
fn ducking_off_or_no_talk_app_leaves_the_mix_alone() {
    let shared = published(&[2], 4);
    shared.set_slot(0, 1.0, false, true);
    shared.set_ducking(false, 0.1);
    let speech: &'static [f32] = vec![0.9; 96].leak();
    let pair = [Channel::new(speech, 2, 0), Channel::new(speech, 2, 1)];
    let mut mixer = AppMixer::new();
    let mut out = vec![0.0; 96];
    for _ in 0..10 {
        mixer.mix(&shared, pair, &[pair], &mut out, 48);
    }
    assert_eq!(mixer.duck(), 1.0);
}

#[test]
fn mixing_reads_pairs_from_a_multi_buffer_list_and_sanitises() {
    #[repr(C)]
    struct List3 {
        count: u32,
        buffers: [AudioBuffer; 3],
    }
    // Buffer 0: a mono device input; 1: main tap; 2: app tap.
    let mut device = vec![9.0_f32; 4];
    let mut main = interleave(&[0.1; 4], &[0.2; 4]);
    let mut app = interleave(&[0.3, f32::NAN, 0.3, 0.3], &[0.3; 4]);
    let buffer = |channels: u32, data: &mut Vec<f32>| AudioBuffer {
        channels,
        bytes: (data.len() * 4) as u32,
        data: data.as_mut_ptr(),
    };
    let list = List3 {
        count: 3,
        buffers: [
            buffer(1, &mut device),
            buffer(2, &mut main),
            buffer(2, &mut app),
        ],
    };
    let shared = AppMixShared::new();
    shared.publish(1, &[3], 5, RATE).expect("layout");
    let mut mixer = AppMixer::new();
    let mut out = vec![0.0; 16];
    // SAFETY: `list` is a local `List3` (repr(C), the AudioBufferList layout) that lives for
    // the call and holds the three buffers its count reports.
    let frames = unsafe {
        mixer.mix_list(
            &shared,
            (&list as *const List3).cast::<AudioBufferList>(),
            &mut out,
        )
    };
    assert_eq!(frames, 4);
    assert!((out[0] - 0.4).abs() < 1e-6);
    assert!((out[1] - 0.5).abs() < 1e-6);
    assert!((out[2] - 0.1).abs() < 1e-6, "NaN sample becomes silence");
    shared.unpublish();
    assert_eq!(
        // SAFETY: `list` is the same live `List3` as above, valid for each call.
        unsafe {
            mixer.mix_list(
                &shared,
                (&list as *const List3).cast::<AudioBufferList>(),
                &mut out,
            )
        },
        0,
        "no published layout, no mix"
    );
    // SAFETY: `channel_at` accepts a null list and returns silence, so there is no pointer to
    // check.
    assert!(unsafe { channel_at(std::ptr::null(), 0) }.frames() == 0);
}
#[test]
fn app_peaks_are_lock_free_and_reset_on_poll() {
    let shared = published(&[2], 4);
    let main = interleave(&[0.0; 4], &[0.0; 4]);
    let app = interleave(&[0.4, -0.25, 0.1, 0.0], &[0.2, 0.7, 0.0, 0.0]);
    let mut mixer = AppMixer::new();
    let mut out = [0.0; 8];
    mixer.mix(
        &shared,
        [Channel::new(&main, 2, 0), Channel::new(&main, 2, 1)],
        &[[Channel::new(&app, 2, 0), Channel::new(&app, 2, 1)]],
        &mut out,
        4,
    );
    assert!((shared.take_peak(0) - 0.7).abs() < 1e-6);
    assert_eq!(shared.take_peak(0), 0.0);
    assert_eq!(shared.take_peak(MAX_APP_TAPS), 0.0);
}
