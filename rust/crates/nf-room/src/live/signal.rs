use super::ONSET_FRACTION;
use crate::fft;
use crate::locate::{detect_arrival, Click};
use std::f64::consts::TAU;
use std::ops::Range;

/// Start of the direct sound of `click` in `recording`, for click starts in
/// `search`, and its SNR in dB. [`detect_arrival`] finds the first peak; the
/// envelope's rise through [`ONSET_FRACTION`] of that peak is then moved by the
/// same rise on a clean click. `None` when the rise is not clear, such as when
/// the recording starts inside it or the envelope before it stays high.
pub fn click_onset(recording: &[f64], click: &Click, search: Range<usize>) -> Option<(f64, f64)> {
    let found = detect_arrival(recording, click, search)?;
    let len = click.in_phase.len();
    let mut clean = vec![0.0; 3 * len];
    clean[len..2 * len].copy_from_slice(&click.in_phase);
    let clean_rise = len as f64 - rise_crossing(&envelope(&clean, click)?, len, usize::MAX)?;
    let max_rise = (2.0 * clean_rise).ceil() as usize;
    let peak = found.sample.round() as usize;
    let crossing = rise_crossing(&envelope(recording, click)?, peak, max_rise)?;
    Some((crossing + clean_rise, found.snr_db))
}

/// Highest `envelope` value from index `search_from` on, in dB over the median
/// of `envelope[..floor_end]`. `None` without a floor.
pub(crate) fn live_snr_db(envelope: &[f64], floor_end: usize, search_from: usize) -> Option<f64> {
    let mut floor = envelope.get(..floor_end)?.to_vec();
    floor.sort_by(f64::total_cmp);
    let median = *floor.get(floor.len() / 2)?;
    let peak = envelope
        .get(search_from..)?
        .iter()
        .copied()
        .fold(0.0, f64::max);
    (median > 0.0).then(|| 20.0 * (peak / median).log10())
}

/// Matched-filter envelope: index `k` is a click starting at `recording[k]`.
pub(crate) fn envelope(recording: &[f64], click: &Click) -> Option<Vec<f64>> {
    let len = click.in_phase.len();
    if len == 0 || recording.len() < len {
        return None;
    }
    let reversed = |signal: &[f64]| signal.iter().rev().copied().collect::<Vec<f64>>();
    let in_phase = fft::convolve(recording, &reversed(&click.in_phase)).ok()?;
    let quadrature = fft::convolve(recording, &reversed(&click.quadrature)).ok()?;
    Some(
        (len - 1..recording.len())
            .map(|n| in_phase[n].hypot(quadrature[n]))
            .collect(),
    )
}

/// Fractional index where `envelope` rises through [`ONSET_FRACTION`] of the
/// local peak at or next to `peak`, at most `max_rise` samples before it.
fn rise_crossing(envelope: &[f64], peak: usize, max_rise: usize) -> Option<f64> {
    let mut top = peak.min(envelope.len().checked_sub(1)?);
    while top + 1 < envelope.len() && envelope[top + 1] > envelope[top] {
        top += 1;
    }
    while top > 0 && envelope[top - 1] > envelope[top] {
        top -= 1;
    }
    let level = ONSET_FRACTION * envelope[top];
    let mut index = top;
    while index > 0 && envelope[index - 1] >= level {
        index -= 1;
        if top - index > max_rise {
            return None;
        }
    }
    if index == 0 || !level.is_finite() || level <= 0.0 {
        return None;
    }
    let (below, above) = (envelope[index - 1], envelope[index]);
    Some(index as f64 - 1.0 + (level - below) / (above - below))
}

/// Arrivals that keep one steady phase: the largest group within `tolerance`
/// of a period of each other, each indexed by whole periods from the first
/// kept one. `None` with fewer than three.
pub(crate) fn steady_clicks(
    arrivals: &[f64],
    period: f64,
    tolerance: f64,
) -> Option<Vec<(f64, f64)>> {
    let close = |a: f64, b: f64| {
        let distance = (a - b).rem_euclid(period);
        distance.min(period - distance) <= tolerance * period
    };
    let anchor = arrivals
        .iter()
        .copied()
        .max_by_key(|a| arrivals.iter().filter(|b| close(*a, **b)).count())?;
    let kept: Vec<f64> = arrivals
        .iter()
        .copied()
        .filter(|arrival| arrival.is_finite() && close(*arrival, anchor))
        .collect();
    let first = *kept.first()?;
    (kept.len() >= 3).then(|| {
        kept.iter()
            .map(|arrival| (((arrival - first) / period).round(), *arrival))
            .collect()
    })
}

/// Mean position of `values` on a circle of circumference `period`, in
/// `[0, period)`. `None` when empty or when the values spread too widely.
pub(crate) fn circular_phase(values: impl Iterator<Item = f64>, period: f64) -> Option<f64> {
    let (mut x, mut y, mut n) = (0.0_f64, 0.0_f64, 0.0_f64);
    for value in values {
        let angle = TAU * value / period;
        x += angle.cos();
        y += angle.sin();
        n += 1.0;
    }
    if n == 0.0 || x.hypot(y) / n < 0.99 {
        return None;
    }
    Some((y.atan2(x) / TAU * period).rem_euclid(period))
}
