//! Start alignment arithmetic. WASAPI reports positions in frames of a clock
//! frequency and QueryPerformanceCounter times already in 100 ns units, so no
//! QPC frequency is needed. Pure: the loops call these functions, tests run on
//! every platform.
//!
//! A frame's time is the QPC time of its stream position minus the stream's
//! frame count converted to 100 ns. Rounding is to the nearest unit, halves away
//! from zero.

/// 100 ns units per second: the unit of WASAPI QPC times.
const HNS_PER_SECOND: i128 = 10_000_000;

/// Time in 100 ns units spanned by `frames` at a clock of `frequency` frames a second.
/// A zero frequency spans nothing.
pub fn frames_to_hns(frames: u64, frequency: u64) -> i128 {
    if frequency == 0 {
        return 0;
    }
    round_div(i128::from(frames) * HNS_PER_SECOND, i128::from(frequency))
}

/// QPC time of frame 0 of a stream. `qpc` is the QPC time (100 ns units) at which the
/// stream was at `position` frames, from `IAudioClock::GetPosition` or a capture packet.
pub fn stream_origin_hns(qpc: u64, position: u64, frequency: u64) -> i128 {
    i128::from(qpc) - frames_to_hns(position, frequency)
}

/// Frames to shift the recording by so that its sample 0 falls on `render_start`.
/// Positive: the capture began later, so that many zero frames go in front.
/// Negative: the capture began earlier, so that many frames are dropped.
pub fn start_offset_frames(render_start: i128, capture_start: i128, sample_rate: u32) -> i64 {
    let offset = round_div(
        (capture_start - render_start) * i128::from(sample_rate),
        HNS_PER_SECOND,
    );
    i64::try_from(offset).unwrap_or(if offset < 0 { i64::MIN } else { i64::MAX })
}

/// How the first recorded frames change: `pad` zero frames before the capture,
/// or `skip` captured frames dropped. Only one is non-zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartShift {
    pub pad: usize,
    pub skip: usize,
}

/// The shift for an offset from [`start_offset_frames`].
pub fn start_shift(offset: i64) -> StartShift {
    StartShift {
        pad: usize::try_from(offset.max(0)).unwrap_or(0),
        skip: usize::try_from(offset.saturating_neg().max(0)).unwrap_or(0),
    }
}

/// A 100 ns QPC time as nanoseconds, the unit `nf-measure` reports.
pub fn to_nanoseconds(hns: u64) -> u64 {
    hns.saturating_mul(100)
}

/// `numerator / denominator` rounded to the nearest integer, halves away from zero.
/// The denominator is positive.
fn round_div(numerator: i128, denominator: i128) -> i128 {
    let half = denominator / 2;
    if numerator >= 0 {
        (numerator + half) / denominator
    } else {
        (numerator - half) / denominator
    }
}
