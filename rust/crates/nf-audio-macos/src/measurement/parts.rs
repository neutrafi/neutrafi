//! Where a channel of the output or the microphone is in the private aggregate
//! that measures. The aggregate has every device once with all its channels, so
//! an audio interface that plays puts its own inputs before a USB microphone.

/// The channel of the aggregate that is `channel` of the device made of the
/// `parts` of it. `channels` holds the channel count of every part.
fn place(channels: &[u32], parts: &[u32], channel: u32) -> Option<u32> {
    let mut left = channel;
    for part in parts {
        let part = *part as usize;
        let own = *channels.get(part)?;
        if left < own {
            return Some(channels[..part].iter().sum::<u32>() + left);
        }
        left -= own;
    }
    None
}

/// [`place`] for the shim, or -1 when the device has no such channel.
///
/// # Safety
/// `channels` must hold `count` values and `parts` must hold `part_count`.
#[no_mangle]
unsafe extern "C" fn nf_measure_place_channel(
    channels: *const u32,
    count: u32,
    parts: *const u32,
    part_count: u32,
    channel: u32,
) -> i32 {
    // SAFETY: the shim passes two filled local arrays with their lengths.
    let (channels, parts) = unsafe {
        (
            std::slice::from_raw_parts(channels, count as usize),
            std::slice::from_raw_parts(parts, part_count as usize),
        )
    };
    place(channels, parts, channel).map_or(-1, |channel| channel as i32)
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn a_microphone_comes_after_the_inputs_of_the_output() {
        // An interface with 4 inputs plays and a USB microphone records.
        let inputs = [4, 1];
        assert_eq!(place(&inputs, &[1], 0), Some(4));
        assert_eq!(place(&inputs, &[1], 1), None);
        // Speakers without inputs shift nothing.
        assert_eq!(place(&[0, 1], &[1], 0), Some(0));
        // A microphone on the interface that plays.
        assert_eq!(place(&[4], &[0], 2), Some(2));
    }

    #[test]
    fn a_combined_device_counts_through_its_parts_in_its_own_order() {
        // The parts 2 and 0 are the microphone, and part 1 only plays.
        let inputs = [2, 2, 1];
        let placed: Vec<_> = (0..4)
            .map(|channel| place(&inputs, &[2, 0], channel))
            .collect();
        assert_eq!(placed, [Some(4), Some(0), Some(1), None]);
        // A part that is not connected has no channels.
        assert_eq!(place(&[0, 2], &[0, 1], 1), Some(1));
    }
}
