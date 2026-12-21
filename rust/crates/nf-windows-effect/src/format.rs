//! Format negotiation: which stream formats the effect accepts, and which
//! channels it corrects. Platform-neutral.

/// The parts of a stream format the effect looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub float32: bool,
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
    pub block_align: u16,
}

/// The most channels the front pair is corrected in. Above this, sound passes through.
pub const MAX_CORRECTED_CHANNELS: u16 = 8;

/// What the effect does with a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Channels 0 and 1 go through the correction; any others pass through.
    FrontPair,
    /// The whole block passes through unchanged.
    PassThrough,
}

/// Accepts a requested format. It must be 32-bit float with one sample per
/// channel per frame, at any rate and channel count. When the engine names
/// the other side of the connection, the two must match exactly: the effect
/// works in place and cannot convert.
pub fn accepts(opposite: Option<&Format>, requested: &Format) -> bool {
    let float_frames = requested.float32
        && requested.bits == 32
        && requested.channels >= 1
        && requested.rate > 0
        && u32::from(requested.block_align) == u32::from(requested.channels) * 4;
    float_frames && opposite.is_none_or(|other| other == requested)
}

/// Mono and more than 8 channels pass through. Two to eight channels correct
/// the front pair.
pub fn route(channels: u16) -> Route {
    if (2..=MAX_CORRECTED_CHANNELS).contains(&channels) {
        Route::FrontPair
    } else {
        Route::PassThrough
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float(channels: u16, rate: u32) -> Format {
        Format {
            float32: true,
            channels,
            rate,
            bits: 32,
            block_align: channels * 4,
        }
    }

    #[test]
    fn accepts_float32_at_any_rate_and_channel_count() {
        for rate in [8_000, 44_100, 48_000, 96_000, 384_000] {
            for channels in 1..=12 {
                let format = float(channels, rate);
                assert!(accepts(None, &format), "{channels} ch at {rate} Hz");
                assert!(accepts(Some(&format), &format));
            }
        }
    }

    #[test]
    fn refuses_integer_and_padded_formats() {
        let mut integer = float(2, 48_000);
        integer.float32 = false;
        integer.bits = 16;
        integer.block_align = 4;
        assert!(!accepts(None, &integer));

        let mut padded = float(2, 48_000);
        padded.bits = 24;
        padded.block_align = 8;
        assert!(!accepts(None, &padded));

        let mut zero_channels = float(2, 48_000);
        zero_channels.channels = 0;
        assert!(!accepts(None, &zero_channels));

        let mut zero_rate = float(2, 48_000);
        zero_rate.rate = 0;
        assert!(!accepts(None, &zero_rate));
    }

    #[test]
    fn refuses_a_format_that_differs_from_the_other_side() {
        let stereo = float(2, 48_000);
        assert!(!accepts(Some(&float(2, 44_100)), &stereo));
        assert!(!accepts(Some(&float(6, 48_000)), &stereo));
    }

    #[test]
    fn corrects_the_front_pair_of_two_to_eight_channels_only() {
        assert_eq!(route(1), Route::PassThrough);
        assert_eq!(route(2), Route::FrontPair);
        assert_eq!(route(3), Route::FrontPair);
        assert_eq!(route(8), Route::FrontPair);
        assert_eq!(route(9), Route::PassThrough);
        assert_eq!(route(16), Route::PassThrough);
    }
}
