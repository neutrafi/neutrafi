//! Locating the measurement mic by sound.
//!
//! The desktop plays short band-limited clicks from each speaker; the arrival
//! time of each click gives the distance to that speaker. Positions found here
//! only guide the user. They never weight or select measurements (claim
//! positioning rules R1–R4 in `the positioning rules`).

use std::collections::VecDeque;
use std::ops::Range;

use crate::fft;
use crate::image_source::SPEED_OF_SOUND_M_S;

/// Frequency band of a locating click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickBand {
    /// Around 1 kHz: the default band.
    A,
    /// 2–4 kHz: sharper timing, less robust behind obstacles.
    B,
    /// 300–700 Hz: fallback when the others are masked.
    C,
}

impl ClickBand {
    /// Start frequency in Hz, end frequency in Hz and length in seconds.
    pub fn params(self) -> (f64, f64, f64) {
        match self {
            Self::A => (600.0, 1_800.0, 0.030),
            Self::B => (2_000.0, 4_000.0, 0.020),
            Self::C => (300.0, 700.0, 0.040),
        }
    }
}

/// A click and its quadrature copy (same envelope, phase shifted by 90°).
#[derive(Clone, Debug, PartialEq)]
pub struct Click {
    /// The signal to play.
    pub in_phase: Vec<f64>,
    /// Quadrature reference used only for detection.
    pub quadrature: Vec<f64>,
}

/// A Hann-windowed linear chirp across the band, peak amplitude 0.5.
pub fn click(band: ClickBand, sample_rate: u32) -> Click {
    let (start_hz, end_hz, seconds) = band.params();
    let fs = f64::from(sample_rate);
    let len = (seconds * fs).round().max(4.0) as usize;
    let mut in_phase = Vec::with_capacity(len);
    let mut quadrature = Vec::with_capacity(len);
    for n in 0..len {
        let t = n as f64 / fs;
        let phase = 2.0
            * std::f64::consts::PI
            * (start_hz * t + (end_hz - start_hz) * t * t / (2.0 * seconds));
        let window = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / (len - 1) as f64).cos();
        in_phase.push(0.5 * window * phase.sin());
        quadrature.push(0.5 * window * phase.cos());
    }
    Click {
        in_phase,
        quadrature,
    }
}

/// Where a click arrives in a recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    /// Fractional sample index in the recording where the click starts.
    pub sample: f64,
    /// Envelope value at the peak.
    pub peak: f64,
    /// Peak over the median envelope in the search window, in dB (≤ 120).
    pub snr_db: f64,
}

/// Find the direct-sound arrival of `click` in `recording`, looking for click
/// starts inside `search`. Returns `None` for silence or a window too short.
pub fn detect_arrival(recording: &[f64], click: &Click, search: Range<usize>) -> Option<Arrival> {
    let len = click.in_phase.len();
    if len < 4 || recording.len() < len || click.quadrature.len() != len {
        return None;
    }
    let reversed_in: Vec<f64> = click.in_phase.iter().rev().copied().collect();
    let reversed_quad: Vec<f64> = click.quadrature.iter().rev().copied().collect();
    let corr_in = fft::convolve(recording, &reversed_in).ok()?;
    let corr_quad = fft::convolve(recording, &reversed_quad).ok()?;
    // A click starting at recording[k] peaks at index k + len - 1.
    let last_start = recording.len() - len;
    let start = search.start.min(last_start);
    let end = search.end.min(last_start + 1);
    if end < start + 3 {
        return None;
    }
    let envelope: Vec<f64> = (start..end)
        .map(|k| {
            let i = corr_in[k + len - 1];
            let q = corr_quad[k + len - 1];
            (i * i + q * q).sqrt()
        })
        .collect();
    let max = envelope.iter().copied().fold(0.0_f64, f64::max);
    if !max.is_finite() || max <= 0.0 {
        return None;
    }
    let threshold = 0.5 * max;
    let index = (1..envelope.len() - 1).find(|&n| {
        envelope[n] >= threshold && envelope[n] >= envelope[n - 1] && envelope[n] >= envelope[n + 1]
    })?;
    let (a, b, c) = (envelope[index - 1], envelope[index], envelope[index + 1]);
    let denominator = a - 2.0 * b + c;
    let delta = if denominator.abs() > 1e-12 {
        (0.5 * (a - c) / denominator).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let mut sorted = envelope.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let snr_db = if median > 0.0 {
        (20.0 * (b / median).log10()).min(120.0)
    } else {
        120.0
    };
    Some(Arrival {
        sample: (start + index) as f64 + delta,
        peak: b,
        snr_db,
    })
}

/// Convert a sample count to metres of sound travel.
pub fn samples_to_metres(samples: f64, sample_rate: u32) -> f64 {
    samples / f64::from(sample_rate) * SPEED_OF_SOUND_M_S
}

/// Floor-plan geometry of the stereo pair for locating, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairGeometry {
    /// Left speaker on the floor plan (x, y).
    pub left: [f64; 2],
    /// Right speaker on the floor plan (x, y).
    pub right: [f64; 2],
    /// Height of the speakers' acoustic centres above the floor.
    pub speaker_height_m: f64,
    /// Assumed mic height: ear height at the seat.
    pub ear_height_m: f64,
    /// Any point on the listener's side of the speaker line.
    pub listener_side: [f64; 2],
}

/// A mic position solved from two ranges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    /// Floor-plan x in metres.
    pub x: f64,
    /// Floor-plan y in metres.
    pub y: f64,
    /// How far the two ranges miss a common point, in metres (0 when they meet).
    pub residual_m: f64,
}

/// Largest range mismatch [`solve_two_ranges`] accepts, in metres.
pub const MAX_RANGE_RESIDUAL_M: f64 = 0.25;

/// Solve the mic position from its distances to the left and right speakers.
///
/// Returns `None` for negative or non-finite ranges, speakers closer than
/// 5 cm, or ranges that miss each other by more than
/// [`MAX_RANGE_RESIDUAL_M`]. A smaller miss puts the fix on the speaker line.
pub fn solve_two_ranges(geometry: &PairGeometry, left_m: f64, right_m: f64) -> Option<Fix> {
    if !left_m.is_finite() || !right_m.is_finite() || left_m < 0.0 || right_m < 0.0 {
        return None;
    }
    let [lx, ly] = geometry.left;
    let [rx, ry] = geometry.right;
    let spacing = (rx - lx).hypot(ry - ly);
    if !spacing.is_finite() || spacing < 0.05 {
        return None;
    }
    let (ux, uy) = ((rx - lx) / spacing, (ry - ly) / spacing);
    let dz = geometry.speaker_height_m - geometry.ear_height_m;
    let horizontal = |range: f64| (range * range - dz * dz).max(0.0).sqrt();
    let (rho_l, rho_r) = (horizontal(left_m), horizontal(right_m));
    let along = (rho_l * rho_l - rho_r * rho_r + spacing * spacing) / (2.0 * spacing);
    let h_squared = rho_l * rho_l - along * along;
    let (h, residual_m) = if h_squared >= 0.0 {
        (h_squared.sqrt(), 0.0)
    } else {
        let gap = (spacing - rho_l - rho_r)
            .max((rho_l - rho_r).abs() - spacing)
            .max(0.0);
        (0.0, gap)
    };
    if residual_m > MAX_RANGE_RESIDUAL_M {
        return None;
    }
    let (nx, ny) = (-uy, ux);
    let [sx, sy] = geometry.listener_side;
    let sign = if (sx - lx) * nx + (sy - ly) * ny >= 0.0 {
        1.0
    } else {
        -1.0
    };
    Some(Fix {
        x: lx + along * ux + sign * h * nx,
        y: ly + along * uy + sign * h * ny,
        residual_m,
    })
}

/// Whether the live dot follows the mic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackingState {
    /// Recent fixes agree; the dot is reliable.
    Ok,
    /// Fixes are missing or rejected; the dot is a guess.
    Searching,
    /// No fix for too long; the dot is frozen until the next fix.
    Lost,
}

/// Settings for [`Tracker`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackerConfig {
    /// 1-sigma error of one fix on each axis, in metres.
    pub fix_sigma_m: f64,
    /// White-acceleration spectral density in m²/s³: how briskly a hand moves.
    pub accel_density: f64,
    /// Fixes further than this many sigmas from the prediction are ignored.
    pub gate_sigmas: f64,
    /// After this long without an accepted fix the dot is lost and the next
    /// fix restarts it.
    pub lost_after_s: f64,
    /// The dot is searching while its 1-sigma radius is above this, in metres.
    pub searching_radius_m: f64,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            fix_sigma_m: 0.03,
            accel_density: 0.5,
            gate_sigmas: 4.0,
            lost_after_s: 1.5,
            searching_radius_m: 0.15,
        }
    }
}

/// Smoothed position of the live dot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackState {
    /// Floor-plan x in metres.
    pub x_m: f64,
    /// Floor-plan y in metres.
    pub y_m: f64,
    /// 1-sigma radius in metres: sqrt of the summed x and y variances.
    pub uncertainty_m: f64,
    /// Tracking state.
    pub tracking: TrackingState,
}

/// Constant-velocity Kalman filter on one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    pos: f64,
    vel: f64,
    p00: f64,
    p01: f64,
    p11: f64,
}

impl Axis {
    fn new(pos: f64, sigma: f64) -> Self {
        Self {
            pos,
            vel: 0.0,
            p00: sigma * sigma,
            p01: 0.0,
            p11: 0.25,
        }
    }

    fn predict(&mut self, dt: f64, accel_density: f64) {
        self.pos += self.vel * dt;
        let p00 =
            self.p00 + dt * (2.0 * self.p01 + dt * self.p11) + accel_density * dt.powi(3) / 3.0;
        let p01 = self.p01 + dt * self.p11 + accel_density * dt * dt / 2.0;
        let p11 = self.p11 + accel_density * dt;
        self.p00 = p00;
        self.p01 = p01;
        self.p11 = p11;
    }

    fn update(&mut self, z: f64, r: f64) {
        let s = self.p00 + r;
        let k0 = self.p00 / s;
        let k1 = self.p01 / s;
        let innovation = z - self.pos;
        self.pos += k0 * innovation;
        self.vel += k1 * innovation;
        let (p00, p01, p11) = (self.p00, self.p01, self.p11);
        self.p00 = (1.0 - k0) * p00;
        self.p01 = (1.0 - k0) * p01;
        self.p11 = p11 - k1 * p01;
    }
}

/// Smooths fixes into the live dot.
#[derive(Clone, Debug, PartialEq)]
pub struct Tracker {
    config: TrackerConfig,
    axes: Option<[Axis; 2]>,
    since_fix_s: f64,
}

impl Tracker {
    /// A tracker with no position yet.
    pub fn new(config: TrackerConfig) -> Self {
        Self {
            config,
            axes: None,
            since_fix_s: 0.0,
        }
    }

    /// Advance by `dt_s` seconds and fold in `fix` if there is one. Returns
    /// `None` until the first fix.
    pub fn update(&mut self, dt_s: f64, fix: Option<Fix>) -> Option<TrackState> {
        let dt = if dt_s.is_finite() {
            dt_s.clamp(0.0, 10.0)
        } else {
            0.0
        };
        let config = self.config;
        let r = config.fix_sigma_m * config.fix_sigma_m;
        self.since_fix_s += dt;
        let lost = self.since_fix_s > config.lost_after_s;
        let restart = lost || self.axes.is_none();
        if let (true, Some(fix)) = (restart, fix) {
            self.axes = Some([
                Axis::new(fix.x, config.fix_sigma_m),
                Axis::new(fix.y, config.fix_sigma_m),
            ]);
            self.since_fix_s = 0.0;
        } else if let (false, Some(axes)) = (lost, self.axes.as_mut()) {
            for axis in axes.iter_mut() {
                axis.predict(dt, config.accel_density);
            }
            if let Some(fix) = fix {
                let sx = axes[0].p00 + r;
                let sy = axes[1].p00 + r;
                let ix = fix.x - axes[0].pos;
                let iy = fix.y - axes[1].pos;
                if (ix * ix / sx + iy * iy / sy).sqrt() <= config.gate_sigmas {
                    axes[0].update(fix.x, r);
                    axes[1].update(fix.y, r);
                    self.since_fix_s = 0.0;
                }
            }
        }
        let axes = self.axes.as_ref()?;
        let uncertainty_m = (axes[0].p00 + axes[1].p00).sqrt();
        let tracking = if self.since_fix_s > config.lost_after_s {
            TrackingState::Lost
        } else if uncertainty_m > config.searching_radius_m {
            TrackingState::Searching
        } else {
            TrackingState::Ok
        };
        Some(TrackState {
            x_m: axes[0].pos,
            y_m: axes[1].pos,
            uncertainty_m,
            tracking,
        })
    }
}

/// Running sums for one group of evenly timed clicks, relative to its first click.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct DriftGroup {
    origin: (f64, f64),
    n: f64,
    st: f64,
    sa: f64,
    stt: f64,
    sta: f64,
}

/// Estimates how fast the capture clock runs against playback.
///
/// Feed it clicks that should arrive evenly timed: a still mic hearing one
/// speaker, such as the grille step or a still capture spot. Each group keeps
/// its own offset; only the slope is pooled across groups.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DriftEstimator {
    groups: Vec<(u32, DriftGroup)>,
}

impl DriftEstimator {
    /// An estimator with no clicks.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one click: when it was scheduled (playback samples) and where it
    /// arrived (capture samples). Non-finite values are ignored.
    pub fn add(&mut self, group: u32, scheduled_sample: f64, arrival_sample: f64) {
        if !scheduled_sample.is_finite() || !arrival_sample.is_finite() {
            return;
        }
        let index = match self.groups.iter().position(|(id, _)| *id == group) {
            Some(index) => index,
            None => {
                self.groups.push((
                    group,
                    DriftGroup {
                        origin: (scheduled_sample, arrival_sample),
                        ..DriftGroup::default()
                    },
                ));
                self.groups.len() - 1
            }
        };
        let sums = &mut self.groups[index].1;
        let t = scheduled_sample - sums.origin.0;
        let a = arrival_sample - sums.origin.1;
        sums.n += 1.0;
        sums.st += t;
        sums.sa += a;
        sums.stt += t * t;
        sums.sta += t * a;
    }

    /// Capture samples per playback sample. `None` until groups with at least
    /// two clicks hold three clicks in all, or when the estimate is more than
    /// 1000 ppm from 1.
    pub fn clock_ratio(&self) -> Option<f64> {
        let mut sxx = 0.0;
        let mut sxy = 0.0;
        let mut points = 0.0;
        for (_, sums) in &self.groups {
            if sums.n < 2.0 {
                continue;
            }
            sxx += sums.stt - sums.st * sums.st / sums.n;
            sxy += sums.sta - sums.st * sums.sa / sums.n;
            points += sums.n;
        }
        if points < 3.0 || sxx <= 0.0 {
            return None;
        }
        let ratio = sxy / sxx;
        (ratio.is_finite() && (ratio - 1.0).abs() <= 1e-3).then_some(ratio)
    }

    /// Clock drift in parts per million; positive when the capture clock runs fast.
    pub fn drift_ppm(&self) -> Option<f64> {
        self.clock_ratio().map(|ratio| (ratio - 1.0) * 1e6)
    }
}

/// Distance in metres from a speaker to the mic for one click, undoing the
/// clock ratio and that speaker's loop latency (playback samples).
pub fn click_range_m(
    scheduled_sample: f64,
    arrival_sample: f64,
    clock_ratio: f64,
    latency_samples: f64,
    sample_rate: u32,
) -> f64 {
    samples_to_metres(
        arrival_sample / clock_ratio - scheduled_sample - latency_samples,
        sample_rate,
    )
}

/// Loop latency in playback samples from grille clicks `(scheduled, arrival)`,
/// with the mic `grille_distance_m` in front of the speaker. Uses the median.
pub fn grille_latency_samples(
    clicks: &[(f64, f64)],
    clock_ratio: f64,
    grille_distance_m: f64,
    sample_rate: u32,
) -> Option<f64> {
    if !clock_ratio.is_finite() || clock_ratio <= 0.0 {
        return None;
    }
    let mut lags: Vec<f64> = clicks
        .iter()
        .map(|(scheduled, arrival)| arrival / clock_ratio - scheduled)
        .filter(|lag| lag.is_finite())
        .collect();
    if lags.is_empty() {
        return None;
    }
    lags.sort_by(f64::total_cmp);
    let travel = grille_distance_m / SPEED_OF_SOUND_M_S * f64::from(sample_rate);
    Some(lags[lags.len() / 2] - travel)
}

/// Settings for [`StillnessDetector`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StillnessConfig {
    /// How long the ranges must hold steady, in seconds.
    pub window_s: f64,
    /// Largest spread (max − min) of one speaker's ranges inside the window, in metres.
    pub max_spread_m: f64,
    /// Fewest clicks at least one speaker needs inside the window.
    pub min_clicks: usize,
}

impl Default for StillnessConfig {
    fn default() -> Self {
        Self {
            window_s: 1.0,
            // Live click ranges jitter by about ±5 mm; the measure step rejects
            // a capture moved by more than 2 cm.
            max_spread_m: 0.02,
            min_clicks: 3,
        }
    }
}

/// Acoustic stillness from click timing only (positioning rule R5): the mic is
/// still when, over the last window, each speaker's click ranges stay within
/// a small spread. Positions and motion axes are not used.
#[derive(Clone, Debug, PartialEq)]
pub struct StillnessDetector {
    config: StillnessConfig,
    /// `(time_s, speaker, range_m)`, oldest first, within one window of the newest.
    clicks: VecDeque<(f64, usize, f64)>,
}

impl StillnessDetector {
    /// A detector with no clicks.
    pub fn new(config: StillnessConfig) -> Self {
        Self {
            config,
            clicks: VecDeque::new(),
        }
    }

    /// Add one click range from `speaker`, heard at `time_s`. Non-finite values
    /// and times before the newest click are ignored.
    pub fn add(&mut self, time_s: f64, speaker: usize, range_m: f64) {
        if !time_s.is_finite() || !range_m.is_finite() {
            return;
        }
        if self
            .clicks
            .back()
            .is_some_and(|(last, _, _)| time_s < *last)
        {
            return;
        }
        self.clicks.push_back((time_s, speaker, range_m));
        let oldest = time_s - self.config.window_s;
        while self
            .clicks
            .front()
            .is_some_and(|(time, _, _)| *time < oldest)
        {
            self.clicks.pop_front();
        }
    }

    /// Forget every click, after a stream gap or when tracking restarts.
    pub fn reset(&mut self) {
        self.clicks.clear();
    }

    /// Whether the mic has been still for the whole window ending at the newest click.
    pub fn is_still(&self) -> bool {
        let (Some(first), Some(last)) = (self.clicks.front(), self.clicks.back()) else {
            return false;
        };
        // The kept clicks must span most of the window, so a short burst can't pass.
        if last.0 - first.0 < 0.8 * self.config.window_s {
            return false;
        }
        let mut speakers: Vec<usize> = self.clicks.iter().map(|(_, speaker, _)| *speaker).collect();
        speakers.sort_unstable();
        speakers.dedup();
        let mut enough_clicks = false;
        for speaker in speakers {
            let (count, low, high) = self
                .clicks
                .iter()
                .filter(|(_, from, _)| *from == speaker)
                .fold(
                    (0_usize, f64::INFINITY, f64::NEG_INFINITY),
                    |(n, low, high), (_, _, range)| (n + 1, low.min(*range), high.max(*range)),
                );
            if high - low > self.config.max_spread_m {
                return false;
            }
            if count >= self.config.min_clicks {
                enough_clicks = true;
            }
        }
        enough_clicks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_source::add_white_noise;
    use crate::image_source::NoiseSpec;
    use crate::scenario::{Scenario, Speaker};

    #[test]
    fn clicks_have_the_planned_length_and_level() {
        let a = click(ClickBand::A, 48_000);
        assert_eq!(a.in_phase.len(), 1_440);
        assert_eq!(click(ClickBand::B, 48_000).in_phase.len(), 960);
        assert_eq!(click(ClickBand::C, 48_000).in_phase.len(), 1_920);
        assert!(a.in_phase.iter().all(|x| x.abs() <= 0.5));
        assert!(a.in_phase[0].abs() < 1e-9);
        assert!(a.in_phase[a.in_phase.len() - 1].abs() < 1e-9);
    }

    #[test]
    fn finds_a_clean_click_at_its_sample() {
        let click = click(ClickBand::A, 48_000);
        let mut recording = vec![0.0; 10_000];
        for (n, x) in click.in_phase.iter().enumerate() {
            recording[3_000 + n] += *x;
        }
        let arrival = detect_arrival(&recording, &click, 0..10_000).expect("arrival");
        assert!(
            (arrival.sample - 3_000.0).abs() < 0.05,
            "{}",
            arrival.sample
        );
    }

    #[test]
    fn the_search_window_selects_the_click() {
        let click = click(ClickBand::B, 48_000);
        let mut recording = vec![0.0; 12_000];
        for start in [2_000, 8_000] {
            for (n, x) in click.in_phase.iter().enumerate() {
                recording[start + n] += *x;
            }
        }
        let arrival = detect_arrival(&recording, &click, 5_000..12_000).expect("arrival");
        assert!(
            (arrival.sample - 8_000.0).abs() < 0.05,
            "{}",
            arrival.sample
        );
    }

    #[test]
    fn silence_has_no_arrival() {
        let click = click(ClickBand::A, 48_000);
        assert!(detect_arrival(&vec![0.0; 6_000], &click, 0..6_000).is_none());
        assert!(detect_arrival(&[0.0; 100], &click, 0..100).is_none());
    }

    #[test]
    fn room_arrivals_are_within_five_centimetres() {
        let scenario = Scenario::living_room();
        let fs = scenario.sample_rate;
        let offset = 4_800usize;
        let mut errors_m = Vec::new();
        for band in [ClickBand::A, ClickBand::B] {
            let click = click(band, fs);
            let mut excitation = vec![0.0; offset];
            excitation.extend_from_slice(&click.in_phase);
            excitation.extend(vec![0.0; 4_800]);
            for (index, mic) in scenario.seat_cluster().into_iter().enumerate() {
                for speaker in [Speaker::Left, Speaker::Right] {
                    let noise = NoiseSpec::new(30.0, 11 + index as u64).expect("noise");
                    let recording = scenario
                        .record(speaker, mic, &excitation, Some(noise), 0.0)
                        .expect("record");
                    let source = scenario.speaker(speaker);
                    let distance = ((source.x - mic.x).powi(2)
                        + (source.y - mic.y).powi(2)
                        + (source.z - mic.z).powi(2))
                    .sqrt();
                    let truth = offset as f64 + distance / SPEED_OF_SOUND_M_S * f64::from(fs);
                    let arrival = detect_arrival(&recording, &click, offset..offset + 2_400)
                        .expect("arrival");
                    errors_m.push(samples_to_metres((arrival.sample - truth).abs(), fs));
                }
            }
        }
        errors_m.sort_by(f64::total_cmp);
        let median = errors_m[errors_m.len() / 2];
        let worst = errors_m[errors_m.len() - 1];
        println!("arrival error median {median:.4} m, worst {worst:.4} m");
        assert!(median <= 0.02, "median {median}");
        assert!(worst <= 0.05, "worst {worst}");
    }

    fn living_geometry(listener_side: [f64; 2]) -> PairGeometry {
        let scenario = Scenario::living_room();
        PairGeometry {
            left: [scenario.left.x, scenario.left.y],
            right: [scenario.right.x, scenario.right.y],
            speaker_height_m: scenario.left.z,
            ear_height_m: scenario.seat.z,
            listener_side,
        }
    }

    fn distance(a: crate::image_source::Vec3, b: crate::image_source::Vec3) -> f64 {
        ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
    }

    /// Deterministic uniform noise in ±amplitude.
    fn noise_source(mut seed: u64) -> impl FnMut(f64) -> f64 {
        move |amplitude| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 2.0 * amplitude
        }
    }

    #[test]
    fn exact_ranges_solve_to_the_seat_cluster() {
        let scenario = Scenario::living_room();
        let geometry = living_geometry([2.5, 3.0]);
        for mic in scenario.seat_cluster() {
            let left = distance(scenario.left, mic);
            let right = distance(scenario.right, mic);
            let fix = solve_two_ranges(&geometry, left, right).expect("fix");
            let error = (fix.x - mic.x).hypot(fix.y - mic.y);
            // Spots 10 cm above or below ear height cost a few millimetres.
            assert!(error < 0.01, "error {error} at {mic:?}");
            assert_eq!(fix.residual_m, 0.0);
        }
    }

    #[test]
    fn the_listener_side_picks_the_mirror_point() {
        let scenario = Scenario::living_room();
        let left = distance(scenario.left, scenario.seat);
        let right = distance(scenario.right, scenario.seat);
        let fix = solve_two_ranges(&living_geometry([2.5, 0.0]), left, right).expect("fix");
        assert!((fix.x - 2.5).abs() < 1e-9, "{}", fix.x);
        assert!((fix.y - (2.0 * 0.7 - 3.1)).abs() < 1e-9, "{}", fix.y);
    }

    #[test]
    fn small_range_mismatches_land_on_the_speaker_line() {
        let mut geometry = living_geometry([2.5, 3.0]);
        geometry.ear_height_m = geometry.speaker_height_m;
        let touching = solve_two_ranges(&geometry, 1.0, 1.0).expect("touching");
        assert!((touching.x - 2.5).abs() < 1e-9 && (touching.y - 0.7).abs() < 1e-9);
        let short = solve_two_ranges(&geometry, 0.9, 0.9).expect("short");
        assert!(
            (short.residual_m - 0.2).abs() < 1e-9,
            "{}",
            short.residual_m
        );
        assert!((short.y - 0.7).abs() < 1e-9);
        assert!(solve_two_ranges(&geometry, 0.8, 0.8).is_none());
    }

    #[test]
    fn bad_ranges_have_no_fix() {
        let geometry = living_geometry([2.5, 3.0]);
        assert!(solve_two_ranges(&geometry, f64::NAN, 2.0).is_none());
        assert!(solve_two_ranges(&geometry, -1.0, 2.0).is_none());
        let mut same = geometry;
        same.right = same.left;
        assert!(solve_two_ranges(&same, 2.0, 2.0).is_none());
    }

    fn fix_at(x: f64, y: f64) -> Option<Fix> {
        Some(Fix {
            x,
            y,
            residual_m: 0.0,
        })
    }

    #[test]
    fn the_tracker_settles_on_a_still_mic() {
        let mut noise = noise_source(12_345);
        let mut tracker = Tracker::new(TrackerConfig::default());
        assert!(tracker.update(0.15, None).is_none());
        let mut state = None;
        for _ in 0..40 {
            state = tracker.update(0.15, fix_at(2.5 + noise(0.03), 3.1 + noise(0.03)));
        }
        let state = state.expect("state");
        let error = (state.x_m - 2.5).hypot(state.y_m - 3.1);
        assert!(error < 0.025, "error {error}");
        assert!(state.uncertainty_m < 0.05, "{}", state.uncertainty_m);
        assert_eq!(state.tracking, TrackingState::Ok);
    }

    #[test]
    fn the_tracker_follows_a_walking_mic() {
        let mut noise = noise_source(777);
        let mut tracker = Tracker::new(TrackerConfig::default());
        let mut worst = 0.0_f64;
        for step in 0..60 {
            let t = f64::from(step) * 0.15;
            let (x, y) = (1.0 + 0.3 * t, 3.0);
            let state = tracker
                .update(0.15, fix_at(x + noise(0.02), y + noise(0.02)))
                .expect("state");
            if t >= 2.0 {
                worst = worst.max((state.x_m - x).hypot(state.y_m - y));
                assert_eq!(state.tracking, TrackingState::Ok);
            }
        }
        assert!(worst < 0.05, "worst {worst}");
    }

    #[test]
    fn the_tracker_ignores_outliers_then_searches_and_loses() {
        let mut noise = noise_source(99);
        let mut tracker = Tracker::new(TrackerConfig::default());
        for _ in 0..30 {
            tracker.update(0.15, fix_at(2.5 + noise(0.02), 3.1 + noise(0.02)));
        }
        let outlier = tracker.update(0.15, fix_at(3.5, 3.1)).expect("state");
        assert!((outlier.x_m - 2.5).abs() < 0.05, "{}", outlier.x_m);
        assert_eq!(outlier.tracking, TrackingState::Ok);
        let mut state = outlier;
        for _ in 0..3 {
            state = tracker.update(0.15, None).expect("state");
        }
        assert_eq!(state.tracking, TrackingState::Searching);
        for _ in 0..7 {
            state = tracker.update(0.15, None).expect("state");
        }
        assert_eq!(state.tracking, TrackingState::Lost);
        let restarted = tracker.update(0.15, fix_at(1.0, 1.0)).expect("state");
        assert_eq!((restarted.x_m, restarted.y_m), (1.0, 1.0));
        assert_eq!(restarted.tracking, TrackingState::Ok);
    }

    #[test]
    fn drift_pools_groups_with_their_own_offsets() {
        let mut drift = DriftEstimator::new();
        assert!(drift.clock_ratio().is_none());
        let ratio = 1.0 - 20e-6;
        for k in 0..5 {
            let t = 1.0e6 + f64::from(k) * 14_400.0;
            drift.add(0, t, t * ratio + 500.0);
            drift.add(7, t + 3.0e7, (t + 3.0e7) * ratio + 9_000.0);
        }
        assert!((drift.drift_ppm().expect("ppm") + 20.0).abs() < 1e-6);
        drift.add(9, 5.0, 5.0);
        drift.add(1, f64::NAN, 1.0);
        assert!((drift.drift_ppm().expect("ppm") + 20.0).abs() < 1e-6);
    }

    #[test]
    fn ranges_undo_latency_and_drift() {
        let fs = 48_000;
        let ratio = 1.0 + 50e-6;
        let latency = 1_000.0;
        let scheduled = 10.0 * 48_000.0;
        let travel = 2.5 / SPEED_OF_SOUND_M_S * 48_000.0;
        let arrival = (scheduled + latency + travel) * ratio;
        assert!((click_range_m(scheduled, arrival, ratio, latency, fs) - 2.5).abs() < 1e-9);
        let grille_travel = 0.02 / SPEED_OF_SOUND_M_S * 48_000.0;
        let grille = [
            (0.0, (latency + grille_travel) * ratio),
            (14_400.0, (14_400.0 + latency + grille_travel) * ratio),
        ];
        let found = grille_latency_samples(&grille, ratio, 0.02, fs).expect("latency");
        assert!((found - latency).abs() < 1e-6, "{found}");
        assert!(grille_latency_samples(&[], ratio, 0.02, fs).is_none());
    }

    #[test]
    fn grille_then_seat_locates_within_plan_bounds() {
        let scenario = Scenario::living_room();
        let fs = scenario.sample_rate;
        let fs_f = f64::from(fs);
        let click = click(ClickBand::A, fs);
        let offset = 4_800usize;
        let ratio_true = 1.0 + 50e-6;
        let latency_true = |speaker: Speaker| match speaker {
            Speaker::Left => 1_234.5,
            Speaker::Right => 1_246.25,
        };
        let render = |speaker: Speaker, mic: crate::image_source::Vec3| {
            let mut excitation = vec![0.0; offset];
            excitation.extend_from_slice(&click.in_phase);
            excitation.extend(vec![0.0; 4_800]);
            scenario
                .record(speaker, mic, &excitation, None, 0.0)
                .expect("record")
        };
        let mut seed = 1_000u64;
        let mut arrival = |clean: &[f64], speaker: Speaker, scheduled: f64| {
            seed += 1;
            let noisy = add_white_noise(clean, 30.0, seed).expect("noise");
            let found = detect_arrival(&noisy, &click, offset..offset + 2_400).expect("arrival");
            (scheduled + latency_true(speaker) + found.sample - offset as f64) * ratio_true
        };

        // Grille step: the mic 2 cm in front of each speaker for 3 s.
        let grille_m = 0.02;
        let mut drift = DriftEstimator::new();
        let mut grille_clicks = [Vec::new(), Vec::new()];
        for (group, speaker) in [Speaker::Left, Speaker::Right].into_iter().enumerate() {
            let source = scenario.speaker(speaker);
            let mic = crate::image_source::Vec3::new(source.x, source.y + grille_m, source.z);
            let clean = render(speaker, mic);
            for k in 0..10 {
                let scheduled = (group as f64 * 3.5 + f64::from(k) * 0.3) * fs_f;
                let observed = arrival(&clean, speaker, scheduled);
                drift.add(group as u32, scheduled, observed);
                grille_clicks[group].push((scheduled, observed));
            }
        }
        let ratio = drift.clock_ratio().expect("ratio");
        let drift_ppm = drift.drift_ppm().expect("ppm");
        assert!((drift_ppm - 50.0).abs() < 1.0, "drift {drift_ppm}");
        let latency = [
            grille_latency_samples(&grille_clicks[0], ratio, grille_m, fs).expect("left"),
            grille_latency_samples(&grille_clicks[1], ratio, grille_m, fs).expect("right"),
        ];

        // A minute later at the seat, where uncorrected drift would cost a metre.
        let geometry = PairGeometry {
            left: [scenario.left.x, scenario.left.y],
            right: [scenario.right.x, scenario.right.y],
            speaker_height_m: scenario.left.z,
            ear_height_m: scenario.seat.z,
            listener_side: [scenario.seat.x, scenario.seat.y],
        };
        let mut errors_m = Vec::new();
        for (spot, mic) in scenario.seat_cluster().into_iter().enumerate() {
            let clean = [render(Speaker::Left, mic), render(Speaker::Right, mic)];
            for k in 0..4 {
                let left_at = (60.0 + spot as f64 * 2.0 + f64::from(k) * 0.3) * fs_f;
                let right_at = left_at + 0.15 * fs_f;
                let left_observed = arrival(&clean[0], Speaker::Left, left_at);
                let right_observed = arrival(&clean[1], Speaker::Right, right_at);
                let left_m = click_range_m(left_at, left_observed, ratio, latency[0], fs);
                let right_m = click_range_m(right_at, right_observed, ratio, latency[1], fs);
                let fix = solve_two_ranges(&geometry, left_m, right_m).expect("fix");
                errors_m.push((fix.x - mic.x).hypot(fix.y - mic.y));
            }
        }
        errors_m.sort_by(f64::total_cmp);
        let median = errors_m[errors_m.len() / 2];
        let p95 = errors_m[(errors_m.len() * 95).div_ceil(100) - 1];
        println!("seat fixes: median {median:.4} m, p95 {p95:.4} m");
        assert!(median <= 0.05, "median {median}");
        assert!(p95 <= 0.10, "p95 {p95}");
    }

    /// Deterministic jitter in −2..=+2 mm.
    fn jitter_m(i: usize) -> f64 {
        ((i * 7) % 5) as f64 * 0.001 - 0.002
    }

    /// Alternating clicks, 8 per second in all, from `start_s` for `seconds`.
    fn feed(
        detector: &mut StillnessDetector,
        start_s: f64,
        seconds: f64,
        range: impl Fn(f64, usize) -> f64,
    ) {
        let count = (seconds * 8.0).round() as usize;
        for i in 0..count {
            let time = start_s + i as f64 / 8.0;
            let speaker = i % 2;
            detector.add(time, speaker, range(time, speaker) + jitter_m(i));
        }
    }

    fn steady(_: f64, speaker: usize) -> f64 {
        if speaker == 0 {
            2.0
        } else {
            2.3
        }
    }

    #[test]
    fn a_still_mic_with_millimetre_jitter_is_still() {
        let mut detector = StillnessDetector::new(StillnessConfig::default());
        feed(&mut detector, 0.0, 1.25, steady);
        assert!(detector.is_still());
    }

    #[test]
    fn a_slowly_moving_mic_is_not_still() {
        let mut detector = StillnessDetector::new(StillnessConfig::default());
        // 3 cm/s towards speaker 0 and away from speaker 1.
        feed(&mut detector, 0.0, 1.5, |time, speaker| {
            if speaker == 0 {
                2.0 - 0.03 * time
            } else {
                2.3 + 0.03 * time
            }
        });
        assert!(!detector.is_still());
    }

    #[test]
    fn stillness_needs_a_full_window() {
        let mut detector = StillnessDetector::new(StillnessConfig::default());
        feed(&mut detector, 0.0, 0.5, steady);
        assert!(!detector.is_still());
        feed(&mut detector, 0.5, 0.75, steady);
        assert!(detector.is_still());
    }

    #[test]
    fn one_speaker_is_enough() {
        let mut detector = StillnessDetector::new(StillnessConfig::default());
        for i in 0..6 {
            detector.add(i as f64 * 0.25, 0, 1.8 + jitter_m(i));
        }
        assert!(detector.is_still());
    }

    #[test]
    fn a_jump_breaks_stillness_until_a_window_passes() {
        let mut detector = StillnessDetector::new(StillnessConfig::default());
        feed(&mut detector, 0.0, 1.25, steady);
        assert!(detector.is_still());
        detector.add(1.25, 0, 2.03);
        assert!(!detector.is_still());
        feed(&mut detector, 1.375, 1.25, |_, speaker| {
            if speaker == 0 {
                2.03
            } else {
                2.27
            }
        });
        assert!(detector.is_still());
    }

    #[test]
    fn bad_input_is_ignored_and_reset_clears() {
        let mut detector = StillnessDetector::new(StillnessConfig::default());
        feed(&mut detector, 0.0, 1.25, steady);
        detector.add(f64::NAN, 0, 2.0);
        detector.add(1.3, 0, f64::INFINITY);
        detector.add(0.2, 0, 5.0);
        assert!(detector.is_still());
        detector.reset();
        assert!(!detector.is_still());
    }
}
