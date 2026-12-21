//! Moving samples between an interleaved block and the stereo pair the chain
//! plays. Platform-neutral and allocation-free.

/// Copies channels 0 and 1 of each frame into `stage` as interleaved stereo.
/// Frames are `channels` samples long; `channels` must be at least 2.
pub fn gather_front_pair(input: &[f32], channels: usize, stage: &mut [f32]) {
    if channels < 2 {
        return;
    }
    for (frame, pair) in input
        .chunks_exact(channels)
        .zip(stage.as_chunks_mut::<2>().0)
    {
        pair[0] = frame[0];
        pair[1] = frame[1];
    }
}

/// Writes interleaved stereo `stage` back into channels 0 and 1 of each frame.
/// Every other channel of `output` is left as it was.
pub fn scatter_front_pair(stage: &[f32], channels: usize, output: &mut [f32]) {
    if channels < 2 {
        return;
    }
    for (frame, pair) in output
        .chunks_exact_mut(channels)
        .zip(stage.as_chunks::<2>().0)
    {
        frame[0] = pair[0];
        frame[1] = pair[1];
    }
}

/// Copies `input` into `output`, or writes silence when there is no input.
/// Copies up to the shorter length and zeroes whatever `output` has left.
pub fn copy_or_silence(input: Option<&[f32]>, output: &mut [f32]) {
    match input {
        Some(source) => {
            let count = source.len().min(output.len());
            output[..count].copy_from_slice(&source[..count]);
            output[count..].fill(0.0);
        }
        None => output.fill(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gather_then_scatter_restores_the_block_exactly() {
        for channels in 2..=8 {
            let frames = 37;
            let block: Vec<f32> = (0..frames * channels)
                .map(|i| i as f32 * 0.25 - 40.0)
                .collect();
            let mut stage = vec![0.0; frames * 2];
            gather_front_pair(&block, channels, &mut stage);
            let mut output = vec![-1.0; block.len()];
            scatter_front_pair(&stage, channels, &mut output);
            for frame in 0..frames {
                let base = frame * channels;
                assert_eq!(output[base], block[base]);
                assert_eq!(output[base + 1], block[base + 1]);
                for channel in 2..channels {
                    // Other channels are not touched by scatter.
                    assert_eq!(output[base + channel], -1.0);
                }
            }
        }
    }

    #[test]
    fn gather_takes_only_the_front_pair() {
        // Three channels: L R C per frame.
        let block = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let mut stage = [0.0; 4];
        gather_front_pair(&block, 3, &mut stage);
        assert_eq!(stage, [1.0, 2.0, 4.0, 5.0]);
    }

    #[test]
    fn scatter_leaves_other_channels_alone() {
        let stage = [9.0, 8.0, 7.0, 6.0];
        let mut output = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        scatter_front_pair(&stage, 3, &mut output);
        assert_eq!(output, [9.0, 8.0, 3.0, 7.0, 6.0, 6.0]);
    }

    #[test]
    fn mono_is_never_split() {
        let block = [0.5, -0.5, 0.25];
        let mut stage = [7.0; 3];
        gather_front_pair(&block, 1, &mut stage);
        assert_eq!(stage, [7.0; 3]);
        let mut output = [1.0; 3];
        scatter_front_pair(&stage, 1, &mut output);
        assert_eq!(output, [1.0; 3]);
    }

    #[test]
    fn copy_or_silence_copies_or_zeroes() {
        let mut output = [1.0; 4];
        copy_or_silence(Some(&[0.1, 0.2]), &mut output);
        assert_eq!(output, [0.1, 0.2, 0.0, 0.0]);
        copy_or_silence(None, &mut output);
        assert_eq!(output, [0.0; 4]);
    }
}
