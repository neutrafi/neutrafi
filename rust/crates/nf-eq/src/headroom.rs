//! Shared automatic-headroom search.
//!
//! The plugin (`nf-plugin`) and the desktop live path both need the peak of a
//! whole composite response, correction and tone together, so that a full-scale
//! input never exceeds 0 dBFS. The search lives here so both paths measure the
//! same thing: a log grid from [`PEAK_GRID_MIN_HZ`] to just under Nyquist, the
//! ISO centres, and a golden-section refinement of every local maximum near the
//! best grid value.
//!
//! Control-thread only. The search evaluates a response closure many times and
//! allocates a grid, so it must never run on an audio thread.

use crate::GRAPHIC_FREQUENCIES_HZ;

/// Deepest automatic headroom cut, in dB.
///
/// The composite of a whole chain can stack more than the 24 dB of the
/// manual preamp range: every centre can carry +18 dB (correction +6 plus
/// target and user +12) and the peaks of neighbouring peaking bands add up
/// between centres. -48 dB is twice the deepest composite peak the stress
/// cases reach, so the clamp never hides a real overshoot in practice. It is a
/// floor against a pathological design, not a level the designer should aim
/// for; the stress tests assert that no case reaches it.
pub const MIN_AUTO_HEADROOM_DB: f32 = -48.0;

/// Margin left below 0 dBFS by the automatic cut, in dB. Measured processed
/// output sits a few 1e-4 dB above the analytic response (f32 coefficient and
/// response rounding), so the cut aims 0.005 dB under full scale.
pub const HEADROOM_MARGIN_DB: f32 = 0.005;

/// Composite peaks at or below this are treated as no overshoot. A flat chain
/// then gets exactly unity gain, so the bit-exact identity guarantees hold.
pub const HEADROOM_EPSILON_DB: f32 = 1.0e-4;

/// Points per octave of the composite peak search grid. 96 keeps the grid
/// step under 0.7 % of the frequency, and local maxima are refined anyway.
pub const PEAK_GRID_PER_OCTAVE: u32 = 96;

/// Lowest frequency searched for the composite peak.
pub const PEAK_GRID_MIN_HZ: f32 = 10.0;

/// Local maxima within this many dB of the best grid value are refined.
pub const PEAK_REFINE_WINDOW_DB: f32 = 1.0;

/// Automatic headroom gain for a branch whose composite peak is `peak_db`, in
/// dB (<= 0). The gain cancels the peak, less [`HEADROOM_MARGIN_DB`], clamped
/// to [`MIN_AUTO_HEADROOM_DB`]. A branch with no overshoot gets exactly 0 dB.
pub fn headroom_gain_db(peak_db: f32) -> f32 {
    if peak_db > HEADROOM_EPSILON_DB {
        (-(peak_db + HEADROOM_MARGIN_DB)).max(MIN_AUTO_HEADROOM_DB)
    } else {
        0.0
    }
}

/// Search the composite peak on a log grid from [`PEAK_GRID_MIN_HZ`] to just
/// under Nyquist, plus the ISO centres.
///
/// `response_db(channel, frequency_hz)` gives the response of one channel. The
/// search runs over both channels (0 and 1), so a per-channel stage counts only
/// where it plays. Returns the peak in dB and the frequency where it occurs.
///
/// Every local maximum of the grid within [`PEAK_REFINE_WINDOW_DB`] of the best
/// grid value is refined by a golden-section search between its neighbours.
/// The grid is coarse enough that a flat response costs one refinement, and fine
/// enough that a narrow composite peak is still a grid local maximum.
pub fn composite_peak(sample_rate: u32, response_db: impl Fn(usize, f32) -> f32) -> (f32, f32) {
    let top_hz = sample_rate as f32 * 0.5 * 0.999;
    let mut grid = Vec::new();
    let mut step = 0_u32;
    loop {
        let frequency_hz =
            PEAK_GRID_MIN_HZ * 2.0_f32.powf(step as f32 / PEAK_GRID_PER_OCTAVE as f32);
        if frequency_hz > top_hz {
            break;
        }
        grid.push(frequency_hz);
        step += 1;
    }
    grid.extend(
        GRAPHIC_FREQUENCIES_HZ
            .iter()
            .copied()
            .filter(|frequency_hz| *frequency_hz < top_hz),
    );
    grid.sort_by(f32::total_cmp);

    let mut best = (f32::NEG_INFINITY, PEAK_GRID_MIN_HZ);
    for channel in 0..2 {
        let values: Vec<f32> = grid
            .iter()
            .map(|frequency_hz| response_db(channel, *frequency_hz))
            .collect();
        let channel_max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        for (index, value) in values.iter().enumerate() {
            if *value > best.0 {
                best = (*value, grid[index]);
            }
        }
        let last = values.len() - 1;
        for index in 0..values.len() {
            let left = if index == 0 {
                f32::NEG_INFINITY
            } else {
                values[index - 1]
            };
            let right = if index == last {
                f32::NEG_INFINITY
            } else {
                values[index + 1]
            };
            let is_local_max = values[index] >= left && values[index] > right;
            if is_local_max && values[index] >= channel_max - PEAK_REFINE_WINDOW_DB {
                let low = grid[index.saturating_sub(1)];
                let high = grid[(index + 1).min(last)];
                let refined =
                    refine_peak(low, high, |frequency_hz| response_db(channel, frequency_hz));
                if refined.0 > best.0 {
                    best = refined;
                }
            }
        }
    }
    best
}

/// Golden-section maximum of `response_db` between `low_hz` and `high_hz`, in
/// the log-frequency domain. Returns the best (dB, Hz) found.
fn refine_peak(low_hz: f32, high_hz: f32, response_db: impl Fn(f32) -> f32) -> (f32, f32) {
    const INVPHI: f32 = 0.618_034;
    let frequency = |log2: f32| 2.0_f32.powf(log2);
    let (mut low, mut high) = (low_hz.log2(), high_hz.log2());
    let mut best = (f32::NEG_INFINITY, low_hz);
    let probe = |log2: f32, best: &mut (f32, f32)| {
        let hz = frequency(log2);
        let value = response_db(hz);
        if value > best.0 {
            *best = (value, hz);
        }
        value
    };
    let mut left = high - INVPHI * (high - low);
    let mut right = low + INVPHI * (high - low);
    let mut left_value = probe(left, &mut best);
    let mut right_value = probe(right, &mut best);
    for _ in 0..32 {
        if left_value > right_value {
            high = right;
            right = left;
            right_value = left_value;
            left = high - INVPHI * (high - low);
            left_value = probe(left, &mut best);
        } else {
            low = left;
            left = right;
            left_value = right_value;
            right = low + INVPHI * (high - low);
            right_value = probe(right, &mut best);
        }
    }
    best
}
