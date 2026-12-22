//! Writes the finished stereo to two channels of the output device. A device
//! can give one buffer for all its channels, one per stream, or one per
//! channel, so a channel is counted across the buffers.

use crate::app_mix::{AudioBuffer, AudioBufferList};
use crate::CallbackContext;
use std::ffi::c_void;

/// The frames one buffer has room for.
fn room(buffer: &AudioBuffer) -> usize {
    let frame = buffer.channels as usize * size_of::<f32>();
    if buffer.data.is_null() || frame == 0 {
        0
    } else {
        buffer.bytes as usize / frame
    }
}

/// The buffer that holds `channel` of the device, and its place in a frame.
fn locate(buffers: &[AudioBuffer], channel: u16) -> Option<(&AudioBuffer, usize)> {
    let mut left = u32::from(channel);
    for buffer in buffers {
        if left < buffer.channels {
            return Some((buffer, left as usize));
        }
        left -= buffer.channels;
    }
    None
}

/// Put `stereo` on `channels` and leave every other sample as it is. A mono
/// output, such as a headset during a call, gets the mean of both sides. When
/// the device has lost one of the channels, the first two play instead of
/// nothing. Returns the frames the output asked for.
///
/// # Safety
/// The data of every buffer must be null or hold `bytes` writable bytes.
unsafe fn write(buffers: &[AudioBuffer], stereo: &[f32], channels: [u16; 2]) -> usize {
    let total: u32 = buffers.iter().map(|buffer| buffer.channels).sum();
    let Some(first) = buffers.first() else {
        return 0;
    };
    let wanted = room(first);
    let stereo = stereo.as_chunks::<2>().0;
    if total == 1 {
        for (index, [left, right]) in stereo.iter().take(wanted).enumerate() {
            // SAFETY: `index` is below the frames this mono buffer has room for.
            unsafe { *first.data.add(index) = 0.5 * (left + right) };
        }
        return wanted;
    }
    let lost = channels.iter().any(|channel| u32::from(*channel) >= total);
    let channels = if lost { [0, 1] } else { channels };
    for (side, channel) in channels.into_iter().enumerate() {
        let Some((buffer, place)) = locate(buffers, channel) else {
            continue;
        };
        let stride = buffer.channels as usize;
        for (index, frame) in stereo.iter().take(room(buffer)).enumerate() {
            // SAFETY: `index` is below the frames the buffer has room for, and
            // `place` is below the channels of one frame.
            unsafe { *buffer.data.add(index * stride + place) = frame[side] };
        }
    }
    wanted
}

/// Realtime: called by the shim with the block `callback` just made.
///
/// # Safety
/// `ctx` must be the session's `CallbackContext`, `output` the IOProc's list,
/// and `stereo` must hold `frames` stereo frames.
#[no_mangle]
unsafe extern "C" fn nf_live_write_output(
    ctx: *mut c_void,
    output: *mut AudioBufferList,
    stereo: *const f32,
    frames: u32,
) -> u32 {
    if ctx.is_null() || output.is_null() || stereo.is_null() {
        return 0;
    }
    // SAFETY: the caller keeps the context, the list with its `count` buffers
    // and `frames * 2` samples alive and unshared for this call.
    unsafe {
        let channels = (*ctx.cast::<CallbackContext>()).channels;
        let buffers = std::slice::from_raw_parts(
            std::ptr::addr_of!((*output).buffers).cast::<AudioBuffer>(),
            (*output).count as usize,
        );
        let stereo = std::slice::from_raw_parts(stereo, frames as usize * 2);
        write(buffers, stereo, channels) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::assert_no_alloc;

    const FRAMES: usize = 8;

    /// Writes a block to a device whose streams have `streams` channels each.
    /// Returns what each device channel got, frame by frame.
    fn written(streams: &[u32], channels: [u16; 2]) -> Vec<Vec<f32>> {
        let stereo: Vec<f32> = (0..FRAMES)
            .flat_map(|frame| [frame as f32 + 1.0, frame as f32 + 1.5])
            .collect();
        let mut data: Vec<Vec<f32>> = streams
            .iter()
            .map(|channels| vec![0.0; FRAMES * *channels as usize])
            .collect();
        let buffers: Vec<AudioBuffer> = data
            .iter_mut()
            .zip(streams)
            .map(|(samples, channels)| AudioBuffer {
                channels: *channels,
                bytes: size_of_val(samples.as_slice()) as u32,
                data: samples.as_mut_ptr(),
            })
            .collect();
        // SAFETY: each buffer points at its own samples, which outlive the call.
        let wanted = assert_no_alloc(|| unsafe { write(&buffers, &stereo, channels) });
        assert_eq!(wanted, FRAMES);
        data.iter()
            .zip(streams)
            .flat_map(|(samples, count)| {
                let count = *count as usize;
                (0..count)
                    .map(move |place| samples.iter().skip(place).step_by(count).copied().collect())
            })
            .collect()
    }

    fn side(offset: f32) -> Vec<f32> {
        (0..FRAMES).map(|frame| frame as f32 + offset).collect()
    }

    #[test]
    fn the_pair_plays_on_its_channels_and_the_others_stay_silent() {
        let layouts: [&[u32]; 7] = [&[2], &[1, 1], &[6], &[2, 4], &[8], &[2, 2, 2, 2], &[1; 8]];
        for streams in layouts {
            let total = streams.iter().sum::<u32>() as u16;
            for left in 0..total {
                for right in (0..total).filter(|right| *right != left) {
                    let device = written(streams, [left, right]);
                    for (channel, got) in device.iter().enumerate() {
                        let wanted = if channel == usize::from(left) {
                            side(1.0)
                        } else if channel == usize::from(right) {
                            side(1.5)
                        } else {
                            vec![0.0; FRAMES]
                        };
                        assert_eq!(*got, wanted, "{streams:?} {left} {right}: {channel}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_mono_output_gets_the_mean_whatever_the_route() {
        for channels in [[0, 1], [2, 3]] {
            assert_eq!(written(&[1], channels), [side(1.25)]);
        }
    }

    #[test]
    fn channels_the_device_lost_fall_back_to_the_first_two() {
        let device = written(&[2], [2, 3]);
        assert_eq!(device, [side(1.0), side(1.5)]);
    }

    #[test]
    fn a_short_block_leaves_the_tail_silent() {
        let mut samples = vec![0.0_f32; 4 * 4];
        let buffer = AudioBuffer {
            channels: 4,
            bytes: size_of_val(samples.as_slice()) as u32,
            data: samples.as_mut_ptr(),
        };
        // SAFETY: the buffer points at `samples`, which outlives the call.
        let wanted = unsafe { write(&[buffer], &[1.0, 2.0], [1, 3]) };
        assert_eq!(wanted, 4, "the caller sees that frames are missing");
        assert_eq!(samples[..5], [0.0, 1.0, 0.0, 2.0, 0.0]);
    }
}
