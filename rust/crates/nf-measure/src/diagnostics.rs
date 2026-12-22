//! Capture diagnostics computed off the realtime thread.
//!
//! The IOProc only publishes a block peak and block RMS into atomics. Once the
//! recording is complete, the worker inspects the pre-roll silence for the
//! noise floor and the recorded sweep for clipping and level.

/// Full-scale threshold treated as clipping. Leaves a hair of headroom for
/// converter overshoot.
pub const CLIP_LEVEL: f32 = 0.99;

/// Direct-sound level below which a measurement is considered too quiet.
pub const MIN_DIRECT_DBFS: f32 = -60.0;

/// Noise floor above which the room/chain is too noisy for phase work.
pub const MAX_NOISE_FLOOR_DBFS: f32 = -50.0;

/// Result of checking a raw recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureDiagnostics {
    /// Highest absolute sample in the recording.
    pub peak_dbfs: f32,
    /// Root-mean-square level of the pre-roll silence, or `None` when there is
    /// no pre-roll.
    pub noise_floor_dbfs: Option<f32>,
    /// Signal-to-noise ratio of the recorded material against the pre-roll,
    /// clamped to a sane range.
    pub snr_db: Option<f32>,
    /// Any sample at or above [`CLIP_LEVEL`].
    pub clipped: bool,
    /// The recording is below [`MIN_DIRECT_DBFS`].
    pub too_quiet: bool,
}

/// How long before the sound an input is checked for signs of life.
const LIVE_INPUT_S: f64 = 0.25;

/// How far equal sweeps, or steady noise over time, may differ. A fixed chain
/// repeats within a few tenths of a dB, even with the room noise 12 dB down;
/// suppression and automatic gain move by 5 dB and more.
const MAX_CHANGE_DB: f64 = 3.0;

/// Whether an input delivered nothing at all just before the sound. The noise
/// of a room, a microphone and its converter is always above -120 dBFS, so
/// digital silence means that a gate or noise suppression removed it.
///
/// Only the last quarter second counts: some devices send zeros while they start.
pub fn digital_silence(before_sound: &[f32], sample_rate: u32) -> bool {
    let window = (LIVE_INPUT_S * f64::from(sample_rate)) as usize;
    let Some(start) = before_sound.len().checked_sub(window) else {
        return false;
    };
    rms_dbfs(&before_sound[start..]).is_some_and(|level| level <= -120.0)
}

/// Whether equal sweeps gave different impulse responses, in level or in the
/// shape of the third-octave curve from 200 Hz to 10 kHz, where a take has the
/// most signal over the room noise.
pub(crate) fn takes_disagree(irs: &[&[f32]], sample_rate: u32) -> bool {
    if irs.len() < 2 {
        return false;
    }
    let measured: Vec<(f64, Vec<(f64, f64)>)> = irs
        .iter()
        .filter_map(|ir| {
            let ir: Vec<f64> = ir.iter().map(|sample| f64::from(*sample)).collect();
            let energy: f64 = ir.iter().map(|sample| sample * sample).sum();
            let curve = nf_room::magnitude_spectrum(&ir, sample_rate)
                .ok()?
                .smoothed_log_curve(200.0, 10_000.0, 48, 3.0, 1_000.0)?;
            Some((10.0 * energy.max(1e-24).log10(), curve))
        })
        .collect();
    let Some(((first_level, first_curve), others)) = measured.split_first() else {
        return false;
    };
    others.iter().any(|(level, curve)| {
        let differences: Vec<f64> = first_curve
            .iter()
            .zip(curve)
            .map(|(a, b)| a.1 - b.1)
            .collect();
        let count = differences.len().max(1) as f64;
        // The curves meet at 1 kHz; what matters is how they differ around their mean.
        let mean = differences.iter().sum::<f64>() / count;
        let spread = differences.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / count;
        (first_level - level).abs() > MAX_CHANGE_DB || spread.sqrt() > MAX_CHANGE_DB
    })
}

/// Whether the gain of the microphone moved while steady noise played.
///
/// Compares half-second windows between 2 and 20 kHz, where noise in a room
/// repeats its level within 0.3 dB; in the bass the room modes let it vary by
/// 4 dB. The first half second is left out: the room fills with sound and the
/// output may start late.
pub(crate) fn gain_moved(played: &[f32], heard: &[f32], sample_rate: u32) -> bool {
    let window = sample_rate as usize / 2;
    let level = |samples: &[f32]| {
        nf_room::band_levels(&[], samples, sample_rate)
            .high
            .rms_dbfs
    };
    let gains = played
        .chunks_exact(window)
        .zip(heard.chunks_exact(window))
        .skip(1)
        .map(|(played, heard)| f64::from(level(heard) - level(played)));
    let (lowest, highest) = gains.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), gain| {
        (low.min(gain), high.max(gain))
    });
    highest - lowest > MAX_CHANGE_DB
}

/// Convert a linear amplitude to dBFS, flooring silence at -120 dB.
pub fn amplitude_dbfs(amplitude: f32) -> f32 {
    if !amplitude.is_finite() || amplitude <= 1.0e-6 {
        -120.0
    } else {
        20.0 * amplitude.log10()
    }
}

/// RMS level in dBFS.
pub fn rms_dbfs(samples: &[f32]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let mean_square = samples
        .iter()
        .map(|sample| f64::from(*sample) * f64::from(*sample))
        .sum::<f64>()
        / samples.len() as f64;
    Some(amplitude_dbfs(mean_square.sqrt() as f32))
}

/// The pre-roll from the first sample the input delivered. The digital silence before it is
/// the time the stream took to start, not the room. All of it when nothing else was recorded.
pub(crate) fn heard(pre_roll: &[f32]) -> &[f32] {
    let first = pre_roll.iter().position(|sample| *sample != 0.0);
    &pre_roll[first.unwrap_or(0)..]
}

/// Assess a mono recording with `pre_roll_frames` of silence at the start.
pub fn assess(recording: &[f32], pre_roll_frames: usize) -> CaptureDiagnostics {
    let peak = recording
        .iter()
        .fold(0.0_f32, |acc, sample| acc.max(sample.abs()));
    let clipped = peak >= CLIP_LEVEL;
    let peak_dbfs = amplitude_dbfs(peak);

    let pre_roll = &recording[..pre_roll_frames.min(recording.len())];
    let noise_floor_dbfs = rms_dbfs(heard(pre_roll));
    let signal = if pre_roll_frames < recording.len() {
        &recording[pre_roll_frames..]
    } else {
        &[]
    };
    let signal_db = rms_dbfs(signal);
    let snr_db = match (signal_db, noise_floor_dbfs) {
        (Some(signal), Some(noise)) => Some((signal - noise).clamp(-20.0, 120.0)),
        _ => None,
    };
    CaptureDiagnostics {
        peak_dbfs,
        noise_floor_dbfs,
        snr_db,
        clipped,
        too_quiet: peak_dbfs < MIN_DIRECT_DBFS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbfs_handles_silence_and_full_scale() {
        assert_eq!(amplitude_dbfs(0.0), -120.0);
        assert!((amplitude_dbfs(1.0) - 0.0).abs() < 1e-6);
        assert!((amplitude_dbfs(0.5) + 6.020_6).abs() < 1e-3);
    }

    #[test]
    fn clipping_and_quiet_are_detected() {
        let mut recording = vec![0.001_f32; 4_800];
        recording.extend(std::iter::repeat_n(0.2_f32, 4_800));
        let diagnostics = assess(&recording, 4_800);
        assert!(!diagnostics.clipped);
        assert!(!diagnostics.too_quiet);
        let noise = diagnostics.noise_floor_dbfs.unwrap();
        let snr = diagnostics.snr_db.unwrap();
        assert!(snr > 40.0, "snr {snr}, noise {noise}");

        let quiet = vec![0.000_01_f32; 100];
        let diagnostics = assess(&quiet, 0);
        assert!(diagnostics.too_quiet);
        assert_eq!(diagnostics.noise_floor_dbfs, None);
    }

    #[test]
    fn full_scale_sample_sets_clip_flag() {
        let mut recording = vec![0.0_f32; 64];
        recording[32] = 1.0;
        let diagnostics = assess(&recording, 32);
        assert!(diagnostics.clipped);
        assert!((diagnostics.peak_dbfs - 0.0).abs() < 1e-6);
    }
}
