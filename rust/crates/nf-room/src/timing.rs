//! Acoustic timing marks: one identical click before and one after a sweep.
//!
//! Both marks travel the same path through the speaker, the room and the mic,
//! so their delays cancel and the time between them, counted in capture
//! samples, gives the capture clock's drift without a loopback cable. The
//! recording is then resampled to the playback clock before deconvolution.
//! Timing only: the marks never shape a measurement.

use std::ops::Range;

use crate::locate::{click, detect_arrival, ClickBand};
use crate::scenario::apply_clock_drift;
use crate::sweep::Sweep;

/// Band of the timing marks: 2–4 kHz, 20 ms.
pub const MARK_BAND: ClickBand = ClickBand::B;
/// From the start of the first mark to the start of the sweep, in seconds.
pub const MARK_LEAD_S: f64 = 0.3;
/// From the end of the sweep to the start of the second mark, in seconds.
/// Long enough that the second mark's deconvolved echo lands after the 2 s
/// impulse-response window.
pub const MARK_TRAIL_S: f64 = 2.2;
/// Largest drift accepted, in parts per million.
pub const MAX_DRIFT_PPM: f64 = 1_000.0;
/// Half-width of the search window around each expected mark, in seconds.
const MARK_SEARCH_S: f64 = 0.05;
/// Both marks need at least this detection SNR, in dB.
const MIN_MARK_SNR_DB: f64 = 12.0;

/// A sweep with a timing mark on each side: `[mark][silence][sweep][silence][mark]`.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkedSweep {
    /// The timeline. Marks peak at 1.0; the sweep is as generated.
    pub samples: Vec<f64>,
    /// Index of the first sweep sample.
    pub sweep_start: usize,
    /// Sweep length in samples.
    pub sweep_len: usize,
    /// Start index of each mark.
    pub mark_starts: [usize; 2],
}

/// Build the marked timeline for `sweep`. Callers add their own silence
/// before and after it and scale it to the playback level.
pub fn marked_sweep(sweep: &Sweep) -> MarkedSweep {
    let sample_rate = sweep.spec().sample_rate;
    let mark: Vec<f64> = click(MARK_BAND, sample_rate)
        .in_phase
        .iter()
        .map(|sample| 2.0 * sample)
        .collect();
    let sweep_start = seconds_to_samples(MARK_LEAD_S, sample_rate);
    let second = sweep_start + sweep.len() + seconds_to_samples(MARK_TRAIL_S, sample_rate);
    let mut samples = vec![0.0; second + mark.len()];
    samples[..mark.len()].copy_from_slice(&mark);
    samples[sweep_start..sweep_start + sweep.len()].copy_from_slice(sweep.samples());
    samples[second..].copy_from_slice(&mark);
    MarkedSweep {
        samples,
        sweep_start,
        sweep_len: sweep.len(),
        mark_starts: [0, second],
    }
}

/// Clock drift measured from the two marks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkDrift {
    /// Capture samples per playback sample.
    pub clock_ratio: f64,
    /// `(clock_ratio − 1) × 1e6`; positive when the capture clock runs fast.
    pub ppm: f64,
    /// The lower detection SNR of the two marks, in dB.
    pub snr_db: f64,
}

/// Measure drift from the two marks in `recording`.
///
/// `sweep_onset` is where the sweep starts in the recording, for example the
/// direct-sound peak of the deconvolved capture; it must be right to within
/// ±50 ms. Returns `None` when a mark is missing, too weak or outside the
/// recording, or when the drift exceeds [`MAX_DRIFT_PPM`].
pub fn mark_drift(
    recording: &[f64],
    marked: &MarkedSweep,
    sweep_onset: f64,
    sample_rate: u32,
) -> Option<MarkDrift> {
    if sample_rate == 0
        || !sweep_onset.is_finite()
        || recording.iter().any(|sample| !sample.is_finite())
    {
        return None;
    }
    let mark = click(MARK_BAND, sample_rate);
    let radius = MARK_SEARCH_S * f64::from(sample_rate);
    let window = |center: f64| -> Option<Range<usize>> {
        let high = (center + radius).ceil();
        if high <= 0.0 {
            return None;
        }
        let low = (center - radius).floor().max(0.0);
        Some(low as usize..high as usize)
    };
    let lead = (marked.sweep_start - marked.mark_starts[0]) as f64;
    let trail = (marked.mark_starts[1] - marked.sweep_start) as f64;
    let first = detect_arrival(recording, &mark, window(sweep_onset - lead)?)?;
    let second = detect_arrival(recording, &mark, window(sweep_onset + trail)?)?;
    let snr_db = first.snr_db.min(second.snr_db);
    if snr_db < MIN_MARK_SNR_DB {
        return None;
    }
    let nominal_span = (marked.mark_starts[1] - marked.mark_starts[0]) as f64;
    let clock_ratio = (second.sample - first.sample) / nominal_span;
    let ppm = (clock_ratio - 1.0) * 1e6;
    (ppm.is_finite() && ppm.abs() <= MAX_DRIFT_PPM).then_some(MarkDrift {
        clock_ratio,
        ppm,
        snr_db,
    })
}

/// Resample a recording made with a capture clock `drift_ppm` fast back to the
/// playback clock. Returns `None` for a non-finite drift or one above
/// [`MAX_DRIFT_PPM`]. Zero drift returns a copy.
pub fn undo_clock_drift(recording: &[f64], drift_ppm: f64) -> Option<Vec<f64>> {
    if !drift_ppm.is_finite() || drift_ppm.abs() > MAX_DRIFT_PPM {
        return None;
    }
    // Recording sample m holds playback sample m / r with r = 1 + ppm·1e-6;
    // resampling by 1 / r undoes it exactly.
    Some(apply_clock_drift(
        recording,
        -drift_ppm / (1.0 + drift_ppm * 1e-6),
    ))
}

fn seconds_to_samples(seconds: f64, sample_rate: u32) -> usize {
    (seconds * f64::from(sample_rate)).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fft;
    use crate::image_source::NoiseSpec;
    use crate::scenario::{Scenario, Speaker};
    use crate::sweep::SweepSpec;

    const FS: u32 = 48_000;

    fn sweep() -> Sweep {
        Sweep::new(SweepSpec {
            start_hz: 20.0,
            end_hz: 20_000.0,
            duration_s: 4.0,
            sample_rate: FS,
            fade_s: 0.01,
        })
        .expect("sweep")
    }

    /// Half a second of silence, the marked sweep, then one second of silence.
    fn padded(marked: &MarkedSweep) -> Vec<f64> {
        let mut excitation = vec![0.0; FS as usize / 2];
        excitation.extend_from_slice(&marked.samples);
        excitation.extend(std::iter::repeat_n(0.0, FS as usize));
        excitation
    }

    fn record(excitation: &[f64], drift_ppm: f64) -> Vec<f64> {
        let scenario = Scenario::living_room();
        let noise = NoiseSpec::new(40.0, 3).expect("noise");
        scenario
            .record(
                Speaker::Left,
                scenario.seat,
                excitation,
                Some(noise),
                drift_ppm,
            )
            .expect("record")
    }

    fn argmax_abs(samples: &[f64]) -> usize {
        samples
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
            .map(|(index, _)| index)
            .expect("samples")
    }

    /// The 2 s IR from 10 ms before the direct peak, and the peak index.
    fn impulse(sweep: &Sweep, recording: &[f64]) -> (Vec<f64>, usize) {
        let deconvolution = sweep.deconvolve(recording).expect("deconvolve");
        let aligned = deconvolution.aligned();
        let peak = argmax_abs(aligned);
        let start = peak - 480;
        (aligned[start..start + 2 * FS as usize].to_vec(), peak)
    }

    /// Power in 28 third-octave bands from 20 Hz to 10 kHz, in dB.
    fn band_levels_db(ir: &[f64]) -> Vec<f64> {
        let size = fft::next_power_of_two(ir.len());
        let bins = fft::spectrum(ir, size).expect("spectrum");
        let bin_hz = f64::from(FS) / size as f64;
        (0..28)
            .map(|band| {
                let center = 20.0 * 2.0_f64.powf(f64::from(band) / 3.0);
                let low = (center * 2.0_f64.powf(-1.0 / 6.0) / bin_hz).ceil() as usize;
                let high = (center * 2.0_f64.powf(1.0 / 6.0) / bin_hz).floor() as usize;
                let power: f64 = bins[low..=high].iter().map(|bin| bin.norm_sqr()).sum();
                10.0 * power.log10()
            })
            .collect()
    }

    /// True peak: windowed-sinc interpolation in 1/16-sample steps around the
    /// largest sample. A sub-sample shift of the whole IR leaves it unchanged,
    /// while smearing by uncorrected drift still lowers it.
    fn peak_db(ir: &[f64]) -> f64 {
        use std::f64::consts::PI;
        let centre = argmax_abs(ir) as isize;
        let mut peak = 0.0_f64;
        for step in -16..=16 {
            let t = centre as f64 + f64::from(step) / 16.0;
            let mut value = 0.0;
            for n in (centre - 32).max(0)..(centre + 33).min(ir.len() as isize) {
                let x = t - n as f64;
                let sinc = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (PI * x).sin() / (PI * x)
                };
                let window = 0.5 * (1.0 + (PI * x / 34.0).cos());
                value += ir[n as usize] * sinc * window;
            }
            peak = peak.max(value.abs());
        }
        20.0 * peak.log10()
    }

    fn mean_abs_difference(a: &[f64], b: &[f64]) -> f64 {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f64>() / a.len() as f64
    }

    #[test]
    fn the_timeline_holds_marks_around_the_sweep() {
        let sweep = sweep();
        let marked = marked_sweep(&sweep);
        let mark_len = click(MARK_BAND, FS).in_phase.len();
        assert_eq!(marked.sweep_start, 14_400);
        assert_eq!(marked.sweep_len, sweep.len());
        assert_eq!(marked.mark_starts, [0, 14_400 + sweep.len() + 105_600]);
        assert_eq!(marked.samples.len(), marked.mark_starts[1] + mark_len);
        assert_eq!(
            &marked.samples[14_400..14_400 + sweep.len()],
            sweep.samples()
        );
        assert_eq!(
            &marked.samples[..mark_len],
            &marked.samples[marked.mark_starts[1]..]
        );
        let mark_peak = marked.samples[..mark_len]
            .iter()
            .fold(0.0_f64, |m, s| m.max(s.abs()));
        assert!((mark_peak - 1.0).abs() < 0.01, "mark peak {mark_peak}");
        assert!(marked.samples[mark_len..14_400]
            .iter()
            .all(|sample| *sample == 0.0));
    }

    #[test]
    fn drift_is_measured_within_one_ppm() {
        let sweep = sweep();
        let marked = marked_sweep(&sweep);
        let excitation = padded(&marked);
        for drift_ppm in [-100.0, 0.0, 20.0, 50.0, 100.0] {
            let recording = record(&excitation, drift_ppm);
            let (_, onset) = impulse(&sweep, &recording);
            let found = mark_drift(&recording, &marked, onset as f64, FS).expect("marks");
            assert!(
                (found.ppm - drift_ppm).abs() <= 1.0,
                "drift {drift_ppm} ppm measured as {} ppm",
                found.ppm
            );
            assert!(found.snr_db >= 12.0);
        }
    }

    #[test]
    fn undoing_drift_restores_the_response() {
        let sweep = sweep();
        let marked = marked_sweep(&sweep);
        let excitation = padded(&marked);
        let (reference, _) = impulse(&sweep, &record(&excitation, 0.0));
        let reference_bands = band_levels_db(&reference);
        for drift_ppm in [20.0, 50.0, 100.0] {
            let recording = record(&excitation, drift_ppm);
            let (drifted, onset) = impulse(&sweep, &recording);
            let found = mark_drift(&recording, &marked, onset as f64, FS).expect("marks");
            let corrected_recording = undo_clock_drift(&recording, found.ppm).expect("undo");
            let (corrected, _) = impulse(&sweep, &corrected_recording);
            let peak_error = (peak_db(&corrected) - peak_db(&reference)).abs();
            let band_error = mean_abs_difference(&band_levels_db(&corrected), &reference_bands);
            let raw_peak_error = (peak_db(&drifted) - peak_db(&reference)).abs();
            let raw_band_error = mean_abs_difference(&band_levels_db(&drifted), &reference_bands);
            eprintln!(
                "{drift_ppm} ppm: corrected peak {peak_error:.3} dB, bands {band_error:.3} dB; uncorrected peak {raw_peak_error:.3} dB, bands {raw_band_error:.3} dB"
            );
            assert!(
                peak_error <= 0.1,
                "{drift_ppm} ppm: peak error {peak_error} dB"
            );
            assert!(
                band_error <= 0.15,
                "{drift_ppm} ppm: band error {band_error} dB"
            );
        }
    }

    #[test]
    fn a_plain_sweep_has_no_marks() {
        let sweep = sweep();
        let marked = marked_sweep(&sweep);
        let mut plain = vec![0.0; marked.samples.len()];
        plain[marked.sweep_start..marked.sweep_start + sweep.len()]
            .copy_from_slice(sweep.samples());
        let recording = record(
            &padded(&MarkedSweep {
                samples: plain,
                ..marked.clone()
            }),
            50.0,
        );
        let (_, onset) = impulse(&sweep, &recording);
        assert!(mark_drift(&recording, &marked, onset as f64, FS).is_none());
    }

    #[test]
    fn bad_input_is_rejected() {
        let sweep = sweep();
        let marked = marked_sweep(&sweep);
        let recording = record(&padded(&marked), 0.0);
        assert!(mark_drift(&recording, &marked, f64::NAN, FS).is_none());
        assert!(mark_drift(&recording, &marked, 1.0e9, FS).is_none());
        assert!(mark_drift(&[], &marked, 0.0, FS).is_none());
        assert!(undo_clock_drift(&recording, f64::NAN).is_none());
        assert!(undo_clock_drift(&recording, 1_500.0).is_none());
        assert_eq!(undo_clock_drift(&[1.0, 2.0], 0.0), Some(vec![1.0, 2.0]));
    }
}
