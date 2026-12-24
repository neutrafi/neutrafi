//! Narrow, deep dips: cancellations, which EQ cannot fill. It would only waste
//! headroom and add ringing.

use super::FilterCaps;

/// The dips of a curve smoothed to 1/24 octave, as ranges in Hz.
///
/// A dip rises by the null depth of `caps` on both sides within half their null
/// width. Its range is where the curve is below half of that rise, so the
/// boost beside it stays.
///
/// 1/6 octave, which the designer works on, smears a dip until too little of
/// its depth is left. 1/48 octave shows a dip between any two modes.
pub fn narrow_nulls(
    frequencies_hz: &[f64],
    measured_db: &[f64],
    caps: &FilterCaps,
) -> Vec<(f64, f64)> {
    let mut nulls = Vec::new();
    if frequencies_hz.len() < 3 || caps.null_depth_db <= 0.0 {
        return nulls;
    }
    let reach = 2.0_f64.powf(caps.null_width_octaves / 2.0);
    // Between two points the curve is a line over log frequency.
    let level = |hz: f64| {
        let next = frequencies_hz
            .partition_point(|point| *point < hz)
            .clamp(1, frequencies_hz.len() - 1);
        let (from, to) = (frequencies_hz[next - 1], frequencies_hz[next]);
        let part = ((hz / from).ln() / (to / from).ln()).clamp(0.0, 1.0);
        measured_db[next - 1] + part * (measured_db[next] - measured_db[next - 1])
    };
    for index in 1..frequencies_hz.len() - 1 {
        let lowest = measured_db[index];
        if !(lowest < measured_db[index - 1] && lowest < measured_db[index + 1]) {
            continue;
        }
        let (from, to) = (frequencies_hz[index] / reach, frequencies_hz[index] * reach);
        let first = frequencies_hz.partition_point(|hz| *hz < from);
        let end = frequencies_hz.partition_point(|hz| *hz <= to);
        let highest = |points: &[f64], edge: f64| points.iter().copied().fold(edge, f64::max);
        let rise = highest(&measured_db[first..index], level(from))
            .min(highest(&measured_db[index..end], level(to)))
            - lowest;
        if rise < caps.null_depth_db {
            continue;
        }
        let half = lowest + rise / 2.0;
        // The frequency where the curve passes half between two points.
        let crossing = |below: usize, above: usize| {
            let part = (half - measured_db[below]) / (measured_db[above] - measured_db[below]);
            frequencies_hz[below] * (frequencies_hz[above] / frequencies_hz[below]).powf(part)
        };
        let (mut left, mut right) = (index - 1, index + 1);
        while measured_db[left] < half {
            left -= 1;
        }
        while measured_db[right] < half {
            right += 1;
        }
        nulls.push((crossing(left + 1, left), crossing(right - 1, right)));
    }
    nulls
}

/// The dips that are still plain in a curve smoothed to 1/6 octave, for a
/// measurement that comes without a finer curve.
///
/// shortcut: finds only the deepest dips, use [`narrow_nulls`] where there is a
/// finer curve. With a lower depth it takes the space between two modes for one.
pub fn smeared_nulls(
    frequencies_hz: &[f64],
    measured_db: &[f64],
    caps: &FilterCaps,
) -> Vec<(f64, f64)> {
    let caps = FilterCaps {
        null_depth_db: 0.6 * caps.null_depth_db,
        ..*caps
    };
    narrow_nulls(frequencies_hz, measured_db, &caps)
}
