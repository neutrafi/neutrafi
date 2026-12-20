//! Channel routing, the default channel mask and run deadlines for the WASAPI
//! loops. Pure: no allocation happens in `select_frames`, so the capture loop
//! can call it.

use nf_measure::{MeasureError, OutputRoute};
use std::time::Duration;

/// Time a run may take beyond its own length before it counts as stalled.
const RUN_SLACK: Duration = Duration::from_secs(2);

/// Indices of the capture channels to record: the microphone first, then the
/// loopback reference when one is set. Each must exist on the device.
pub fn input_selection(
    input_channel: u32,
    loopback_channel: Option<u32>,
    channel_count: u32,
) -> Result<Vec<usize>, MeasureError> {
    let mut selected = Vec::with_capacity(2);
    for (name, channel) in [
        ("input", Some(input_channel)),
        ("loopback", loopback_channel),
    ] {
        let Some(channel) = channel else { continue };
        if channel >= channel_count {
            return Err(MeasureError::InvalidConfig(format!(
                "{name} channel {channel} is out of range for device with {channel_count} channels"
            )));
        }
        selected.push(channel as usize);
    }
    Ok(selected)
}

/// The 0/1 mask `render_output` reads: 1 on each route channel of a device with
/// `channel_count` channels. The route is validated first.
pub fn output_mask(route: &OutputRoute, channel_count: u32) -> Result<Vec<u8>, MeasureError> {
    route.validate(channel_count)?;
    let mut mask = vec![0_u8; channel_count as usize];
    for &channel in route.channels() {
        mask[usize::from(channel)] = 1;
    }
    Ok(mask)
}

/// Copies the `selected` channels of `input` (interleaved, `channels` wide)
/// into `output` (interleaved, `selected.len()` wide). Returns the frames
/// copied, the smaller of what each side holds.
pub fn select_frames(
    input: &[f32],
    channels: usize,
    selected: &[usize],
    output: &mut [f32],
) -> usize {
    let width = selected.len();
    if channels == 0 || width == 0 {
        return 0;
    }
    let frames = (input.len() / channels).min(output.len() / width);
    for (frame, out) in input
        .chunks_exact(channels)
        .zip(output.chunks_exact_mut(width))
        .take(frames)
    {
        for (slot, &channel) in out.iter_mut().zip(selected) {
            *slot = frame.get(channel).copied().unwrap_or(0.0);
        }
    }
    frames
}

/// The channel mask Windows expects for a format with no mask of its own:
/// the first `channels` speakers.
pub fn default_channel_mask(channels: u32) -> u32 {
    if channels >= 32 {
        u32::MAX
    } else {
        (1_u32 << channels).wrapping_sub(1)
    }
}

/// How long a run of `total_frames` at `sample_rate` may take before it is
/// reported as stalled: its own length plus a fixed slack.
pub fn run_deadline(total_frames: usize, sample_rate: u32) -> Duration {
    Duration::from_secs_f64(total_frames as f64 / f64::from(sample_rate.max(1))) + RUN_SLACK
}
