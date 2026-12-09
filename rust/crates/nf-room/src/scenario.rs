//! Deterministic synthetic listening rooms for regression tests: a stereo
//! pair, one seat, measurement spot layouts, noise and clock drift.

use std::f64::consts::PI;

use crate::image_source::{NoiseSpec, RoomError, ShoeboxDimensions, ShoeboxRoom, Vec3};

/// Which speaker of the stereo pair plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    /// Left speaker.
    Left,
    /// Right speaker.
    Right,
}

/// A shoebox room with a stereo pair and one listening seat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scenario {
    /// Room dimensions.
    pub dimensions: ShoeboxDimensions,
    /// Reverberation time in seconds.
    pub rt60_s: f64,
    /// Left speaker position.
    pub left: Vec3,
    /// Right speaker position.
    pub right: Vec3,
    /// Listening seat at ear height.
    pub seat: Vec3,
    /// Sample rate in Hz.
    pub sample_rate: u32,
}

impl Scenario {
    /// The reference living-room layout.
    pub fn living_room() -> Self {
        Self {
            dimensions: ShoeboxDimensions::new(5.0, 4.0, 2.6),
            rt60_s: 0.45,
            left: Vec3::new(1.5, 0.7, 1.0),
            right: Vec3::new(3.5, 0.7, 1.0),
            seat: Vec3::new(2.5, 3.1, 1.1),
            sample_rate: 48_000,
        }
    }

    /// The reference small-room layout.
    pub fn small_room() -> Self {
        Self {
            dimensions: ShoeboxDimensions::new(3.6, 3.0, 2.4),
            rt60_s: 0.3,
            left: Vec3::new(1.1, 0.5, 1.0),
            right: Vec3::new(2.5, 0.5, 1.0),
            seat: Vec3::new(1.8, 2.2, 1.1),
            sample_rate: 48_000,
        }
    }

    /// Position of one speaker of the stereo pair.
    pub fn speaker(&self, speaker: Speaker) -> Vec3 {
        match speaker {
            Speaker::Left => self.left,
            Speaker::Right => self.right,
        }
    }

    /// The seat plus six close offsets, seat first: seven spots in total.
    pub fn seat_cluster(&self) -> Vec<Vec3> {
        [
            (0.0, 0.0, 0.0),
            (-0.3, 0.0, 0.0),
            (0.3, 0.0, 0.0),
            (0.0, -0.3, 0.0),
            (0.0, 0.3, 0.0),
            (-0.15, 0.15, 0.1),
            (0.15, -0.15, -0.1),
        ]
        .into_iter()
        .map(|(dx, dy, dz)| self.at_offset(dx, dy, dz))
        .collect()
    }

    /// The seat plus eight spread offsets, seat first: nine spots in total.
    pub fn sofa_spread(&self) -> Vec<Vec3> {
        [
            (0.0, 0.0, 0.0),
            (-0.9, 0.0, 0.1),
            (-0.6, 0.0, -0.1),
            (-0.3, 0.0, 0.1),
            (0.3, 0.0, -0.1),
            (0.6, 0.0, 0.1),
            (0.9, 0.0, -0.1),
            (-0.45, 0.3, 0.0),
            (0.45, 0.3, 0.0),
        ]
        .into_iter()
        .map(|(dx, dy, dz)| self.at_offset(dx, dy, dz))
        .collect()
    }

    /// Simulate the impulse response from one speaker to a microphone spot.
    pub fn impulse(&self, speaker: Speaker, mic: Vec3) -> Result<Vec<f64>, RoomError> {
        ShoeboxRoom::with_rt60(
            self.dimensions,
            self.rt60_s,
            self.speaker(speaker),
            mic,
            self.sample_rate,
        )?
        .simulate()
    }

    /// Record the excitation through the room, optionally with noise, and
    /// apply the capture-clock drift.
    ///
    /// Drift is applied last, after noise.
    pub fn record(
        &self,
        speaker: Speaker,
        mic: Vec3,
        excitation: &[f64],
        noise: Option<NoiseSpec>,
        drift_ppm: f64,
    ) -> Result<Vec<f64>, RoomError> {
        let room = ShoeboxRoom::with_rt60(
            self.dimensions,
            self.rt60_s,
            self.speaker(speaker),
            mic,
            self.sample_rate,
        )?;
        let recording = room.render_sweep(excitation, noise)?;
        Ok(apply_clock_drift(&recording, drift_ppm))
    }

    fn at_offset(&self, dx: f64, dy: f64, dz: f64) -> Vec3 {
        Vec3::new(self.seat.x + dx, self.seat.y + dy, self.seat.z + dz)
    }
}

/// Simulate a capture clock that differs from the playback clock.
///
/// `drift_ppm > 0` means the capture clock runs fast: the output holds
/// `1 + drift_ppm * 1e-6` samples per input sample, so an event at input
/// sample `n` lands at output sample `n * (1 + drift_ppm * 1e-6)`. Uses
/// 32-tap Hann-windowed sinc interpolation. Zero drift returns a copy.
///
/// # Panics
///
/// Panics if `drift_ppm` is not finite or its magnitude exceeds 1000.
pub fn apply_clock_drift(signal: &[f64], drift_ppm: f64) -> Vec<f64> {
    assert!(
        drift_ppm.is_finite() && drift_ppm.abs() <= 1000.0,
        "drift_ppm must be finite and within ±1000, got {drift_ppm}"
    );
    if drift_ppm == 0.0 || signal.is_empty() {
        return signal.to_vec();
    }
    const HALF_TAPS: isize = 16;
    let ratio = 1.0 + drift_ppm * 1e-6;
    let out_len = (signal.len() as f64 * ratio).round() as usize;
    (0..out_len)
        .map(|m| {
            let t = m as f64 / ratio;
            let base = t.floor() as isize;
            let frac = t - base as f64;
            let mut acc = 0.0;
            for k in (1 - HALF_TAPS)..=HALF_TAPS {
                let index = base + k;
                if index < 0 || index as usize >= signal.len() {
                    continue;
                }
                let x = k as f64 - frac;
                let sinc = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (PI * x).sin() / (PI * x)
                };
                let window = 0.5 * (1.0 + (PI * x / HALF_TAPS as f64).cos());
                acc += signal[index as usize] * sinc * window;
            }
            acc
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(point: Vec3, scenario: &Scenario) -> bool {
        point.x > 0.0
            && point.x < scenario.dimensions.length
            && point.y > 0.0
            && point.y < scenario.dimensions.width
            && point.z > 0.0
            && point.z < scenario.dimensions.height
    }

    fn argmax_abs(samples: &[f64]) -> usize {
        samples
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
            .map(|(index, _)| index)
            .expect("samples must not be empty")
    }

    fn rms(samples: &[f64]) -> f64 {
        let sum: f64 = samples.iter().map(|sample| sample * sample).sum();
        (sum / samples.len() as f64).sqrt()
    }

    #[test]
    fn layouts_stay_inside_the_room() {
        for scenario in [Scenario::living_room(), Scenario::small_room()] {
            let cluster = scenario.seat_cluster();
            let spread = scenario.sofa_spread();
            assert_eq!(cluster.len(), 7);
            assert_eq!(spread.len(), 9);
            assert_eq!(cluster[0], scenario.seat);
            assert_eq!(spread[0], scenario.seat);
            let speakers = [
                scenario.speaker(Speaker::Left),
                scenario.speaker(Speaker::Right),
            ];
            for point in cluster.iter().chain(spread.iter()).chain(speakers.iter()) {
                assert!(inside(*point, &scenario), "{point:?} escapes the room");
            }
        }
    }

    #[test]
    fn direct_sound_arrives_at_the_distance_delay() {
        let scenario = Scenario::living_room();
        let ir = scenario
            .impulse(Speaker::Left, scenario.seat)
            .expect("impulse");
        let distance = scenario.left.distance(scenario.seat);
        let expected = distance / 343.0 * 48_000.0;
        let peak = argmax_abs(&ir);
        assert!(
            (peak as f64 - expected).abs() <= 2.0,
            "peak at {peak}, expected {expected}"
        );
    }

    #[test]
    fn drift_moves_late_events_by_the_ppm_ratio() {
        let mut signal = vec![0.0; 500_000];
        signal[100] = 1.0;
        signal[480_100] = 1.0;
        let drifted = apply_clock_drift(&signal, 100.0);
        let early = argmax_abs(&drifted[0..1_000]);
        assert_eq!(early, 100);
        let late = 479_000 + argmax_abs(&drifted[479_000..481_500]);
        assert!(
            (late as i64 - 480_148).abs() <= 1,
            "late event at {late}, expected 480_148"
        );
    }

    #[test]
    fn drift_keeps_in_band_level() {
        let signal: Vec<f64> = (0..96_000)
            .map(|n| (2.0 * PI * 5_000.0 * n as f64 / 48_000.0).sin())
            .collect();
        let input_rms = rms(&signal[2_000..signal.len() - 2_000]);
        for drift_ppm in [100.0, -100.0] {
            let output = apply_clock_drift(&signal, drift_ppm);
            let output_rms = rms(&output[2_000..output.len() - 2_000]);
            let delta_db = 20.0 * (output_rms / input_rms).log10();
            assert!(
                delta_db.abs() <= 0.05,
                "drift {drift_ppm} ppm changed level by {delta_db} dB"
            );
        }
    }

    #[test]
    fn zero_drift_is_a_copy() {
        let signal: Vec<f64> = (0..1_000).map(|n| (n as f64 * 0.37).sin()).collect();
        let output = apply_clock_drift(&signal, 0.0);
        assert_eq!(output, signal);
    }

    #[test]
    fn record_is_deterministic() {
        let scenario = Scenario::living_room();
        let mut excitation = vec![0.0; 4_800];
        excitation[0] = 1.0;
        let noise = Some(NoiseSpec::new(40.0, 7).expect("valid snr"));
        let first = scenario
            .record(Speaker::Right, scenario.seat, &excitation, noise, 50.0)
            .expect("first record");
        let second = scenario
            .record(Speaker::Right, scenario.seat, &excitation, noise, 50.0)
            .expect("second record");
        assert_eq!(first, second);
    }
}
