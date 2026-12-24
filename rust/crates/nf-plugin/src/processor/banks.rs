//! Published bank set: correction and EQ banks plus automatic headroom.
#![allow(clippy::wildcard_imports)]

use super::*;

/// The complete published processing document.
///
/// The dedicated correction stage (`nf-correction`) and the EQ stage are
/// compiled together off the audio thread and published as one fixed-size
/// value, so the audio thread never sees a half-updated chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BankSet {
    /// Dedicated room/headphone correction, compiled by `nf-correction`.
    pub correction: CorrectionCoreBank,
    /// Target curve, processed after correction.
    pub eq: EqBank,
    /// Whether automatic headroom is applied. Off is the pre-headroom
    /// behaviour: only the correction stage's own preamp remains.
    pub(super) auto_headroom: bool,
    /// Headroom measured on the composite response, in dB (<= 0), computed when
    /// the set is built. Applied only while `auto_headroom` is on.
    pub(super) headroom_db: f32,
    /// Monotonic identity of this publish, used for one-compare adoption.
    pub(super) build_id: u64,
}

// Realtime payload: this size is copied on the audio thread through the triple
// buffer. A size change needs a realtime review (REALTIME_AUDIO.md).
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<BankSet>() == 2808);

impl BankSet {
    /// Bundle two already-compiled banks for publication.
    ///
    /// Automatic headroom is on. The composite peak search runs here, on the
    /// control thread, so the audio thread only copies a gain.
    pub fn new(correction: CorrectionCoreBank, eq: EqBank) -> Self {
        // The EQ graphic stage must have been merged with exactly this
        // correction's graphic gains, or it plays those of another one.
        debug_assert!(
            correction.merged_graphic_db() == eq.correction_graphic_db(),
            "EQ bank was not merged with this correction's graphic gains"
        );
        // The merged gains play whenever the chain does, so a correction that is
        // switched off must not leave any behind.
        debug_assert!(
            correction.enabled() || correction.merged_graphic_db() == [0.0; GRAPHIC_BAND_COUNT],
            "a disabled correction still has graphic gains"
        );
        let (peak_db, _) = played_peak(&correction, &eq);
        Self {
            correction,
            eq,
            auto_headroom: true,
            headroom_db: headroom_gain_db(peak_db),
            build_id: next_build_id(),
        }
    }

    /// Turn automatic headroom on or off. Off restores the pre-headroom
    /// output level exactly; the profile's `safety.autoGain` drives this.
    pub fn with_auto_headroom(mut self, enabled: bool) -> Self {
        self.auto_headroom = enabled;
        self.build_id = next_build_id();
        self
    }

    /// The automatic headroom this set applies, in dB: the measured value when it
    /// is on, zero when it is off.
    pub fn applied_headroom_db(&self) -> f32 {
        if self.auto_headroom {
            self.headroom_db
        } else {
            0.0
        }
    }

    /// A flat set that is bit-exact at unity when correction is enabled.
    pub fn flat(sample_rate: u32) -> Self {
        Self::new(
            CorrectionCoreBank::flat(sample_rate),
            EqBank::flat(sample_rate),
        )
    }

    pub fn build_id(&self) -> u64 {
        self.build_id
    }

    pub fn sample_rate(&self) -> u32 {
        self.eq.sample_rate()
    }
}

/// Peak of everything a set plays, in dB and Hz, before automatic headroom.
///
/// The search runs per channel, so a per-channel band is only counted on the
/// channel it plays on.
pub(super) fn played_peak(correction: &CorrectionCoreBank, eq: &EqBank) -> (f32, f32) {
    composite_peak(eq.sample_rate, |channel, frequency_hz| {
        played_response_db(correction, eq, channel, frequency_hz)
    })
}

/// What one channel plays at one frequency, in dB, before automatic headroom.
/// Control thread only.
pub fn played_response_db(
    correction: &CorrectionCoreBank,
    eq: &EqBank,
    channel: usize,
    frequency_hz: f32,
) -> f32 {
    correction.preamp_db()
        + correction.channel_filter_response_db(channel, frequency_hz)
        + eq.channel_response_db(channel, frequency_hz)
}
