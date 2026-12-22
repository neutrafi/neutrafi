//! Level check through the phone's mic stream.
//!
//! The Mac plays a pink-noise burst while the phone streams its microphone.
//! The stream arrives with an unknown network delay, so the burst is found as
//! the loudest stretch after playback started, not at a fixed sample.

/// Phone stream rate.
pub const SAMPLE_RATE_HZ: usize = 48_000;
/// Any sample at or above this is clipping (same as the wired check).
pub const CLIP_LEVEL: f32 = 0.99;

/// The level the phone heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhoneLevel {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
    pub snr_db: Option<f32>,
    pub clipped: bool,
    /// The phone sent digital silence before the burst, so its microphone
    /// removes quiet sounds. The gain cannot be judged here: the burst arrives
    /// at an unknown time, so it is not lined up with what was played.
    pub processed: bool,
    pub bands: nf_room::BandLevels,
}

/// Collects phone stream samples for a level check. Off until started.
#[derive(Default)]
pub struct LevelTap(std::sync::Mutex<Option<Vec<f32>>>);

impl LevelTap {
    /// Start collecting, dropping anything collected before.
    pub fn start(&self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(Vec::new());
        }
    }
    /// Add samples while collecting; ignored otherwise.
    pub fn push(&self, samples: &[f32]) {
        if let Ok(mut slot) = self.0.lock() {
            if let Some(buffer) = slot.as_mut() {
                buffer.extend_from_slice(samples);
            }
        }
    }
    /// Return what was collected and keep collecting from empty.
    pub fn take(&self) -> Vec<f32> {
        self.0
            .lock()
            .ok()
            .and_then(|mut slot| slot.as_mut().map(std::mem::take))
            .unwrap_or_default()
    }
    /// Return what was collected and stop collecting.
    pub fn stop(&self) -> Vec<f32> {
        self.0
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
            .unwrap_or_default()
    }
}

/// Level in dBFS of a linear amplitude, floored at -120.
pub fn amplitude_dbfs(amplitude: f32) -> f32 {
    if amplitude <= 1.0e-6 {
        -120.0
    } else {
        (20.0 * amplitude.log10()).max(-120.0)
    }
}

/// RMS of `samples` in dBFS; `None` when empty.
pub fn rms_dbfs(samples: &[f32]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let mean_square = samples
        .iter()
        .map(|s| f64::from(*s) * f64::from(*s))
        .sum::<f64>()
        / samples.len() as f64;
    Some(amplitude_dbfs(mean_square.sqrt() as f32))
}

/// Read the burst from the stream.
///
/// `noise` is what the phone streamed before playback started. `heard` is
/// everything streamed from playback start until the burst has surely arrived.
/// The burst is the `window` consecutive samples of `heard` with the highest
/// energy; `None` when `heard` is shorter than `window` or `window` is 0.
pub fn reading(noise: &[f32], heard: &[f32], window: usize) -> Option<PhoneLevel> {
    if window == 0 || heard.len() < window {
        return None;
    }
    // Sliding sum of squares: add the entering sample, subtract the leaving one.
    let mut sum = heard[..window]
        .iter()
        .map(|sample| {
            let value = f64::from(*sample);
            value * value
        })
        .sum::<f64>();
    let mut best = 0_usize;
    let mut best_sum = sum;
    for start in 1..=(heard.len() - window) {
        let leaving = f64::from(heard[start - 1]);
        let entering = f64::from(heard[start + window - 1]);
        sum += entering * entering - leaving * leaving;
        if sum > best_sum {
            best_sum = sum;
            best = start;
        }
    }
    let burst = &heard[best..best + window];
    let rms = rms_dbfs(burst).unwrap_or(-120.0);
    let peak = burst
        .iter()
        .fold(0.0_f32, |max, sample| max.max(sample.abs()));
    let noise_floor_dbfs = rms_dbfs(noise);
    Some(PhoneLevel {
        rms_dbfs: rms,
        peak_dbfs: amplitude_dbfs(peak),
        noise_floor_dbfs,
        snr_db: noise_floor_dbfs.map(|floor| (rms - floor).clamp(-20.0, 120.0)),
        clipped: peak >= CLIP_LEVEL,
        processed: rms > -120.0 && nf_measure::digital_silence(noise, SAMPLE_RATE_HZ as u32),
        bands: nf_room::band_levels(noise, burst, SAMPLE_RATE_HZ as u32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic noise in -1..1 (xorshift), scaled to `amplitude`.
    fn noise(len: usize, amplitude: f32, seed: u32) -> Vec<f32> {
        let mut state = seed.max(1);
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32 * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    #[test]
    fn the_burst_is_found_after_an_unknown_delay() {
        let noise_part = noise(24_000, 0.001, 1);
        let mut heard = noise(12_345, 0.001, 2);
        heard.extend(noise(96_000, 0.3, 3));
        heard.extend(noise(24_000, 0.001, 4));
        let level = reading(&noise_part, &heard, 72_000).unwrap();
        let expected = amplitude_dbfs(0.3 / 3f32.sqrt());
        assert!(
            (level.rms_dbfs - expected).abs() <= 0.5,
            "rms {} dBFS vs expected {} dBFS",
            level.rms_dbfs,
            expected
        );
        assert!(level.snr_db.unwrap() > 40.0, "snr {:?}", level.snr_db);
        assert!(!level.clipped);
        assert_eq!(level.bands.full.noise_floor_dbfs, level.noise_floor_dbfs);
        assert!(level.bands.mid.noise_floor_dbfs.is_some());
    }

    #[test]
    fn a_phone_that_removes_quiet_sounds_is_noticed() {
        let burst = noise(72_000, 0.3, 3);
        let quiet_room = noise(48_000, 0.0005, 1);
        assert!(!reading(&quiet_room, &burst, 72_000).unwrap().processed);
        let gated = vec![0.0; 48_000];
        assert!(reading(&gated, &burst, 72_000).unwrap().processed);
        // Silence during the burst too is a muted phone, not a processed one.
        assert!(
            !reading(&gated, &vec![0.0; 72_000], 72_000)
                .unwrap()
                .processed
        );
    }

    #[test]
    fn a_clipping_burst_is_reported() {
        let mut heard = noise(48_000, 1.0, 5);
        heard[1000] = 1.0;
        let level = reading(&[], &heard, 24_000).unwrap();
        assert!(level.clipped);
        assert_eq!(level.noise_floor_dbfs, None);
        assert_eq!(level.snr_db, None);
    }

    #[test]
    fn too_little_audio_reads_nothing() {
        assert_eq!(reading(&[], &[0.1; 10], 11), None);
        assert_eq!(reading(&[], &[0.1; 10], 0), None);
    }

    #[test]
    fn silence_reads_the_floor() {
        let level = reading(&[0.0; 100], &[0.0; 100], 50).unwrap();
        assert_eq!(level.rms_dbfs, -120.0);
    }

    #[test]
    fn level_tap_collects_only_while_started() {
        let tap = LevelTap::default();
        tap.push(&[0.5]);
        assert!(tap.stop().is_empty(), "push before start is ignored");
        tap.start();
        tap.push(&[1.0, 2.0]);
        assert_eq!(tap.take(), vec![1.0, 2.0]);
        tap.push(&[3.0]);
        assert_eq!(tap.stop(), vec![3.0]);
        tap.push(&[4.0]);
        assert!(tap.stop().is_empty(), "push after stop is ignored");
    }
}
