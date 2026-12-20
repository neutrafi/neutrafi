//! Output routing and the pure buffer renderers for measurement and loop
//! playback. The C entry points the Objective-C shim calls live in
//! `nf-audio-macos`, beside the Core Audio code that calls them.

use super::MeasureError;

/// Zero-based output channels carrying the same measurement signal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputRoute {
    Channel(u16),
    Channels(Vec<u16>),
}

impl OutputRoute {
    pub fn channels(&self) -> &[u16] {
        match self {
            Self::Channel(channel) => std::slice::from_ref(channel),
            Self::Channels(channels) => channels,
        }
    }

    /// Validate against the actual number of channels on the output device.
    pub fn validate(&self, channel_count: u32) -> Result<(), MeasureError> {
        let channels = self.channels();
        if channels.is_empty() {
            return Err(MeasureError::InvalidConfig("output route is empty".into()));
        }
        for &channel in channels {
            if u32::from(channel) >= channel_count {
                return Err(MeasureError::InvalidConfig(format!(
                    "output channel {channel} is out of range for device with {channel_count} channels"
                )));
            }
        }
        Ok(())
    }

    /// Render a mono timeline into a silent interleaved output buffer.
    pub fn render(&self, samples: &[f32], channel_count: u32) -> Result<Vec<f32>, MeasureError> {
        self.validate(channel_count)?;
        let channels = self.channels();
        let count = channel_count as usize;
        let len = samples
            .len()
            .checked_mul(count)
            .ok_or_else(|| MeasureError::InvalidConfig("output buffer is too large".into()))?;
        let mut output = vec![0.0; len];
        let mut mask = vec![0; count];
        for &channel in channels {
            mask[usize::from(channel)] = 1;
        }
        render_output(samples, 0, &mut output, count, 0, &mask);
        Ok(output)
    }
}

// Each Core Audio buffer can hold a subset of the device's channels.
pub fn render_output(
    samples: &[f32],
    position: usize,
    output: &mut [f32],
    channels: usize,
    base: usize,
    mask: &[u8],
) {
    for (offset, frame) in output.chunks_exact_mut(channels).enumerate() {
        let sample = samples
            .get(position.saturating_add(offset))
            .copied()
            .unwrap_or(0.0);
        for (channel, value) in frame.iter_mut().enumerate() {
            *value = if mask.get(base.saturating_add(channel)).copied().unwrap_or(0) != 0 {
                sample
            } else {
                0.0
            };
        }
    }
}

// A looping timeline: `first` on the masked channels, `second` on
// `second_channel`, silence elsewhere. Each Core Audio buffer can hold a
// subset of the device's channels.
/// The looped playback: two timelines and the frame where playback sits.
pub struct LoopSignal<'a> {
    pub first: &'a [f32],
    pub second: &'a [f32],
    pub position: usize,
}

/// Where the timelines land in the output buffer.
pub struct LoopRoute<'a> {
    pub channels: usize,
    pub base: usize,
    pub mask: &'a [u8],
    pub second_channel: usize,
}

pub fn render_loop(signal: LoopSignal<'_>, output: &mut [f32], route: LoopRoute<'_>) {
    let LoopSignal {
        first,
        second,
        position,
    } = signal;
    let LoopRoute {
        channels,
        base,
        mask,
        second_channel,
    } = route;
    let period = first.len();
    for (offset, frame) in output.chunks_exact_mut(channels).enumerate() {
        let index = if period == 0 {
            0
        } else {
            position.wrapping_add(offset) % period
        };
        let sample = first.get(index).copied().unwrap_or(0.0);
        let other = second.get(index).copied().unwrap_or(0.0);
        for (channel, value) in frame.iter_mut().enumerate() {
            let device = base.saturating_add(channel);
            *value = if device == second_channel {
                other
            } else if mask.get(device).copied().unwrap_or(0) != 0 {
                sample
            } else {
                0.0
            };
        }
    }
}

#[cfg(test)]
mod output_route_tests {
    use super::{render_loop, render_output, LoopRoute, LoopSignal, OutputRoute};

    #[test]
    pub(super) fn validates_and_renders_selected_channels() {
        let route = OutputRoute::Channels(vec![1, 3]);
        assert!(route.validate(3).is_err());
        assert!(OutputRoute::Channels(vec![]).validate(4).is_err());
        assert_eq!(
            route.render(&[0.5, -0.5], 4).unwrap(),
            vec![0.0, 0.5, 0.0, 0.5, 0.0, -0.5, 0.0, -0.5]
        );
        assert_eq!(
            OutputRoute::Channel(0).render(&[1.0], 2).unwrap(),
            vec![1.0, 0.0]
        );
        let mut output = [9.0; 6];
        render_output(&[0.5, -0.5], 1, &mut output, 2, 2, &[0, 0, 0, 1]);
        assert_eq!(output, [0.0, -0.5, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    pub(super) fn loop_rendering_wraps_and_puts_the_second_timeline_on_its_channel() {
        let mut output = [9.0; 8];
        render_loop(
            LoopSignal {
                first: &[1.0, 2.0, 3.0],
                second: &[-1.0, -2.0, -3.0],
                position: 2,
            },
            &mut output,
            LoopRoute {
                channels: 2,
                base: 0,
                mask: &[1, 0],
                second_channel: 1,
            },
        );
        assert_eq!(output, [3.0, -3.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
        let mut empty = [9.0; 4];
        render_loop(
            LoopSignal {
                first: &[],
                second: &[],
                position: 0,
            },
            &mut empty,
            LoopRoute {
                channels: 2,
                base: 0,
                mask: &[1, 0],
                second_channel: 1,
            },
        );
        assert_eq!(empty, [0.0; 4]);
    }
}
