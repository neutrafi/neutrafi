//! Hardware-free checks of the start alignment arithmetic: clock frequency,
//! frames and 100 ns times, offsets in both directions, and rounding.

use nf_audio_windows::measurement::align::{
    frames_to_hns, start_offset_frames, start_shift, stream_origin_hns, to_nanoseconds, StartShift,
};

#[test]
fn one_second_of_frames_is_ten_million_hundred_nanoseconds() {
    assert_eq!(frames_to_hns(48_000, 48_000), 10_000_000);
    assert_eq!(frames_to_hns(44_100, 44_100), 10_000_000);
}

#[test]
fn frame_times_round_to_the_nearest_unit() {
    // 1 frame at 48 kHz is 208.33 units, 2 frames 416.67.
    assert_eq!(frames_to_hns(1, 48_000), 208);
    assert_eq!(frames_to_hns(2, 48_000), 417);
    // A clock at a different frequency than the sample rate still converts by its own clock.
    assert_eq!(frames_to_hns(480, 96_000), 50_000);
    assert_eq!(frames_to_hns(7, 0), 0);
}

#[test]
fn stream_origin_is_the_qpc_time_less_the_played_frames() {
    // At 1 s of QPC time, the stream had played 0.1 s: frame 0 was at 0.9 s.
    assert_eq!(stream_origin_hns(10_000_000, 4_800, 48_000), 9_000_000);
    assert_eq!(stream_origin_hns(10_000_000, 0, 48_000), 10_000_000);
}

#[test]
fn a_later_capture_pads_zeros_in_front() {
    // Capture starts 1 ms (48 frames at 48 kHz) after the render's frame 0.
    assert_eq!(start_offset_frames(0, 10_000, 48_000), 48);
    assert_eq!(start_offset_frames(5_000_000, 5_010_000, 48_000), 48);
}

#[test]
fn an_earlier_capture_drops_frames() {
    assert_eq!(start_offset_frames(10_000, 0, 48_000), -48);
}

#[test]
fn an_aligned_capture_needs_no_shift() {
    assert_eq!(start_offset_frames(123, 123, 48_000), 0);
    assert_eq!(start_shift(0), StartShift { pad: 0, skip: 0 });
}

#[test]
fn half_a_frame_rounds_away_from_zero() {
    // At 1 kHz a frame is 10 000 units, so 5 000 units is half a frame.
    assert_eq!(start_offset_frames(0, 5_000, 1_000), 1);
    assert_eq!(start_offset_frames(0, -5_000, 1_000), -1);
    assert_eq!(start_offset_frames(0, 4_999, 1_000), 0);
    assert_eq!(start_offset_frames(0, -4_999, 1_000), 0);
}

#[test]
fn sub_frame_offsets_round_to_the_nearest_frame() {
    // 10 100 units is 48.48 frames at 48 kHz, 10 110 is 48.53.
    assert_eq!(start_offset_frames(0, 10_100, 48_000), 48);
    assert_eq!(start_offset_frames(0, 10_110, 48_000), 49);
}

#[test]
fn shifts_split_the_offset_by_direction() {
    assert_eq!(start_shift(48), StartShift { pad: 48, skip: 0 });
    assert_eq!(start_shift(-48), StartShift { pad: 0, skip: 48 });
    assert_eq!(start_shift(i64::MIN).pad, 0);
    assert_eq!(start_shift(i64::MIN).skip, i64::MAX as usize);
}

#[test]
fn a_capture_offset_places_the_recording_on_the_render_timeline() {
    // Render frame 0 at R; the capture's sample 0 at R + 10 ms. After padding 480 zeros,
    // recording sample k sits at new index 480 + k, which is R + (480 + k) / 48 000 s.
    let render = 50_000_000_i128;
    let capture = render + 100_000;
    let pad = start_shift(start_offset_frames(render, capture, 48_000)).pad;
    assert_eq!(pad, 480);
    let sample_time = |index: i128| render + frames_to_hns(index as u64, 48_000);
    assert_eq!(sample_time(pad as i128), capture);
}

#[test]
fn qpc_nanoseconds_scale_by_one_hundred() {
    assert_eq!(to_nanoseconds(10), 1_000);
    assert_eq!(to_nanoseconds(u64::MAX), u64::MAX);
}
