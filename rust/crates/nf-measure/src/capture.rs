//! Capture sink, live level snapshot and the planned capture timeline.

use super::MeasureConfig;
use super::MeasureError;
use super::OutputRoute;
use super::CLIP_LEVEL;
use super::MAX_CAPTURE_SECONDS;
use crate::diagnostics::amplitude_dbfs;
use crate::ring::{RingConsumer, RingProducer, SampleRing};
use nf_room::sweep::Sweep;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

/// Realtime-safe capture statistics and the sample ring's producer side.
///
/// `push_interleaved` is called from the IOProc. It allocates nothing and takes
/// no lock: only atomic stores, `fetch_max` and a preallocated memcpy. Levels
/// are computed here so the callback never calls into `libm` for a dB value.
pub struct CaptureSink {
    producer: RingProducer,
    channels: usize,
    frames: AtomicUsize,
    peak_bits: AtomicU32,
    block_rms_bits: AtomicU32,
    clipped: AtomicBool,
    overflowed: AtomicBool,
}

impl CaptureSink {
    pub(super) fn new(channels: usize, capacity_frames: usize) -> (Arc<Self>, RingConsumer) {
        let (producer, consumer) = SampleRing::new(channels, capacity_frames);
        (
            Arc::new(Self {
                producer,
                channels,
                frames: AtomicUsize::new(0),
                peak_bits: AtomicU32::new(0),
                block_rms_bits: AtomicU32::new(0),
                clipped: AtomicBool::new(false),
                overflowed: AtomicBool::new(false),
            }),
            consumer,
        )
    }

    /// Interleaved channels stored in the ring.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Frames accepted from the device so far.
    pub fn frames(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    /// Whether the ring or the scratch buffer overflowed.
    pub fn overflowed(&self) -> bool {
        self.overflowed.load(Ordering::Acquire) || self.producer.overran()
    }

    /// Peak amplitude over the whole capture.
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.peak_bits.load(Ordering::Acquire))
    }

    /// RMS of the most recent capture block in dBFS.
    pub fn level(&self) -> LevelSnapshot {
        let peak = self.peak();
        let rms = f32::from_bits(self.block_rms_bits.load(Ordering::Acquire));
        LevelSnapshot {
            rms_dbfs: amplitude_dbfs(rms),
            peak_dbfs: amplitude_dbfs(peak),
            clipped: self.clipped.load(Ordering::Relaxed),
        }
    }

    /// Push interleaved frames. Realtime-safe.
    pub fn push_interleaved(&self, frames: &[f32]) {
        if self.channels == 0 || !frames.len().is_multiple_of(self.channels) {
            return;
        }
        let frame_count = frames.len() / self.channels;
        if frame_count == 0 {
            return;
        }
        let mut peak = 0.0_f32;
        let mut sum = 0.0_f64;
        for frame in frames.chunks_exact(self.channels) {
            // RMS tracks the microphone (channel 0); clipping is checked on
            // every recorded channel so a hot loopback reference is visible.
            let sample = frame[0];
            sum += f64::from(sample) * f64::from(sample);
            for sample in frame {
                let magnitude = sample.abs();
                if magnitude > peak {
                    peak = magnitude;
                }
            }
        }
        if peak >= CLIP_LEVEL {
            self.clipped.store(true, Ordering::Relaxed);
        }
        self.peak_bits.fetch_max(peak.to_bits(), Ordering::AcqRel);
        let rms = (sum / frame_count as f64).sqrt() as f32;
        self.block_rms_bits.store(rms.to_bits(), Ordering::Release);
        if !self.producer.push_interleaved(frames) {
            self.overflowed.store(true, Ordering::Release);
        }
        self.frames.fetch_add(frame_count, Ordering::AcqRel);
    }
}

/// Snapshot of the most recent block for progress events.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelSnapshot {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub clipped: bool,
}

/// One planned capture: the mono playback timeline and the selected channels.
#[derive(Clone, Debug)]
pub struct CapturePlan {
    pub output_uid: String,
    pub input_uid: String,
    pub output_channel: u32,
    pub output_route: OutputRoute,
    pub input_channel: u32,
    pub loopback_channel: Option<u32>,
    pub sample_rate: u32,
    pub record_channels: usize,
    pub total_frames: usize,
    /// Record until the backend is stopped, past the end of the timeline.
    pub until_stopped: bool,
    pub pre_roll_frames: usize,
    pub sweep_frames: usize,
    pub gap_frames: usize,
    /// Frame offset of each sweep in the playback timeline.
    pub sweep_starts: Vec<usize>,
    /// Level-scaled mono timeline played on `output_channel`.
    pub playback: Vec<f32>,
}

impl CapturePlan {
    pub(super) fn build(config: &MeasureConfig, sweep: &Sweep) -> Result<Self, MeasureError> {
        let sample_rate = config.sample_rate;
        let sweep_frames = sweep.len();
        let pre_roll_frames = frames(config.pre_roll_s, sample_rate);
        let gap_frames = frames(config.gap_s, sample_rate);
        let tail_frames = frames(config.tail_s, sample_rate);
        let repeats = usize::from(config.repeats);
        let total_frames = pre_roll_frames
            .saturating_add(repeats.saturating_mul(sweep_frames))
            .saturating_add(repeats.saturating_sub(1).saturating_mul(gap_frames))
            .saturating_add(tail_frames);
        if total_frames == 0
            || total_frames > (MAX_CAPTURE_SECONDS * f64::from(sample_rate)) as usize
        {
            return Err(MeasureError::InvalidConfig(format!(
                "capture length {total_frames} frames is outside the supported range"
            )));
        }
        if total_frames > u32::MAX as usize {
            return Err(MeasureError::InvalidConfig(
                "capture is too long for Core Audio".to_string(),
            ));
        }
        let amplitude = config.amplitude();
        let mut playback = vec![0.0_f32; total_frames];
        let mut sweep_starts = Vec::with_capacity(repeats);
        for repeat in 0..repeats {
            let start =
                pre_roll_frames.saturating_add(repeat.saturating_mul(sweep_frames + gap_frames));
            sweep_starts.push(start);
            let end = (start + sweep_frames).min(total_frames);
            for (index, sample) in sweep.samples()[..end - start].iter().enumerate() {
                playback[start + index] = (*sample as f32) * amplitude;
            }
        }
        Ok(Self {
            output_uid: config.output_uid.clone(),
            input_uid: config.input_uid.clone(),
            output_channel: config.output_channel,
            output_route: OutputRoute::Channel(config.output_channel as u16),
            input_channel: config.input_channel,
            loopback_channel: config.loopback_channel,
            sample_rate,
            record_channels: if config.loopback_channel.is_some() {
                2
            } else {
                1
            },
            total_frames,
            until_stopped: false,
            pre_roll_frames,
            sweep_frames,
            gap_frames,
            sweep_starts,
            playback,
        })
    }

    /// Most frames the backend records.
    pub fn record_limit(&self) -> usize {
        if self.until_stopped {
            usize::MAX
        } else {
            self.total_frames
        }
    }
}

pub(crate) fn frames(seconds: f64, sample_rate: u32) -> usize {
    (seconds * f64::from(sample_rate)).round() as usize
}
