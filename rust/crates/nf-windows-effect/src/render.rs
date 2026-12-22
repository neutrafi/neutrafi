//! One stream's live chain, run block by block. The chain does the work and
//! its own crossfade; this type only maps the engine's channels onto it.
//! Platform-neutral. Real-time safe once built.

use crate::format::{route, Route};
use crate::frames::{copy_or_silence, gather_front_pair, scatter};
use nf_live::LiveChain;

pub struct Render {
    chain: LiveChain,
    channels: usize,
    route: Route,
    max_frames: usize,
    /// The block the engine handed over, copied so the engine's buffer can be written.
    input: Vec<f32>,
    stage_in: Vec<f32>,
    stage_out: Vec<f32>,
}

impl Render {
    /// Prepares `chain` for `rate` and `max_frames`. Allocates: call it before
    /// the audio thread runs.
    pub fn new(mut chain: LiveChain, rate: f64, channels: usize, max_frames: usize) -> Self {
        chain.prepare(rate, max_frames);
        let channels_u16 = u16::try_from(channels).unwrap_or(u16::MAX);
        Self {
            chain,
            channels,
            route: route(channels_u16),
            max_frames,
            input: vec![0.0; channels * max_frames],
            stage_in: vec![0.0; 2 * max_frames],
            stage_out: vec![0.0; 2 * max_frames],
        }
    }

    /// True when the chain only copies its input, so a silent block has nothing to play.
    pub fn is_dry(&self) -> bool {
        self.chain.is_dry()
    }

    /// Copies one block of the engine's input, interleaved. Real-time safe.
    pub fn fill_input(&mut self, samples: &[f32]) {
        let count = samples.len().min(self.input.len());
        self.input[..count].copy_from_slice(&samples[..count]);
    }

    /// Renders `frames` frames of the block copied by `fill_input` into
    /// `output`. A silent block counts as zeros. Real-time safe.
    pub fn render(&mut self, silent: bool, output: &mut [f32], frames: usize) {
        let frames = frames.min(self.max_frames);
        let count = (frames * self.channels).min(output.len());
        let frames = count / self.channels.max(1);
        let count = frames * self.channels;
        let input = if silent {
            None
        } else {
            Some(&self.input[..count])
        };
        copy_or_silence(input, &mut output[..count]);
        if self.route == Route::PassThrough || self.chain.is_dry() {
            return;
        }
        let stereo = 2 * frames;
        if silent {
            self.stage_in[..stereo].fill(0.0);
        } else {
            gather_front_pair(
                &self.input[..count],
                self.channels,
                &mut self.stage_in[..stereo],
            );
        }
        self.chain.process(
            &self.stage_in[..stereo],
            &mut self.stage_out[..stereo],
            frames,
        );
        scatter(
            &self.stage_out[..stereo],
            self.chain.channels(),
            self.chain.others(),
            self.channels,
            &mut output[..count],
        );
    }

    /// Copies `input` then renders it: one whole block, for callers that have
    /// the block as a slice already.
    #[cfg(test)]
    pub fn block(&mut self, input: Option<&[f32]>, output: &mut [f32], frames: usize) {
        if let Some(samples) = input {
            self.fill_input(samples);
        }
        self.render(input.is_none(), output, frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alloc_guard::assert_no_alloc;
    use crate::fixtures::{params, sine};
    use nf_live::build_live_chain;

    const RATE: u32 = 48_000;

    fn render_for(
        process: bool,
        preamp_db: f32,
        channels: usize,
        frames: usize,
    ) -> (Render, nf_live::LiveChainPublisher) {
        let (chain, publisher) =
            build_live_chain(&params(process, preamp_db), RATE).expect("build");
        (
            Render::new(chain, f64::from(RATE), channels, frames),
            publisher,
        )
    }

    /// Interleaves one signal into `channels` channels, same value on each.
    fn interleave(mono: &[f32], channels: usize) -> Vec<f32> {
        mono.iter()
            .flat_map(|sample| std::iter::repeat_n(*sample, channels))
            .collect()
    }

    #[test]
    fn dry_chain_is_bit_identical_at_every_channel_count() {
        let frames = 512;
        for channels in [1, 2, 3, 6, 8, 9] {
            let (mut render, _publisher) = render_for(false, -6.0, channels, frames);
            let input: Vec<f32> = (0..frames * channels)
                .map(|i| ((i * 7919) % 1000) as f32 / 500.0 - 1.0)
                .collect();
            let mut output = vec![9.0; frames * channels];
            render.block(Some(&input), &mut output, frames);
            assert_eq!(output, input, "{channels} channels");
        }
    }

    #[test]
    fn silence_through_a_dry_chain_is_silence() {
        let (mut render, _publisher) = render_for(false, 0.0, 2, 64);
        let mut output = vec![1.0; 128];
        render.block(None, &mut output, 64);
        assert!(output.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn processed_stereo_gets_the_preamp_after_the_fade() {
        let frames = 4_800;
        let (mut render, _publisher) = render_for(true, -6.0, 2, frames);
        let input = interleave(&sine(frames, 1_000.0, RATE, 0.5), 2);
        let mut output = vec![0.0; input.len()];
        render.block(Some(&input), &mut output, frames);
        // Compare the last quarter, well past any filter start-up.
        let tail = frames * 2 * 3 / 4;
        let ratio = rms(&output[tail..]) / rms(&input[tail..]);
        let db = 20.0 * ratio.log10();
        assert!((db + 6.02).abs() < 0.05, "gain {db} dB");
    }

    #[test]
    fn channels_beyond_the_front_pair_are_untouched() {
        let frames = 4_800;
        let channels = 4;
        let (mut render, _publisher) = render_for(true, -6.0, channels, frames);
        let input: Vec<f32> = (0..frames * channels)
            .map(|i| if i % channels < 2 { 0.5 } else { 0.25 })
            .collect();
        let mut output = vec![0.0; input.len()];
        render.block(Some(&input), &mut output, frames);
        let last = (frames - 1) * channels;
        assert!(output[last + 2] == 0.25 && output[last + 3] == 0.25);
        assert!(output[last] < 0.5 && output[last] > 0.0);
    }

    /// A route changes while surround sound plays: the pair moves, everything
    /// else goes silent, and comes back with the front pair. No channel steps.
    #[test]
    fn a_route_moves_the_pair_and_fades_the_other_channels() {
        let (frames, block) = (9_600, 480);
        for channels in [4, 6, 8] {
            let (mut render, mut publisher) = render_for(true, 0.0, channels, block);
            let mut route = params(true, 0.0);
            let input = interleave(&sine(frames, 100.0, RATE, 0.5), channels);
            let mut output = vec![0.0; input.len()];
            let blocks = input
                .chunks(block * channels)
                .zip(output.chunks_mut(block * channels));
            for (index, (input, output)) in blocks.enumerate() {
                if index == 5 || index == 12 {
                    route.route.channels = if index == 5 { [2, 3] } else { [0, 1] };
                    publisher.publish(&route).expect("publish the route");
                }
                render.block(Some(input), output, block);
            }
            let slope = 2.0 * std::f32::consts::PI * 100.0 / RATE as f32 * 0.5;
            for channel in 0..channels {
                let heard: Vec<f32> = output
                    .iter()
                    .skip(channel)
                    .step_by(channels)
                    .copied()
                    .collect();
                let step = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
                let step = step.fold(0.0_f32, f32::max);
                assert!(
                    step < slope + 0.5 / 480.0 * 1.5,
                    "channel {channel}: {step}"
                );
                let peak = |blocks: std::ops::Range<usize>| {
                    let samples = &heard[blocks.start * block..blocks.end * block];
                    samples
                        .iter()
                        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
                };
                assert!(peak(0..5) > 0.4, "every channel plays without a route");
                assert_eq!(peak(8..12) > 0.4, channel == 2 || channel == 3);
                assert_eq!(peak(8..12) == 0.0, channel != 2 && channel != 3);
                assert!(peak(15..20) > 0.4, "every channel is back");
            }
        }
    }

    #[test]
    fn mono_and_more_than_eight_channels_pass_through_even_when_on() {
        for channels in [1, 9] {
            let frames = 1_024;
            let (mut render, _publisher) = render_for(true, -12.0, channels, frames);
            let input: Vec<f32> = (0..frames * channels).map(|i| i as f32 * 1e-3).collect();
            let mut output = vec![0.0; input.len()];
            render.block(Some(&input), &mut output, frames);
            assert_eq!(output, input, "{channels} channels");
        }
    }

    #[test]
    fn partial_blocks_render_the_frames_asked_for() {
        let (mut render, _publisher) = render_for(false, 0.0, 2, 256);
        let input: Vec<f32> = (0..512).map(|i| i as f32).collect();
        let mut output = vec![-1.0; 512];
        render.block(Some(&input[..100]), &mut output[..100], 50);
        assert_eq!(output[..100], input[..100]);
        assert_eq!(output[100], -1.0);
    }

    #[test]
    fn steady_state_block_does_not_allocate() {
        let frames = 256;
        let (mut render, _publisher) = render_for(true, -6.0, 2, frames);
        let input = interleave(&sine(frames, 440.0, RATE, 0.3), 2);
        let mut output = vec![0.0; input.len()];
        render.block(Some(&input), &mut output, frames);
        assert_no_alloc(|| {
            render.fill_input(&input);
            render.render(false, &mut output, frames);
            render.render(true, &mut output, frames);
        });
    }

    #[test]
    fn switching_the_process_switch_has_no_step_larger_than_the_ramp_allows() {
        let frames = 8_192;
        let (mut render, mut publisher) = render_for(false, -12.0, 2, frames);
        let mono = sine(frames, 1_000.0, RATE, 0.5);
        let input = interleave(&mono, 2);
        let mut output = vec![0.0; input.len()];
        let switch_at = 2_000;
        render.block(
            Some(&input[..switch_at * 2]),
            &mut output[..switch_at * 2],
            switch_at,
        );
        publisher.publish(&params(true, -12.0)).expect("publish on");
        render.block(
            Some(&input[switch_at * 2..]),
            &mut output[switch_at * 2..],
            frames - switch_at,
        );
        // The sine's own slope bounds the step; the dry-to-wet change adds at most
        // the level difference spread over the 10 ms ramp (480 samples).
        let sine_slope = 2.0 * std::f32::consts::PI * 1_000.0 / RATE as f32 * 0.5;
        let level_difference = 0.5 * (1.0 - 0.25);
        let allowed = sine_slope * 2.0 + level_difference / 480.0 * 1.5;
        let left: Vec<f32> = output.iter().step_by(2).copied().collect();
        let worst = left
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst <= allowed, "step {worst} > allowed {allowed}");
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }
}
