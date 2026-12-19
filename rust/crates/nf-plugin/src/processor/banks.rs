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
    /// Target curve, user EQ and safety headroom, processed after correction.
    pub eq: EqBank,
    /// `true` for legacy stored-correction documents, which predate the split
    /// and contain the whole chain. In that mode the Correction switch and
    /// bypass keep their original bit-exact pass-through semantics instead of
    /// the level-matched preamp-only A/B used for profiles.
    pub full_chain_bypass: bool,
    /// Whether automatic headroom is applied. Off is the pre-headroom
    /// behaviour: only the correction stage's own preamp remains.
    pub(super) auto_headroom: bool,
    /// Headroom measured on the composite response of each branch, computed
    /// when the set is built. Applied only while `auto_headroom` is on.
    pub(super) headroom: AutoHeadroom,
    /// Monotonic identity of this publish, used for one-compare adoption.
    pub(super) build_id: u64,
}

// Realtime payload: this size is copied on the audio thread through the triple
// buffer. A size change needs a realtime review (REALTIME_AUDIO.md).
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<BankSet>() == 3424);

impl BankSet {
    /// Bundle two already-compiled banks for publication.
    ///
    /// Automatic headroom is on. The composite peak search runs here, on the
    /// control thread, so the audio thread only copies three gains.
    pub fn new(correction: CorrectionCoreBank, eq: EqBank, full_chain_bypass: bool) -> Self {
        // The EQ graphic stage must have been merged with exactly this
        // correction's graphic gains, or the bypass and dry paths disagree with
        // the summed path.
        debug_assert!(
            correction.merged_graphic_db() == eq.correction_graphic_db(),
            "EQ bank was not merged with this correction's graphic gains"
        );
        let headroom = compute_auto_headroom(&correction, &eq);
        Self {
            correction,
            eq,
            full_chain_bypass,
            auto_headroom: true,
            headroom,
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

    /// The headroom gains this set applies: the measured values when automatic
    /// headroom is on, zero when it is off.
    pub fn applied_headroom(&self) -> AutoHeadroom {
        if self.auto_headroom {
            self.headroom
        } else {
            AutoHeadroom::default()
        }
    }

    /// A flat set that is bit-exact at unity when correction is enabled.
    pub fn flat(sample_rate: u32) -> Self {
        Self::new(
            CorrectionCoreBank::flat(sample_rate),
            EqBank::flat(sample_rate),
            false,
        )
    }

    pub fn build_id(&self) -> u64 {
        self.build_id
    }

    pub fn sample_rate(&self) -> u32 {
        self.eq.sample_rate()
    }
}

/// Measure the automatic headroom for each branch from its composite response.
///
/// Each branch is searched per channel, so a per-channel band is only counted
/// on the channel it plays on. The gain for a branch is the negative of its
/// composite peak, clamped to [`nf_eq::headroom::MIN_AUTO_HEADROOM_DB`]. A branch with no
/// overshoot gets exactly 0 dB.
pub(super) fn compute_auto_headroom(correction: &CorrectionCoreBank, eq: &EqBank) -> AutoHeadroom {
    let gain_for = |branch| {
        let (peak_db, _) = branch_peak(correction, eq, branch);
        headroom_gain_db(peak_db)
    };
    let active_db = gain_for(Branch::Active);
    let bypass_db = gain_for(Branch::Bypass);
    AutoHeadroom {
        dry_db: gain_for(Branch::Dry),
        active_db,
        bypass_db,
    }
}
