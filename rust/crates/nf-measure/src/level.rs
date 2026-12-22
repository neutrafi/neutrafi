//! Pre-flight level check and the deterministic pink-noise burst.

use super::default_backend;
use super::frames;
use super::CancelToken;
use super::CapturePlan;
use super::CaptureSink;
use super::HookGuard;
use super::LevelSnapshot;
use super::MeasureError;
use super::MeasurementBackend;
use super::OutputRoute;
use super::SessionOptions;
use super::CLIP_LEVEL;
use super::DEFAULT_LEVEL_DBFS;
use super::DEFAULT_SAMPLE_RATE;
use crate::diagnostics::{amplitude_dbfs, digital_silence, gain_moved, heard};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Pre-flight
// ---------------------------------------------------------------------------

/// Parameters of the pre-flight pink-noise level check.
#[derive(Clone, Debug)]
pub struct LevelCheckConfig {
    pub output_uid: String,
    pub output_channel: u32,
    pub input_uid: String,
    pub input_channel: u32,
    pub sample_rate: u32,
    pub level_dbfs: f32,
    pub burst_s: f64,
}

impl Default for LevelCheckConfig {
    fn default() -> Self {
        Self {
            output_uid: String::new(),
            output_channel: 0,
            input_uid: String::new(),
            input_channel: 0,
            sample_rate: DEFAULT_SAMPLE_RATE,
            level_dbfs: DEFAULT_LEVEL_DBFS,
            burst_s: 2.0,
        }
    }
}

impl LevelCheckConfig {
    pub fn validate(&self) -> Result<(), MeasureError> {
        if self.output_uid.trim().is_empty() || self.input_uid.trim().is_empty() {
            return Err(MeasureError::InvalidConfig(
                "input and output device UIDs must not be empty".to_string(),
            ));
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(MeasureError::InvalidConfig(format!(
                "sample rate {} is outside 8000-384000 Hz",
                self.sample_rate
            )));
        }
        if !self.level_dbfs.is_finite() || !(-60.0..=0.0).contains(&self.level_dbfs) {
            return Err(MeasureError::InvalidConfig(
                "level must be between -60 and 0 dBFS".to_string(),
            ));
        }
        if !self.burst_s.is_finite() || !(0.25..=10.0).contains(&self.burst_s) {
            return Err(MeasureError::InvalidConfig(
                "burst must be between 0.25 and 10 s".to_string(),
            ));
        }
        if self.output_channel >= 1024 || self.input_channel >= 1024 {
            return Err(MeasureError::InvalidConfig(
                "channel index is out of range".to_string(),
            ));
        }
        Ok(())
    }
}

/// Result of the pre-flight level check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelCheckResult {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub noise_floor_dbfs: Option<f32>,
    pub snr_db: Option<f32>,
    pub clipped: bool,
    /// The microphone gates, suppresses or levels the sound itself.
    pub processed: bool,
    /// Full band and band levels for the raw meter.
    pub bands: nf_room::BandLevels,
}

/// Play a short pink-noise burst and report input RMS, peak and SNR.
pub fn level_check(
    config: &LevelCheckConfig,
    options: SessionOptions,
) -> Result<LevelCheckResult, MeasureError> {
    level_check_with(config, options, &CancelToken::new(), &mut |_| {})
}

/// [`level_check`] that also reports the live input level while the burst
/// plays. `cancel` stops the burst and frees the devices.
///
/// `on_level` runs on the capture control thread during `backend.wait`; it must
/// stay cheap (a channel send or an event emit), never touch realtime state.
pub fn level_check_with(
    config: &LevelCheckConfig,
    options: SessionOptions,
    cancel: &CancelToken,
    on_level: &mut dyn FnMut(LevelSnapshot),
) -> Result<LevelCheckResult, MeasureError> {
    config.validate()?;
    let mut options = options;
    let hook = options.hook.take();
    let mut backend = options.backend.take().unwrap_or_else(default_backend);
    let mut guard = HookGuard::suspend(hook)?;
    let result = run_level_check(backend.as_mut(), config, cancel, on_level);
    backend.stop();
    guard.restore();
    result
}

pub(super) fn run_level_check(
    backend: &mut dyn MeasurementBackend,
    config: &LevelCheckConfig,
    cancel: &CancelToken,
    on_level: &mut dyn FnMut(LevelSnapshot),
) -> Result<LevelCheckResult, MeasureError> {
    let pre_roll = frames(0.5, config.sample_rate);
    let burst_frames = frames(config.burst_s, config.sample_rate);
    let tail = frames(0.25, config.sample_rate);
    let total_frames = pre_roll + burst_frames + tail;
    let noise = pink_noise(burst_frames, config.sample_rate, 0x5eed);
    let rms = (noise
        .iter()
        .map(|s| f64::from(*s) * f64::from(*s))
        .sum::<f64>()
        / burst_frames.max(1) as f64)
        .sqrt();
    let gain = f64::from(10.0_f32.powf(config.level_dbfs / 20.0)) / rms.max(1.0e-9);
    let mut playback = vec![0.0_f32; total_frames];
    for (index, sample) in noise.iter().enumerate() {
        playback[pre_roll + index] = (*sample as f64 * gain) as f32;
    }
    let plan = CapturePlan {
        output_uid: config.output_uid.clone(),
        input_uid: config.input_uid.clone(),
        output_channel: config.output_channel,
        output_route: OutputRoute::Channel(config.output_channel as u16),
        input_channel: config.input_channel,
        loopback_channel: None,
        sample_rate: config.sample_rate,
        record_channels: 1,
        total_frames,
        until_stopped: false,
        pre_roll_frames: pre_roll,
        sweep_frames: burst_frames,
        gap_frames: 0,
        sweep_starts: vec![pre_roll],
        playback,
    };
    let (sink, consumer) = CaptureSink::new(1, total_frames.saturating_add(16_384));
    backend.start(&plan, Arc::clone(&sink))?;
    backend.wait(cancel, &mut |sink| on_level(sink.level()))?;
    backend.stop();
    if sink.overflowed() {
        return Err(MeasureError::RingOverflow);
    }
    let recorded = consumer.drain();
    if recorded.len() < pre_roll + burst_frames {
        return Err(MeasureError::CaptureTooShort {
            recorded: recorded.len(),
            expected: pre_roll + burst_frames,
        });
    }
    let noise = heard(&recorded[..pre_roll]);
    let noise_floor_dbfs = rms_opt(noise);
    let burst = &recorded[pre_roll..pre_roll + burst_frames];
    let bands = nf_room::band_levels(noise, burst, config.sample_rate);
    let burst_rms = rms_opt(burst).unwrap_or(-120.0);
    // An input that stays silent during the burst is muted, not processed.
    let processed = burst_rms > -120.0
        && (digital_silence(&recorded[..pre_roll], config.sample_rate)
            || gain_moved(
                &plan.playback[pre_roll..pre_roll + burst_frames],
                burst,
                config.sample_rate,
            ));
    let peak = burst
        .iter()
        .fold(0.0_f32, |acc, sample| acc.max(sample.abs()));
    let peak_dbfs = amplitude_dbfs(peak);
    let snr_db = noise_floor_dbfs.map(|noise| (burst_rms - noise).clamp(-20.0, 120.0));
    Ok(LevelCheckResult {
        rms_dbfs: burst_rms,
        peak_dbfs,
        noise_floor_dbfs,
        snr_db,
        clipped: peak >= CLIP_LEVEL,
        processed,
        bands,
    })
}

pub(super) fn rms_opt(samples: &[f32]) -> Option<f32> {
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

/// Deterministic pink-ish noise for the level check. A Paul Kellet economy
/// filter over a seeded xorshift generator; normalised to peak 1.
pub fn pink_noise(frames: usize, sample_rate: u32, seed: u32) -> Vec<f32> {
    let mut rng = seed.max(1);
    let mut b0 = 0.0_f64;
    let mut b1 = 0.0_f64;
    let mut b2 = 0.0_f64;
    let mut b3 = 0.0_f64;
    let mut b4 = 0.0_f64;
    let mut b5 = 0.0_f64;
    let mut b6 = 0.0_f64;
    let mut out = Vec::with_capacity(frames);
    let mut peak = 0.0_f64;
    for _ in 0..frames {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        let white = f64::from(rng) / f64::from(u32::MAX) * 2.0 - 1.0;
        b0 = 0.99886 * b0 + white * 0.0555179;
        b1 = 0.99332 * b1 + white * 0.0750759;
        b2 = 0.96900 * b2 + white * 0.1538520;
        b3 = 0.86650 * b3 + white * 0.3104856;
        b4 = 0.55000 * b4 + white * 0.5329522;
        b5 = -0.7616 * b5 - white * 0.0168980;
        let value = b0 + b1 + b2 + b3 + b4 + b5 + b6 + white * 0.5362;
        b6 = white * 0.115926;
        peak = peak.max(value.abs());
        out.push(value as f32);
    }
    if peak > 0.0 {
        for sample in &mut out {
            *sample = (*sample as f64 / peak) as f32;
        }
    }
    let _ = sample_rate;
    out
}
