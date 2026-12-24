use super::AnalysisError;
use crate::fft;
use crate::sweep::BAND_EDGE_TAPER_OCTAVES;

/// The band every room sweep covers.
const SWEEP_BAND_HZ: (f64, f64) = (20.0, 20_000.0);

/// One-third-octave (or other fractional-octave) magnitude spectrum.
#[derive(Clone, Debug)]
pub struct MagnitudeSpectrum {
    sample_rate: u32,
    fft_size: usize,
    bins_db: Vec<f64>,
}

impl MagnitudeSpectrum {
    /// Sample rate used for the transform.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// FFT size (number of time samples).
    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    /// Number of one-sided bins.
    pub fn len(&self) -> usize {
        self.bins_db.len()
    }

    /// Whether the spectrum has no bins.
    pub fn is_empty(&self) -> bool {
        self.bins_db.is_empty()
    }

    /// Frequency of one-sided bin `index`.
    pub fn bin_frequency(&self, index: usize) -> Option<f64> {
        if index >= self.bins_db.len() {
            return None;
        }
        Some(index as f64 * f64::from(self.sample_rate) / self.fft_size as f64)
    }

    /// Magnitude in dB at one-sided bin `index`.
    pub fn bin_db(&self, index: usize) -> Option<f64> {
        self.bins_db.get(index).copied()
    }

    /// Magnitude in dB at an arbitrary frequency, linearly interpolated between
    /// bins. Returns `None` outside `[0, Nyquist]`.
    pub fn at(&self, frequency_hz: f64) -> Option<f64> {
        if !frequency_hz.is_finite() || frequency_hz < 0.0 {
            return None;
        }
        let nyquist = f64::from(self.sample_rate) * 0.5;
        if frequency_hz > nyquist || self.bins_db.len() < 2 {
            return None;
        }
        let position = frequency_hz / f64::from(self.sample_rate) * self.fft_size as f64;
        let lower = position.floor() as usize;
        if lower + 1 >= self.bins_db.len() {
            return self.bins_db.last().copied();
        }
        let fraction = position - lower as f64;
        let a = self.bins_db[lower];
        let b = self.bins_db[lower + 1];
        Some(a + (b - a) * fraction)
    }

    /// Magnitude curve on a logarithmic frequency grid, clipped to `[min, max]`
    /// and the Nyquist limit. Returns `(frequency_hz, db)` pairs.
    pub fn log_curve(&self, min_hz: f64, max_hz: f64, points: usize) -> Vec<(f64, f64)> {
        if points < 2 || !min_hz.is_finite() || !max_hz.is_finite() || min_hz <= 0.0 {
            return Vec::new();
        }
        let nyquist = f64::from(self.sample_rate) * 0.5;
        let high = max_hz.min(nyquist * 0.999);
        if high <= min_hz {
            return Vec::new();
        }
        let log_low = min_hz.ln();
        let log_high = high.ln();
        (0..points)
            .filter_map(|index| {
                let t = index as f64 / (points - 1) as f64;
                // `exp(ln(20))` is just below 20; a calibration file starts at 20.
                let hz = (log_low + (log_high - log_low) * t)
                    .exp()
                    .clamp(min_hz, high);
                self.at(hz).map(|db| (hz, db))
            })
            .collect()
    }

    /// Curve normalised to 0 dB at `reference_hz`, or `None` if the reference
    /// is outside the spectrum or the curve is empty.
    pub fn normalized_log_curve(
        &self,
        min_hz: f64,
        max_hz: f64,
        points: usize,
        reference_hz: f64,
    ) -> Option<Vec<(f64, f64)>> {
        let reference = self.at(reference_hz)?;
        let curve = self.log_curve(min_hz, max_hz, points);
        if curve.is_empty() {
            return None;
        }
        Some(
            curve
                .into_iter()
                .map(|(hz, db)| (hz, db - reference))
                .collect(),
        )
    }

    /// Curve smoothed to `1/fraction` octave, 0 dB at [`reference_level_db`].
    ///
    /// Each point is the mean power of every bin in its window. Single bins of
    /// a reverberant response differ by many dB, so neither the points nor the
    /// reference may be read from one bin. The sweep fades out at both ends of
    /// its band, so points there hold the nearest fully measured level.
    pub fn smoothed_log_curve(
        &self,
        min_hz: f64,
        max_hz: f64,
        points: usize,
        fraction: f64,
    ) -> Option<Vec<(f64, f64)>> {
        let grid = self.log_curve(min_hz, max_hz, points);
        if grid.is_empty() || self.bins_db.len() < 2 || !(1.0..=48.0).contains(&fraction) {
            return None;
        }
        let level = self.smoothed_level(fraction);
        let reference = reference_level_db(|hz| self.at(hz).map(|_| level(hz)))?;
        Some(
            grid.into_iter()
                .map(|(hz, _)| (hz, level(hz) - reference))
                .collect(),
        )
    }

    /// The level that is 0 dB on a [`Self::smoothed_log_curve`] of 1/6 octave.
    /// Two speakers compare by this: it leaves out what their curves already
    /// show, such as more treble from one of them.
    pub fn reference_db(&self) -> Option<f64> {
        if self.bins_db.len() < 2 {
            return None;
        }
        let level = self.smoothed_level(6.0);
        reference_level_db(|hz| self.at(hz).map(|_| level(hz)))
    }

    /// The level at any frequency, smoothed to `1/fraction` octave. Needs two bins.
    fn smoothed_level(&self, fraction: f64) -> impl Fn(f64) -> f64 + '_ {
        let bins = (0..self.bins_db.len()).map(|bin| bin as f64).collect();
        let power = PowerCurve::new(bins, &self.bins_db);
        let position = |hz: f64| hz / f64::from(self.sample_rate) * self.fft_size as f64;
        let (low, high) = full_band(f64::from(self.sample_rate) * 0.5);
        move |hz| {
            let (from, to) = window(hz, fraction, low, high);
            power.mean_db(position(from), position(to))
        }
    }

    /// Find the strongest local peak within `tolerance_hz` of `center_hz` and
    /// refine it by parabolic interpolation. Returns the refined frequency.
    pub fn peak_near(&self, center_hz: f64, tolerance_hz: f64) -> Option<f64> {
        if !center_hz.is_finite() || !tolerance_hz.is_finite() || tolerance_hz <= 0.0 {
            return None;
        }
        let low = (center_hz - tolerance_hz).max(0.0);
        let high = center_hz + tolerance_hz;
        let mut best_index = None;
        let mut best_db = f64::NEG_INFINITY;
        for (index, db) in self.bins_db.iter().enumerate() {
            let Some(frequency) = self.bin_frequency(index) else {
                continue;
            };
            if frequency < low || frequency > high {
                continue;
            }
            if *db > best_db {
                best_db = *db;
                best_index = Some(index);
            }
        }
        let index = best_index?;
        if index == 0 || index + 1 >= self.bins_db.len() {
            return self.bin_frequency(index);
        }
        let left = self.bins_db[index - 1];
        let center = self.bins_db[index];
        let right = self.bins_db[index + 1];
        let denominator = left - 2.0 * center + right;
        let offset = if denominator.abs() > 1e-12 {
            (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let spacing = f64::from(self.sample_rate) / self.fft_size as f64;
        Some((index as f64 + offset) * spacing)
    }
}

/// The part of the sweep's band that it plays at full level, up to `highest_hz`.
fn full_band(highest_hz: f64) -> (f64, f64) {
    let edge = 2.0_f64.powf(BAND_EDGE_TAPER_OCTAVES);
    (
        SWEEP_BAND_HZ.0 * edge,
        SWEEP_BAND_HZ.1.min(highest_hz) / edge,
    )
}

/// The smoothing window of `1/fraction` octave at `hz`, moved in at both ends to
/// stay between `low` and `high`.
fn window(hz: f64, fraction: f64, low: f64, high: f64) -> (f64, f64) {
    let half = 2.0_f64.powf(0.5 / fraction);
    (
        (hz / half).clamp(low, high / half),
        (hz * half).clamp(low * half, high),
    )
}

/// The power of a curve, a line from each point to the next, and its running
/// integral.
struct PowerCurve {
    at: Vec<f64>,
    power: Vec<f64>,
    area: Vec<f64>,
}

impl PowerCurve {
    /// Needs at least two points, in rising order of `at`.
    fn new(at: Vec<f64>, db: &[f64]) -> Self {
        let power: Vec<f64> = db.iter().map(|db| 10.0_f64.powf(db / 10.0)).collect();
        let mut area = vec![0.0; power.len()];
        for next in 1..power.len() {
            let width = at[next] - at[next - 1];
            area[next] = area[next - 1] + width * (power[next - 1] + power[next]) / 2.0;
        }
        Self { at, power, area }
    }

    fn integral(&self, to: f64) -> f64 {
        let next = self.at.partition_point(|at| *at <= to);
        let next = next.clamp(1, self.at.len() - 1);
        let last = next - 1;
        let slope = (self.power[next] - self.power[last]) / (self.at[next] - self.at[last]);
        let past = to - self.at[last];
        self.area[last] + past * self.power[last] + past * past / 2.0 * slope
    }

    fn mean_db(&self, from: f64, to: f64) -> f64 {
        10.0 * ((self.integral(to) - self.integral(from)) / (to - from)).log10()
    }
}

/// [`MagnitudeSpectrum::smoothed_log_curve`] for a curve from a file, whose
/// `(frequency_hz, db)` points can have any spacing.
///
/// The curve ends where the file does. `None` when the file is narrower than the
/// smoothing or has nothing between 500 Hz and 2 kHz.
pub fn smoothed_file_curve(
    curve: &[(f64, f64)],
    min_hz: f64,
    max_hz: f64,
    points: usize,
    fraction: f64,
) -> Option<Vec<(f64, f64)>> {
    let (first, last) = (curve.first()?.0, curve.last()?.0);
    let (from, to) = (min_hz.max(first), max_hz.min(last));
    let (low, high) = full_band(f64::INFINITY);
    let (low, high) = (low.max(first), high.min(last));
    if !(1.0..=48.0).contains(&fraction) || high <= low * 2.0_f64.powf(1.0 / fraction) {
        return None;
    }
    // Points further apart than the smoothing would leave straight lines of
    // power between them, which are not what a chart shows.
    let mut close = vec![curve[0]];
    for pair in curve.windows(2) {
        let ((hz, db), (next_hz, next_db)) = (pair[0], pair[1]);
        let steps = ((next_hz / hz).log2() * 48.0).ceil().max(1.0);
        close.extend((1..=steps as usize).map(|step| {
            let part = step as f64 / steps;
            (hz * (next_hz / hz).powf(part), db + (next_db - db) * part)
        }));
    }
    let (at, db): (Vec<f64>, Vec<f64>) = close.into_iter().unzip();
    let power = PowerCurve::new(at, &db);
    let level = |hz: f64| {
        let (from, to) = window(hz, fraction, low, high);
        power.mean_db(from, to)
    };
    let inside = |hz: &f64| (first..=last).contains(hz);
    let reference = reference_level_db(|hz| Some(hz).filter(inside).map(&level))?;
    Some(
        (log_frequencies(from, to, points).into_iter())
            // `exp(ln(20))` is just below 20.
            .map(|hz| hz.clamp(from, to))
            .map(|hz| (hz, level(hz) - reference))
            .collect(),
    )
}

/// Compute a magnitude spectrum from an impulse response.
///
/// The IR is zero-padded to the next power of two (at least 2048). No window is
/// applied, so axial modes are not broadened; use
/// [`frequency_dependent_window`] or [`window_direct_sound`] first when
/// reflection-free analysis is wanted.
pub fn magnitude_spectrum(
    ir: &[f64],
    sample_rate: u32,
) -> Result<MagnitudeSpectrum, AnalysisError> {
    if ir.is_empty() {
        return Err(AnalysisError::EmptyImpulseResponse);
    }
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(AnalysisError::InvalidSampleRate(sample_rate));
    }
    let fft_size = fft::next_power_of_two(ir.len().max(2048));
    let mut spectrum = fft::spectrum(ir, fft_size)?;
    // The DC bin carries no useful room information and can dominate a
    // non-zero-mean IR; remove it before reporting.
    if let Some(dc) = spectrum.first_mut() {
        dc.re = 0.0;
        dc.im = 0.0;
    }
    let bins_db = spectrum
        .into_iter()
        .map(|bin| {
            let magnitude = bin.norm();
            if magnitude > 0.0 && magnitude.is_finite() {
                20.0 * magnitude.log10()
            } else {
                -200.0
            }
        })
        .collect();
    Ok(MagnitudeSpectrum {
        sample_rate,
        fft_size,
        bins_db,
    })
}

/// Fractional-octave smoothing of a magnitude response.
///
/// Averaging is done in the power domain over a rectangular window in
/// log-frequency, which avoids the bias of averaging dB values. `fraction` is
/// the denominator: 3 is one-third octave, 6 is one-sixth, 48 is 1/48.
pub fn fractional_octave_smoothing(
    frequencies_hz: &[f64],
    db: &[f64],
    fraction: f64,
) -> Result<Vec<f64>, AnalysisError> {
    if frequencies_hz.len() != db.len() {
        return Err(AnalysisError::MismatchedLengths {
            frequencies: frequencies_hz.len(),
            values: db.len(),
        });
    }
    if frequencies_hz.is_empty() {
        return Ok(Vec::new());
    }
    if !fraction.is_finite() || !(1.0..=48.0).contains(&fraction) {
        return Err(AnalysisError::InvalidFraction(fraction));
    }
    if frequencies_hz.windows(2).any(|pair| {
        !pair[0].is_finite() || !pair[1].is_finite() || pair[0] <= 0.0 || pair[1] <= pair[0]
    }) {
        return Err(AnalysisError::NonIncreasingFrequencies);
    }
    if db.iter().any(|value| !value.is_finite()) {
        return Err(AnalysisError::NonFiniteValue);
    }

    let log_frequencies: Vec<f64> = frequencies_hz.iter().map(|hz| hz.ln()).collect();
    let half_width = (2.0_f64).ln() / (2.0 * fraction);
    let mut smoothed = Vec::with_capacity(db.len());
    for (index, center) in log_frequencies.iter().enumerate() {
        let low = center - half_width;
        let high = center + half_width;
        let mut weighted_power = 0.0;
        let mut weight_sum = 0.0;
        for other in 0..log_frequencies.len() {
            let point = log_frequencies[other];
            let lower_edge = if other == 0 {
                point - (log_frequencies[1] - point) / 2.0
            } else {
                (log_frequencies[other - 1] + point) / 2.0
            };
            let upper_edge = if other + 1 == log_frequencies.len() {
                point + (point - log_frequencies[other - 1]) / 2.0
            } else {
                (point + log_frequencies[other + 1]) / 2.0
            };
            let overlap = upper_edge.min(high) - lower_edge.max(low);
            if overlap <= 0.0 {
                continue;
            }
            weighted_power += overlap * 10.0_f64.powf(db[other] / 10.0);
            weight_sum += overlap;
        }
        smoothed.push(if weight_sum > 0.0 {
            10.0 * (weighted_power / weight_sum).log10()
        } else {
            db[index]
        });
    }
    Ok(smoothed)
}

/// Generate `points` logarithmically spaced frequencies.
pub fn log_frequencies(min_hz: f64, max_hz: f64, points: usize) -> Vec<f64> {
    if points < 2 || !min_hz.is_finite() || !max_hz.is_finite() || min_hz <= 0.0 || max_hz <= min_hz
    {
        return Vec::new();
    }
    let low = min_hz.ln();
    let high = max_hz.ln();
    (0..points)
        .map(|index| {
            let t = index as f64 / (points - 1) as f64;
            (low + (high - low) * t).exp()
        })
        .collect()
}

/// The level that is 0 dB on every room chart: the mean of `level` from 500 Hz
/// to 2 kHz, evenly spaced on a log axis. A reference at one frequency would let
/// a single reflection there move the whole curve against its target.
///
/// Frequencies where `level` is `None` are left out; `None` when all are.
pub fn reference_level_db(level: impl Fn(f64) -> Option<f64>) -> Option<f64> {
    let levels: Vec<f64> = (0..=48)
        .filter_map(|step| level(500.0 * 2.0_f64.powf(f64::from(step) / 24.0)))
        .collect();
    (!levels.is_empty()).then(|| levels.iter().sum::<f64>() / levels.len() as f64)
}
