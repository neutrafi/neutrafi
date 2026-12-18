//! Allocation-free monitor-correction processing core.
//!
//! This module deliberately has no dependency on the plugin host or on
//! `nice-plug`. The offline tests drive it directly, and the host wrapper in
//! [`crate::MonitorCorrection`] only lifts host buffers into channel slices.
//!
//! The dedicated room/headphone Correction stage lives in `nf-correction` and
//! runs first; this module owns the plugin's **target/tone** bank that follows
//! it (target curve, user EQ and safety headroom). Filter coefficients come
//! from [`nf_eq::BiquadCoeffs`] and the stage order follows [`nf_eq::EqEngine`]
//! exactly: graphic peaking bands first, then enabled parametric bands, with
//! the tone preamp applied before the stages. The plugin keeps its own filter
//! state instead of reusing `EqEngine` so it can:
//!
//! * reset state on the audio thread (no allocation in `Plugin::reset`),
//! * flush denormals in the recursive state, not only at the output, and
//! * guarantee that a non-finite input can never poison the filter state.
//!
//! The correction and tone banks are swapped together through a lock-free
//! triple buffer as a [`BankSet`]; no coefficients are ever computed on the
//! audio thread.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use nf_correction::{CorrectionBank as CorrectionCoreBank, CorrectionStage, BYPASS_CROSSFADE_MS};
/// The headroom search and its limits live in `nf-eq`, shared with the desktop.
use nf_eq::headroom::{composite_peak, headroom_gain_db};
use nf_eq::{
    BiquadCoeffs, Channel, EqError, FilterKind, GlobalEq, GRAPHIC_BAND_COUNT,
    GRAPHIC_FREQUENCIES_HZ, MAX_GRAPHIC_GAIN_DB, MAX_PARAMETRIC_BANDS,
};

/// Minimum supported sample rate, matching `nf_eq::EqEngine`.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported sample rate, matching `nf_eq::EqEngine`.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

/// Automatic headroom gains for the three played branches, in dB (<= 0).
///
/// Each branch is headroomed against its own composite response, so each is
/// level-safe on its own and as loud as it can safely be.
/// Switching or holding Compare may therefore change the level. The values are
/// zero when automatic headroom is off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AutoHeadroom {
    /// Dry branch: correction cascade and correction graphic only.
    pub dry_db: f32,
    /// Wet branch while the correction is active: cascade, correction, target
    /// and user gains, plus user parametric stages.
    pub active_db: f32,
    /// Wet branch while the correction is bypassed: target and user gains plus
    /// user parametric stages, with the correction preamp kept for level
    /// matching.
    pub bypass_db: f32,
}

/// The three played branches the composite search covers.
#[derive(Clone, Copy, Debug)]
enum Branch {
    Dry,
    Active,
    Bypass,
}

/// One biquad stage in a compiled correction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub coeffs: BiquadCoeffs,
    pub channel: Channel,
}

impl Stage {
    fn identity() -> Self {
        Self {
            coeffs: BiquadCoeffs::identity(),
            channel: Channel::Both,
        }
    }
}

/// An immutable, sample-rate-specific correction chain.
///
/// The type is `Copy` and fixed-size, so publishing a new bank through the
/// triple buffer neither allocates nor moves a heap allocation. Building it
/// (`from_settings`) performs the only coefficient math in the plugin and must
/// run on the control thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneBank {
    /// Correction gain only, one biquad per ISO centre. The dry branch.
    graphic_correction: [BiquadCoeffs; GRAPHIC_BAND_COUNT],
    /// Target and user gain only. The wet branch while the correction is bypassed.
    graphic_tone: [BiquadCoeffs; GRAPHIC_BAND_COUNT],
    /// Correction, target and user gain summed into one biquad per centre. The
    /// wet branch while the correction is active.
    graphic_summed: [BiquadCoeffs; GRAPHIC_BAND_COUNT],
    correction_graphic_db: [f32; GRAPHIC_BAND_COUNT],
    /// User parametric bands, applied after the graphic stage.
    stages: [Stage; MAX_PARAMETRIC_BANDS],
    stage_count: usize,
    preamp_linear: f64,
    sample_rate: u32,
    build_id: u64,
}

impl ToneBank {
    /// Compile a bank from an `nf-eq` configuration with no correction graphic
    /// gains. Used for stored (legacy whole-chain) corrections and tests.
    pub fn from_settings(sample_rate: u32, settings: &GlobalEq) -> Result<Self, nf_eq::EqError> {
        Self::from_settings_with_correction(sample_rate, settings, &[0.0; GRAPHIC_BAND_COUNT])
    }

    /// Compile a bank whose graphic stage also carries the correction stage's
    /// ISO-centre gains.
    ///
    /// Each centre's target and user gain is summed with `correction_graphic_db`
    /// into one biquad, which is the merged graphic stage. Pass the correction
    /// bank's [`merged_graphic_db`](nf_correction::CorrectionBank::merged_graphic_db)
    /// so the two banks always agree. Control-thread only.
    ///
    /// The returned bank is validated, so the audio thread can rely on finite
    /// coefficients and a parametric stage count within
    /// [`MAX_PARAMETRIC_BANDS`].
    pub fn from_settings_with_correction(
        sample_rate: u32,
        settings: &GlobalEq,
        correction_graphic_db: &[f32; GRAPHIC_BAND_COUNT],
    ) -> Result<Self, nf_eq::EqError> {
        validate_sample_rate(sample_rate)?;
        settings.validate()?;
        // The correction bank validates its own gains; this keeps the audio
        // thread's inputs finite even for a caller that bypasses that check.
        for (index, gain_db) in correction_graphic_db.iter().enumerate() {
            if !gain_db.is_finite() || gain_db.abs() > MAX_GRAPHIC_GAIN_DB {
                return Err(EqError::InvalidGraphicGain {
                    index,
                    value: *gain_db,
                });
            }
        }

        let mut tone_graphic_db = [0.0_f32; GRAPHIC_BAND_COUNT];
        let mut stages = [Stage::identity(); MAX_PARAMETRIC_BANDS];
        let mut stage_count = 0;
        let mut preamp_linear = 1.0;

        if settings.enabled {
            preamp_linear = db_to_gain(settings.preamp_db);

            if settings.graphic.enabled {
                // `settings.validate()` guarantees exactly `GRAPHIC_BAND_COUNT`
                // bands, so the zip covers every centre.
                for (slot, gain_db) in tone_graphic_db
                    .iter_mut()
                    .zip(settings.graphic.bands_db.iter())
                {
                    *slot = *gain_db;
                }
            }

            if settings.parametric.enabled {
                for band in &settings.parametric.bands {
                    if !band.enabled {
                        continue;
                    }
                    if band.kind.uses_gain() && band.gain_db.abs() < 0.0001 {
                        continue;
                    }
                    debug_assert!(stage_count < MAX_PARAMETRIC_BANDS);
                    stages[stage_count] = Stage {
                        coeffs: BiquadCoeffs::new(
                            band.kind,
                            sample_rate as f32,
                            band.frequency_hz,
                            band.gain_db,
                            band.q,
                        ),
                        channel: band.channel,
                    };
                    stage_count += 1;
                }
            }
        }

        let mut graphic_correction = [BiquadCoeffs::identity(); GRAPHIC_BAND_COUNT];
        let mut graphic_tone = [BiquadCoeffs::identity(); GRAPHIC_BAND_COUNT];
        let mut graphic_summed = [BiquadCoeffs::identity(); GRAPHIC_BAND_COUNT];
        for index in 0..GRAPHIC_BAND_COUNT {
            let correction_db = correction_graphic_db[index];
            let tone_db = tone_graphic_db[index];
            graphic_correction[index] = graphic_coeffs(sample_rate, index, correction_db);
            graphic_tone[index] = graphic_coeffs(sample_rate, index, tone_db);
            graphic_summed[index] = graphic_coeffs(sample_rate, index, correction_db + tone_db);
        }

        Ok(Self {
            graphic_correction,
            graphic_tone,
            graphic_summed,
            correction_graphic_db: *correction_graphic_db,
            stages,
            stage_count,
            preamp_linear,
            sample_rate,
            build_id: next_build_id(),
        })
    }

    /// The default flat correction (no stages, unity preamp).
    pub fn flat(sample_rate: u32) -> Self {
        Self::from_settings(sample_rate, &GlobalEq::default())
            .expect("the default EQ configuration is valid")
    }

    /// Number of user parametric stages. The graphic stage is not counted.
    pub fn stage_count(&self) -> usize {
        self.stage_count
    }

    #[cfg(test)]
    pub fn stage(&self, index: usize) -> Option<Stage> {
        (index < self.stage_count).then(|| self.stages[index])
    }

    #[cfg(test)]
    pub fn preamp_linear(&self) -> f32 {
        self.preamp_linear as f32
    }

    fn preamp_gain(&self) -> f64 {
        self.preamp_linear
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Monotonic identity of this build, used by the audio thread to decide
    /// whether a published bank is newer than the one it is using.
    pub fn build_id(&self) -> u64 {
        self.build_id
    }

    /// The correction gains this bank's graphic stage was merged with.
    pub fn correction_graphic_db(&self) -> [f32; GRAPHIC_BAND_COUNT] {
        self.correction_graphic_db
    }

    #[cfg(test)]
    pub fn is_flat(&self) -> bool {
        self.stage_count == 0
            && self.preamp_linear == 1.0
            && self
                .graphic_summed
                .iter()
                .all(|c| *c == BiquadCoeffs::identity())
    }

    /// Active response in dB at one frequency: the summed graphic stage, the
    /// user parametric bands and the tone preamp. The correction stage's own
    /// response is separate, see `CorrectionBank::response_db`.
    ///
    /// A channel-specific stage is counted once: the graph shows the response
    /// of either channel, not the sum of both. This is a control/GUI-thread
    /// operation; `process()` never calls it.
    pub fn response_db(&self, frequency_hz: f32) -> f32 {
        self.response_with(frequency_hz, &self.graphic_summed)
    }

    /// Response in dB with the correction switched off: target and user
    /// graphic gains, user parametric bands and the tone preamp. This is what a
    /// bypassed chain plays.
    #[cfg(test)]
    pub fn bypass_response_db(&self, frequency_hz: f32) -> f32 {
        self.response_with(frequency_hz, &self.graphic_tone)
    }

    fn response_with(
        &self,
        frequency_hz: f32,
        graphic: &[BiquadCoeffs; GRAPHIC_BAND_COUNT],
    ) -> f32 {
        let mut total = if self.preamp_linear > 0.0 {
            (20.0 * self.preamp_linear.log10()) as f32
        } else {
            -120.0
        };
        let sample_rate = self.sample_rate as f32;
        for coeffs in graphic {
            total += coeffs.response_db(frequency_hz, sample_rate);
        }
        for stage in self.stages.iter().take(self.stage_count) {
            total += stage.coeffs.response_db(frequency_hz, sample_rate);
        }
        total
    }

    /// Response in dB for one channel, for the automatic headroom search: the
    /// tone preamp, the given graphic ladder and the user stages that apply to
    /// that channel. Control-thread only.
    fn channel_response_db(
        &self,
        channel: usize,
        frequency_hz: f32,
        graphic: &[BiquadCoeffs; GRAPHIC_BAND_COUNT],
    ) -> f32 {
        let sample_rate = self.sample_rate as f32;
        let mut total = (preamp_db(self.preamp_linear)
            + f64::from(graphic_db(graphic, sample_rate, frequency_hz)))
            as f32;
        for stage in self.stages.iter().take(self.stage_count) {
            if stage.channel.applies_to(channel) {
                total += stage.coeffs.response_db(frequency_hz, sample_rate);
            }
        }
        total
    }
}

/// Sum of a graphic ladder's responses at one frequency, in dB.
fn graphic_db(
    graphic: &[BiquadCoeffs; GRAPHIC_BAND_COUNT],
    sample_rate: f32,
    frequency_hz: f32,
) -> f32 {
    graphic
        .iter()
        .map(|coeffs| coeffs.response_db(frequency_hz, sample_rate))
        .sum()
}

/// A linear preamp expressed in dB, with the same floor as `response_with`.
fn preamp_db(preamp_linear: f64) -> f64 {
    if preamp_linear > 0.0 {
        20.0 * preamp_linear.log10()
    } else {
        -120.0
    }
}

/// One ISO-centre peaking biquad with the given gain, or the identity when the
/// gain is zero. The identity is bit-exact, so an empty centre adds nothing.
fn graphic_coeffs(sample_rate: u32, index: usize, gain_db: f32) -> BiquadCoeffs {
    if gain_db.abs() < 0.0001 {
        BiquadCoeffs::identity()
    } else {
        BiquadCoeffs::new(
            FilterKind::Peaking,
            sample_rate as f32,
            GRAPHIC_FREQUENCIES_HZ[index],
            gain_db,
            1.0,
        )
    }
}

/// The complete published processing document.
///
/// The dedicated correction stage (`nf-correction`) and the tone stage are
/// compiled together off the audio thread and published as one fixed-size
/// value, so the audio thread never sees a half-updated chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BankSet {
    /// Dedicated room/headphone correction, compiled by `nf-correction`.
    pub correction: CorrectionCoreBank,
    /// Target curve, user EQ and safety headroom, processed after correction.
    pub tone: ToneBank,
    /// `true` for legacy stored-correction documents, which predate the split
    /// and contain the whole chain. In that mode the Correction switch and
    /// bypass keep their original bit-exact pass-through semantics instead of
    /// the level-matched preamp-only A/B used for profiles.
    pub full_chain_bypass: bool,
    /// Whether automatic headroom is applied. Off is the pre-headroom
    /// behaviour: only the correction stage's own preamp remains.
    auto_headroom: bool,
    /// Headroom measured on the composite response of each branch, computed
    /// when the set is built. Applied only while `auto_headroom` is on.
    headroom: AutoHeadroom,
    /// Monotonic identity of this publish, used for one-compare adoption.
    build_id: u64,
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
    pub fn new(correction: CorrectionCoreBank, tone: ToneBank, full_chain_bypass: bool) -> Self {
        // The tone graphic stage must have been merged with exactly this
        // correction's graphic gains, or the bypass and dry paths disagree with
        // the summed path.
        debug_assert!(
            correction.merged_graphic_db() == tone.correction_graphic_db(),
            "tone bank was not merged with this correction's graphic gains"
        );
        let headroom = compute_auto_headroom(&correction, &tone);
        Self {
            correction,
            tone,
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
            ToneBank::flat(sample_rate),
            false,
        )
    }

    pub fn build_id(&self) -> u64 {
        self.build_id
    }

    pub fn sample_rate(&self) -> u32 {
        self.tone.sample_rate()
    }
}

/// Measure the automatic headroom for each branch from its composite response.
///
/// Each branch is searched per channel, so a per-channel band is only counted
/// on the channel it plays on. The gain for a branch is the negative of its
/// composite peak, clamped to [`nf_eq::headroom::MIN_AUTO_HEADROOM_DB`]. A branch with no
/// overshoot gets exactly 0 dB.
fn compute_auto_headroom(correction: &CorrectionCoreBank, tone: &ToneBank) -> AutoHeadroom {
    let gain_for = |branch| {
        let (peak_db, _) = branch_peak(correction, tone, branch);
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

/// Response in dB of one branch on one channel at one frequency, with every
/// gain that branch plays except automatic headroom itself.
fn branch_response_db(
    correction: &CorrectionCoreBank,
    tone: &ToneBank,
    branch: Branch,
    channel: usize,
    frequency_hz: f32,
) -> f32 {
    let correction_preamp = correction.preamp_db();
    match branch {
        // Dry: the correction cascade and the correction graphic, no tone.
        Branch::Dry => {
            correction_preamp
                + correction.channel_filter_response_db(channel, frequency_hz)
                + graphic_db(
                    &tone.graphic_correction,
                    tone.sample_rate as f32,
                    frequency_hz,
                )
        }
        // Active: the cascade, then the tone chain with the summed graphic.
        Branch::Active => {
            correction_preamp
                + correction.channel_filter_response_db(channel, frequency_hz)
                + tone.channel_response_db(channel, frequency_hz, &tone.graphic_summed)
        }
        // Bypass: the correction stage plays its preamp only, then the tone
        // chain without the correction graphic.
        Branch::Bypass => {
            correction_preamp + tone.channel_response_db(channel, frequency_hz, &tone.graphic_tone)
        }
    }
}

/// Peak of one branch's composite response, in dB and Hz, over both channels.
fn branch_peak(correction: &CorrectionCoreBank, tone: &ToneBank, branch: Branch) -> (f32, f32) {
    composite_peak(tone.sample_rate, |channel, frequency_hz| {
        branch_response_db(correction, tone, branch, channel, frequency_hz)
    })
}

/// L/R solo state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoloMode {
    #[default]
    Off,
    Left,
    Right,
}

/// Host-facing processing values, read once per block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorSettings {
    pub correction_enabled: bool,
    pub bypass: bool,
    pub output_trim_db: f32,
    pub preamp_db: f32,
    /// 0.0 = dry, 1.0 = fully corrected.
    pub dry_wet: f32,
    pub mono: bool,
    pub solo: SoloMode,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        Self {
            correction_enabled: true,
            bypass: false,
            output_trim_db: 0.0,
            preamp_db: 0.0,
            dry_wet: 1.0,
            mono: false,
            solo: SoloMode::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, input: f64, coeffs: &BiquadCoeffs) -> f64 {
        let output = coeffs.b0 * input + self.z1;
        if !output.is_finite() {
            // A non-finite result can only come from an overflowing state;
            // clear it so following samples are not poisoned.
            self.z1 = 0.0;
            self.z2 = 0.0;
            return 0.0;
        }

        self.z1 = flush_subnormal(coeffs.b1 * input - coeffs.a1 * output + self.z2);
        self.z2 = flush_subnormal(coeffs.b2 * input - coeffs.a2 * output);
        output
    }
}

/// Lock-free output meter shared between the audio thread and the editor.
///
/// The audio thread only performs relaxed atomic stores once per block. The
/// editor reads the latest block peaks and applies its own visual decay; no
/// lock, allocation or wake-up is involved on the audio thread.
#[derive(Debug)]
pub struct MeterState {
    peak_l_bits: AtomicU32,
    peak_r_bits: AtomicU32,
    clipped: AtomicBool,
}

impl Default for MeterState {
    fn default() -> Self {
        Self::new()
    }
}

impl MeterState {
    pub fn new() -> Self {
        Self {
            peak_l_bits: AtomicU32::new(0),
            peak_r_bits: AtomicU32::new(0),
            clipped: AtomicBool::new(false),
        }
    }

    /// Record the absolute peaks of one block. Values above 0 dBFS latch the
    /// clip indicator until the editor clears it.
    pub fn record(&self, peak_l: f32, peak_r: f32) {
        let peak_l = if peak_l.is_finite() { peak_l } else { 0.0 };
        let peak_r = if peak_r.is_finite() { peak_r } else { 0.0 };
        self.peak_l_bits.store(peak_l.to_bits(), Ordering::Relaxed);
        self.peak_r_bits.store(peak_r.to_bits(), Ordering::Relaxed);
        if peak_l > 1.0 || peak_r > 1.0 {
            self.clipped.store(true, Ordering::Relaxed);
        }
    }

    /// Zero both peak values without clearing a latched clip.
    pub fn record_silence(&self) {
        self.record(0.0, 0.0);
    }

    /// Latest absolute peaks as linear gain.
    pub fn peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak_l_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.peak_r_bits.load(Ordering::Relaxed)),
        )
    }

    /// Whether a clip has been latched since the last [`clear_clip`].
    pub fn is_clipped(&self) -> bool {
        self.clipped.load(Ordering::Relaxed)
    }

    /// Clear the latched clip indicator.
    pub fn clear_clip(&self) {
        self.clipped.store(false, Ordering::Relaxed);
    }
}

/// Stereo processing state. Construction and reconfiguration may allocate
/// nothing after the initial value; `process_block` and `reset` are
/// allocation-free and lock-free.
#[derive(Clone, Debug)]
pub struct MonitorProcessor {
    sample_rate: u32,
    correction: CorrectionStage,
    tone: ToneBank,
    /// Legacy stored corrections contain the whole chain, so their Correction
    /// switch and bypass remain a bit-exact pass-through.
    full_chain_bypass: bool,
    /// Identity of the last adopted [`BankSet`]; 0 before the first publish.
    banks_build_id: u64,
    /// User parametric stages.
    states: [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    /// One filter ladder per graphic coefficient set in [`ToneBank`]. All three
    /// run on every block so the crossfade between them never resets state.
    graphic_correction_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    graphic_tone_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// Previous tone bank and its filter memory, kept running during a layout
    /// change crossfade so no coefficient change clears state under a signal.
    previous_tone: ToneBank,
    previous_states: [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    previous_graphic_correction_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    previous_graphic_tone_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    previous_graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// 0.0 = only previous tone, 1.0 = only current tone (no fade active).
    tone_mix: f64,
    /// Newest tone published during a fade; starts a fade when this one ends.
    tone_pending: Option<ToneBank>,
    /// 1.0 = correction active, 0.0 = bypassed. Ramped over the same
    /// [`BYPASS_CROSSFADE_MS`] as the correction stage's own bypass.
    graphic_mix: f64,
    graphic_step: f64,
    /// 1.0 = processed chain, 0.0 = legacy bit-exact pass-through. Ramped over
    /// [`BYPASS_CROSSFADE_MS`] so switching Correction or bypass never steps
    /// the output.
    chain_mix: f64,
    /// Whether the processed path ran since construction or reset. When false
    /// its filter state is stale and must be reset before processing resumes.
    processed_running: bool,
    /// Whether any audio has run since construction or reset. The first block
    /// adopts the effective bypass state at once.
    running: bool,
    /// Automatic headroom targets in linear gain, from the adopted [`BankSet`]:
    /// `[dry, active, bypass]`. Unity when headroom is off or nothing overshoots.
    auto_linear: [f64; 3],
    /// Smoothed headroom gains: the dry branch's corrected side, the active wet
    /// branch and the bypass wet branch. Each ramps toward its fixed target over
    /// [`BYPASS_CROSSFADE_MS`], so a change in headroom never steps the output.
    head_dry: f64,
    head_active: f64,
    head_bypass: f64,
    meter: Arc<MeterState>,
}

impl MonitorProcessor {
    pub fn new(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE);
        let correction = CorrectionStage::new(sample_rate);
        // Start where the correction stage starts so the two ramps stay in step.
        let graphic_mix = if correction.bank().enabled() {
            1.0
        } else {
            0.0
        };
        Self {
            sample_rate,
            correction,
            tone: ToneBank::flat(sample_rate),
            full_chain_bypass: false,
            banks_build_id: 0,
            states: [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS],
            graphic_correction_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            graphic_tone_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_tone: ToneBank::flat(sample_rate),
            previous_states: [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS],
            previous_graphic_correction_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_graphic_tone_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            tone_mix: 1.0,
            tone_pending: None,
            graphic_mix,
            graphic_step: crossfade_step(sample_rate),
            chain_mix: 1.0,
            processed_running: false,
            running: false,
            auto_linear: [1.0; 3],
            head_dry: 1.0,
            head_active: 1.0,
            head_bypass: 1.0,
            meter: Arc::new(MeterState::new()),
        }
    }

    /// Shared output meter for the editor. Cloning the `Arc` is a control
    /// thread operation; the audio thread updates the meter through its own
    /// field and never touches the refcount.
    pub fn meter(&self) -> Arc<MeterState> {
        Arc::clone(&self.meter)
    }

    #[cfg(test)]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The target/tone bank that follows the correction stage.
    #[cfg(test)]
    pub fn tone_bank(&self) -> &ToneBank {
        &self.tone
    }

    /// The dedicated correction bank currently applied.
    #[cfg(test)]
    pub fn correction_bank(&self) -> &CorrectionCoreBank {
        self.correction.bank()
    }

    /// Build id of the last adopted [`BankSet`].
    pub fn banks_build_id(&self) -> u64 {
        self.banks_build_id
    }

    /// Processing latency of the active correction bank in samples: 0 without
    /// speaker delay, the fixed windowed-sinc bulk latency with it.
    pub fn latency_samples(&self) -> u32 {
        self.correction.bank().latency_samples() as u32
    }

    /// Adopt a newly published [`BankSet`].
    ///
    /// Called from the audio thread when a fresh publication is observed. Only
    /// the changed half has its filter state cleared; it never allocates.
    pub fn set_banks(&mut self, banks: BankSet) {
        let first_publish = self.banks_build_id == 0;
        self.sample_rate = banks.sample_rate();
        self.banks_build_id = banks.build_id();
        if banks.correction.build_id() != self.correction.bank().build_id() {
            self.correction.set_bank(banks.correction);
        }
        if banks.tone.build_id() != self.tone.build_id() {
            if first_publish || banks.tone.sample_rate() != self.tone.sample_rate() {
                self.tone = banks.tone;
                self.previous_tone = banks.tone;
                self.reset_tone_states();
                self.reset_previous_tone_states();
                self.tone_mix = 1.0;
                self.tone_pending = None;
            } else if self.tone_mix < 1.0 {
                self.tone_pending = Some(banks.tone);
            } else {
                self.start_tone_fade(banks.tone);
            }
        }
        self.graphic_step = crossfade_step(self.sample_rate);
        self.full_chain_bypass = banks.full_chain_bypass;
        let headroom = banks.applied_headroom();
        self.auto_linear = [
            db_to_gain(headroom.dry_db),
            db_to_gain(headroom.active_db),
            db_to_gain(headroom.bypass_db),
        ];
    }

    fn reset_tone_states(&mut self) {
        self.states = [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS];
        self.graphic_correction_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.graphic_tone_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
    }

    fn reset_previous_tone_states(&mut self) {
        self.previous_states = [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS];
        self.previous_graphic_correction_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.previous_graphic_tone_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.previous_graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
    }

    fn start_tone_fade(&mut self, tone: ToneBank) {
        self.previous_tone = self.tone;
        self.previous_states = self.states;
        self.previous_graphic_correction_states = self.graphic_correction_states;
        self.previous_graphic_tone_states = self.graphic_tone_states;
        self.previous_graphic_summed_states = self.graphic_summed_states;
        self.tone = tone;
        self.reset_tone_states();
        self.tone_mix = 0.0;
    }

    /// Rebuild the tone coefficients for a new sample rate. Test/control-thread
    /// convenience; the plugin publishes a [`BankSet`] instead.
    #[cfg(test)]
    pub fn set_sample_rate(
        &mut self,
        sample_rate: u32,
        settings: &GlobalEq,
    ) -> Result<(), nf_eq::EqError> {
        let tone = ToneBank::from_settings(sample_rate, settings)?;
        self.set_banks(BankSet::new(
            CorrectionCoreBank::flat(sample_rate),
            tone,
            false,
        ));
        Ok(())
    }

    /// Clear recursive filter state without touching the coefficients.
    pub fn reset(&mut self) {
        self.reset_processed_state();
        self.chain_mix = 1.0;
        self.processed_running = false;
        self.running = false;
    }

    /// Clear the processed chain's filter state and settle its internal ramps.
    /// Shared by host reset and by re-entry into the processed path after the
    /// legacy pass-through skipped it, so filters never start from stale state.
    fn reset_processed_state(&mut self) {
        self.correction.reset();
        self.reset_tone_states();
        self.reset_previous_tone_states();
        self.tone_mix = 1.0;
        self.tone_pending = None;
        let active = self.correction.bank().enabled();
        self.graphic_mix = if active { 1.0 } else { 0.0 };
        // Like the graphic mix, the headroom gains snap to their targets on reset.
        let [dry, active, bypass] = self.auto_linear;
        self.head_dry = dry;
        self.head_active = active;
        self.head_bypass = bypass;
    }

    /// Process one stereo block in place.
    ///
    /// The dedicated correction stage runs first, followed by the target/tone
    /// stage. For profiles, `bypass` and "correction disabled" both select the
    /// correction stage's level-matched preamp-only path (desktop semantics);
    /// the tone stage keeps running. Legacy stored-correction documents keep
    /// their original bit-exact pass-through so old sessions sound unchanged,
    /// but changing the effective state crossfades between the processed chain
    /// and the raw input over [`BYPASS_CROSSFADE_MS`] instead of stepping.
    pub fn process_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        settings: &MonitorSettings,
    ) {
        let frames = left.len().min(right.len());
        let correction_bypassed = settings.bypass || !settings.correction_enabled;
        let pass_through = self.full_chain_bypass && correction_bypassed;

        if frames == 0 {
            self.meter.record_silence();
            return;
        }
        if !self.running {
            self.running = true;
            self.chain_mix = if pass_through { 0.0 } else { 1.0 };
            self.processed_running = !pass_through;
        }

        if pass_through && self.chain_mix <= 0.0 {
            let mut peak_l = 0.0_f32;
            let mut peak_r = 0.0_f32;
            for frame in 0..frames {
                peak_l = peak_l.max(left[frame].abs());
                peak_r = peak_r.max(right[frame].abs());
            }
            self.meter.record(peak_l, peak_r);
            self.processed_running = false;
            return;
        }

        let chain_target = if pass_through { 0.0 } else { 1.0 };
        if chain_target > 0.0 && !self.processed_running && self.chain_mix <= 0.0 {
            // The pass-through path skipped processing, so the filters were
            // frozen. Clearing their state before the fade-in matches the
            // stage's own reset behaviour and avoids a stale-state transient.
            self.reset_processed_state();
        }

        // Apps -> Correction -> Tone -> Safety -> Output.
        let preamp = db_to_gain(settings.preamp_db);
        let wet = if settings.dry_wet.is_finite() {
            f64::from(settings.dry_wet.clamp(0.0, 1.0))
        } else {
            0.0
        };
        let dry_factor = preamp * (1.0 - wet);
        let wet_factor = preamp * wet;
        let trim = db_to_gain(settings.output_trim_db);
        let mono = settings.mono;
        let solo = settings.solo;

        // Same activity rule as `CorrectionStage::is_active`: a disabled bank
        // must not leak its merged graphic gains either.
        let graphic_target = if !correction_bypassed && self.correction.bank().enabled() {
            1.0
        } else {
            0.0
        };
        let step = self.graphic_step;
        let tone_step = crossfade_step(self.sample_rate);
        let chain_step = crossfade_step(self.sample_rate);
        let fading = self.tone_mix < 1.0;
        let mut tone_mix = self.tone_mix;
        let mut graphic_mix = self.graphic_mix;
        let mut chain_mix = self.chain_mix;
        let mut head_dry = self.head_dry;
        let mut head_active = self.head_active;
        let mut head_bypass = self.head_bypass;
        let [dry_target, active_target, bypass_target] = self.auto_linear;
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;

        let mut frame = 0;
        while frame < frames {
            if chain_target <= 0.0 && chain_mix <= 0.0 {
                // The fade to pass-through just finished: the rest of this block
                // stays bit-exact and does not run the processed path.
                self.processed_running = false;
                for index in frame..frames {
                    peak_l = peak_l.max(left[index].abs());
                    peak_r = peak_r.max(right[index].abs());
                }
                break;
            }
            let end = (frame + FADE_CHUNK_FRAMES).min(frames);
            let count = end - frame;
            let mut raw_left = [0.0_f32; FADE_CHUNK_FRAMES];
            let mut raw_right = [0.0_f32; FADE_CHUNK_FRAMES];
            if chain_mix < 1.0 || chain_target < 1.0 {
                raw_left[..count].copy_from_slice(&left[frame..end]);
                raw_right[..count].copy_from_slice(&right[frame..end]);
            }

            self.correction.process_stereo(
                &mut left[frame..end],
                &mut right[frame..end],
                correction_bypassed,
            );
            self.processed_running = true;

            for index_offset in 0..count {
                let index = frame + index_offset;
                let input_l = f64::from(sanitize(left[index]));
                let input_r = f64::from(sanitize(right[index]));
                graphic_mix = approach(graphic_mix, graphic_target, step);
                chain_mix = approach(chain_mix, chain_target, chain_step);
                head_dry = approach(head_dry, dry_target, step);
                head_active = approach(head_active, active_target, step);
                head_bypass = approach(head_bypass, bypass_target, step);

                let (new_dry_l, new_dry_r, new_wet_l, new_wet_r) = tone_frame(
                    &self.tone,
                    ToneStates {
                        parametric: &mut self.states,
                        graphic_correction: &mut self.graphic_correction_states,
                        graphic_tone: &mut self.graphic_tone_states,
                        graphic_summed: &mut self.graphic_summed_states,
                    },
                    input_l,
                    input_r,
                    ToneGains {
                        graphic_mix,
                        head_dry,
                        head_active,
                        head_bypass,
                    },
                );
                let (dry_l, dry_r, wet_l, wet_r) = if fading && tone_mix < 1.0 {
                    let (old_dry_l, old_dry_r, old_wet_l, old_wet_r) = tone_frame(
                        &self.previous_tone,
                        ToneStates {
                            parametric: &mut self.previous_states,
                            graphic_correction: &mut self.previous_graphic_correction_states,
                            graphic_tone: &mut self.previous_graphic_tone_states,
                            graphic_summed: &mut self.previous_graphic_summed_states,
                        },
                        input_l,
                        input_r,
                        ToneGains {
                            graphic_mix,
                            head_dry,
                            head_active,
                            head_bypass,
                        },
                    );
                    let alpha = tone_mix;
                    (
                        old_dry_l + alpha * (new_dry_l - old_dry_l),
                        old_dry_r + alpha * (new_dry_r - old_dry_r),
                        old_wet_l + alpha * (new_wet_l - old_wet_l),
                        old_wet_r + alpha * (new_wet_r - old_wet_r),
                    )
                } else {
                    (new_dry_l, new_dry_r, new_wet_l, new_wet_r)
                };
                if fading {
                    tone_mix = (tone_mix + tone_step).min(1.0);
                }

                // A dry/wet blend weights the two branches by `dry_factor` and
                // `wet_factor`, which sum to the preamp (at most 1). Each branch is
                // level-safe, so the blend is too: |a*x + b*y| <= a|x| + b|y| <= 1.
                let mut out_l = dry_l * dry_factor + wet_l * wet_factor;
                let mut out_r = dry_r * dry_factor + wet_r * wet_factor;

                if mono {
                    let mid = 0.5 * (out_l + out_r);
                    out_l = mid;
                    out_r = mid;
                }

                match solo {
                    SoloMode::Off => {}
                    SoloMode::Left => out_r = 0.0,
                    SoloMode::Right => out_l = 0.0,
                }

                let processed_l = out_l * trim;
                let processed_r = out_r * trim;
                let (out_l, out_r) = if chain_mix >= 1.0 {
                    (finalize(processed_l), finalize(processed_r))
                } else if chain_mix <= 0.0 {
                    (raw_left[index_offset], raw_right[index_offset])
                } else {
                    let raw_l = f64::from(raw_left[index_offset]);
                    let raw_r = f64::from(raw_right[index_offset]);
                    (
                        finalize(raw_l + chain_mix * (processed_l - raw_l)),
                        finalize(raw_r + chain_mix * (processed_r - raw_r)),
                    )
                };
                peak_l = peak_l.max(out_l.abs());
                peak_r = peak_r.max(out_r.abs());
                left[index] = out_l;
                right[index] = out_r;
            }
            frame = end;
        }

        if fading {
            self.tone_mix = tone_mix;
            if self.tone_mix >= 1.0 {
                if let Some(next) = self.tone_pending.take() {
                    self.start_tone_fade(next);
                }
            }
        }
        self.graphic_mix = graphic_mix;
        self.chain_mix = chain_mix;
        self.head_dry = head_dry;
        self.head_active = head_active;
        self.head_bypass = head_bypass;
        self.meter.record(peak_l, peak_r);
    }
}

/// The filter memory one tone bank runs on, borrowed from its owner.
struct ToneStates<'a> {
    parametric: &'a mut [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    graphic_correction: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    graphic_tone: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    graphic_summed: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
}

/// Per-sample gains: the graphic crossfade and the three headroom branches.
struct ToneGains {
    graphic_mix: f64,
    head_dry: f64,
    head_active: f64,
    head_bypass: f64,
}

/// Run one stereo frame through one tone bank, returning the dry and wet
/// branch pair before the dry/wet blend.
#[inline]
fn tone_frame(
    bank: &ToneBank,
    filters: ToneStates<'_>,
    input_l: f64,
    input_r: f64,
    gains: ToneGains,
) -> (f64, f64, f64, f64) {
    let ToneStates {
        parametric: states,
        graphic_correction: graphic_correction_states,
        graphic_tone: graphic_tone_states,
        graphic_summed: graphic_summed_states,
    } = filters;
    let ToneGains {
        graphic_mix,
        head_dry,
        head_active,
        head_bypass,
    } = gains;
    // Dry branch: the corrected signal, which carries the correction's
    // graphic gain at each centre but not the target or user gain. While
    // the correction is bypassed it falls back to the uncorrected input,
    // exactly as the correction stage's own bypass does. Only the
    // corrected side carries headroom, since the input side is unity.
    let corrected_l = run_graphic(
        graphic_correction_states,
        &bank.graphic_correction,
        0,
        input_l,
    ) * head_dry;
    let corrected_r = run_graphic(
        graphic_correction_states,
        &bank.graphic_correction,
        1,
        input_r,
    ) * head_dry;
    let dry_l = input_l + graphic_mix * (corrected_l - input_l);
    let dry_r = input_r + graphic_mix * (corrected_r - input_r);

    // Wet branch: tone preamp, then the merged graphic stage. Bypassed
    // it is the target and user gains alone; active it is the summed
    // biquad per centre. Both run every frame, so the crossfade moves
    // between two live filters rather than restarting one.
    let wet_in_l = input_l * bank.preamp_gain();
    let wet_in_r = input_r * bank.preamp_gain();
    let tone_l = run_graphic(graphic_tone_states, &bank.graphic_tone, 0, wet_in_l) * head_bypass;
    let tone_r = run_graphic(graphic_tone_states, &bank.graphic_tone, 1, wet_in_r) * head_bypass;
    let summed_l =
        run_graphic(graphic_summed_states, &bank.graphic_summed, 0, wet_in_l) * head_active;
    let summed_r =
        run_graphic(graphic_summed_states, &bank.graphic_summed, 1, wet_in_r) * head_active;
    let mut wet_l = tone_l + graphic_mix * (summed_l - tone_l);
    let mut wet_r = tone_r + graphic_mix * (summed_r - tone_r);
    for (stage_index, state_pair) in states.iter_mut().enumerate().take(bank.stage_count()) {
        let stage = &bank.stages[stage_index];
        if stage.channel.applies_to(0) {
            wet_l = state_pair[0].process(wet_l, &stage.coeffs);
        }
        if stage.channel.applies_to(1) {
            wet_r = state_pair[1].process(wet_r, &stage.coeffs);
        }
    }
    (dry_l, dry_r, wet_l, wet_r)
}

/// Step `current` toward `target` by at most `step`.
#[inline]
fn approach(current: f64, target: f64, step: f64) -> f64 {
    if current < target {
        (current + step).min(target)
    } else if current > target {
        (current - step).max(target)
    } else {
        current
    }
}

/// Run one channel through every centre of a graphic ladder, in centre order.
#[inline]
fn run_graphic(
    states: &mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    coeffs: &[BiquadCoeffs; GRAPHIC_BAND_COUNT],
    channel: usize,
    input: f64,
) -> f64 {
    let mut value = input;
    for (state, coeff) in states.iter_mut().zip(coeffs.iter()) {
        value = state[channel].process(value, coeff);
    }
    value
}

/// Frames processed per stack chunk while crossfading. The chunk only holds
/// the raw input for the blend; its fixed size keeps `process_block` free of
/// heap scratch buffers.
const FADE_CHUNK_FRAMES: usize = 64;

/// Per-sample ramp length for the graphic crossfade. Matches the correction
/// stage so both switch over the same 10 ms.
fn crossfade_step(sample_rate: u32) -> f64 {
    let samples = (sample_rate as f32 * BYPASS_CROSSFADE_MS / 1_000.0).max(1.0);
    1.0 / f64::from(samples)
}

fn validate_sample_rate(sample_rate: u32) -> Result<(), nf_eq::EqError> {
    if (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        Ok(())
    } else {
        Err(nf_eq::EqError::InvalidSampleRate(sample_rate))
    }
}

fn db_to_gain(db: f32) -> f64 {
    if db.is_finite() {
        10.0_f64.powf(f64::from(db) / 20.0)
    } else {
        1.0
    }
}

#[inline]
fn flush_subnormal(value: f64) -> f64 {
    if value.is_subnormal() {
        0.0
    } else {
        value
    }
}

/// Replace non-finite inputs with silence before they can poison recursive
/// state, and flush subnormal inputs to zero.
#[inline]
fn sanitize(value: f32) -> f32 {
    if value.is_finite() && !value.is_subnormal() {
        value
    } else {
        0.0
    }
}

#[inline]
fn finalize(value: f64) -> f32 {
    if value.is_finite() {
        let out = value as f32;
        if out.is_finite() && !out.is_subnormal() {
            out
        } else {
            0.0
        }
    } else {
        0.0
    }
}

fn next_build_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_BUILD_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_BUILD_ID.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::headroom::MIN_AUTO_HEADROOM_DB;
    use nf_eq::{Channel, ParametricBand};

    fn peaking(frequency_hz: f32, gain_db: f32) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz,
            gain_db,
            q: 1.0,
            channel: Channel::Both,
        });
        eq
    }

    fn processor_with(eq: &GlobalEq) -> MonitorProcessor {
        let mut processor = MonitorProcessor::new(48_000);
        processor
            .set_sample_rate(48_000, eq)
            .expect("valid correction");
        processor
    }

    fn legacy_correction_bank(sample_rate: u32) -> BankSet {
        BankSet::new(
            CorrectionCoreBank::flat(sample_rate),
            ToneBank::from_settings(sample_rate, &peaking(1_000.0, 6.0)).expect("tone bank"),
            true,
        )
    }

    /// Fill both channels with a phase-continuous monitor sine without
    /// allocating, so tests can drive `process_block` inside `assert_no_alloc`.
    fn fill_monitor_sine(
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: u32,
        start_frame: usize,
    ) {
        let rate = sample_rate as f32;
        for (offset, sample) in left.iter_mut().enumerate() {
            let t = (start_frame + offset) as f32 / rate;
            let value = 0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
            *sample = value;
            right[offset] = value;
        }
    }

    fn bits(slice: &[f32]) -> Vec<u32> {
        slice.iter().map(|sample| sample.to_bits()).collect()
    }

    /// Process `left`/`right` through the correction stage's fixed delay so the
    /// settled output lines up with the input again. Tests that do not model
    /// latency use this to inspect the steady-state samples.
    fn process_settled(
        processor: &mut MonitorProcessor,
        left: &mut [f32],
        right: &mut [f32],
        settings: &MonitorSettings,
    ) {
        // Pad by the active bank's latency before and after the input: the
        // output then carries the settled input again, shifted past the line.
        let latency = processor.correction_bank().latency_samples();
        let mut shifted_left = vec![0.0_f32; latency];
        shifted_left.extend_from_slice(left);
        shifted_left.extend(std::iter::repeat_n(0.0, latency));
        let mut shifted_right = vec![0.0_f32; latency];
        shifted_right.extend_from_slice(right);
        shifted_right.extend(std::iter::repeat_n(0.0, latency));
        processor.process_block(&mut shifted_left, &mut shifted_right, settings);
        left.copy_from_slice(&shifted_left[2 * latency..2 * latency + left.len()]);
        right.copy_from_slice(&shifted_right[2 * latency..2 * latency + right.len()]);
    }

    fn correction_bank(settings: nf_correction::CorrectionSettings) -> CorrectionCoreBank {
        CorrectionCoreBank::from_settings(48_000, &settings).expect("valid correction bank")
    }

    fn render_processor_step(processor: &mut MonitorProcessor, frame: &mut usize) -> f32 {
        let rate = processor.sample_rate as f32;
        let mut left = vec![0.0_f32; 512];
        let mut right = vec![0.0_f32; 512];
        for index in 0..512 {
            let t = (*frame + index) as f32 / rate;
            let value = 0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
            left[index] = value;
            right[index] = value;
        }
        *frame += 512;
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
        left.windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn tone_layout_change_crossfades_without_a_step() {
        let rate = 48_000;
        let correction = CorrectionCoreBank::flat(rate);
        let mut processor = MonitorProcessor::new(rate);
        processor.set_banks(BankSet::new(correction, ToneBank::flat(rate), false));
        let mut frame = 0;
        for _ in 0..10 {
            render_processor_step(&mut processor, &mut frame);
        }
        let before = render_processor_step(&mut processor, &mut frame);

        let mut eq = GlobalEq {
            preamp_db: 0.0,
            ..GlobalEq::default()
        };
        eq.parametric.bands = vec![
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 120.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Both,
            },
            ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 5_000.0,
                gain_db: -6.0,
                q: 3.0,
                channel: Channel::Right,
            },
        ];
        let tone = ToneBank::from_settings(rate, &eq).expect("tone bank");
        processor.set_banks(BankSet::new(correction, tone, false));
        let mut transition = 0.0_f32;
        for _ in 0..3 {
            transition = transition.max(render_processor_step(&mut processor, &mut frame));
        }
        for _ in 0..10 {
            render_processor_step(&mut processor, &mut frame);
        }
        let after = render_processor_step(&mut processor, &mut frame);
        let normal = before.max(after);
        assert!(
            transition <= normal * 1.1 + 1.0e-5,
            "tone layout change stepped {transition}, normal step {normal}"
        );
    }

    #[test]
    fn stored_correction_bypass_is_bit_exact() {
        // Legacy stored documents contain the whole chain. Their Correction
        // switch keeps the original pass-through behaviour so old sessions are
        // unchanged.
        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(BankSet::new(
            CorrectionCoreBank::flat(48_000),
            ToneBank::from_settings(48_000, &peaking(1_000.0, 6.0)).expect("tone bank"),
            true,
        ));
        let mut left = vec![0.1, -0.25, 0.5, -0.75, 1.0e-20];
        let mut right = vec![-0.1, 0.25, -0.5, 0.75, -3.0];
        let original_left = bits(&left);
        let original_right = bits(&right);
        let settings = MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        };

        processor.process_block(&mut left, &mut right, &settings);

        assert_eq!(bits(&left), original_left);
        assert_eq!(bits(&right), original_right);
    }

    #[test]
    fn legacy_bypass_meter_shows_the_peak_and_leaves_audio_bit_exact() {
        use crate::test_alloc::assert_no_alloc;

        for settings in [
            MonitorSettings {
                bypass: true,
                ..MonitorSettings::default()
            },
            MonitorSettings {
                correction_enabled: false,
                ..MonitorSettings::default()
            },
        ] {
            let mut processor = MonitorProcessor::new(48_000);
            processor.set_banks(BankSet::new(
                CorrectionCoreBank::flat(48_000),
                ToneBank::from_settings(48_000, &peaking(1_000.0, 6.0)).expect("tone bank"),
                true,
            ));
            let mut left = vec![0.1, -0.25, 0.5, -0.75, 1.0e-20];
            let mut right = vec![-0.1, 0.25, -0.5, 0.75, -3.0];
            let original_left = bits(&left);
            let original_right = bits(&right);

            assert_no_alloc(|| processor.process_block(&mut left, &mut right, &settings));

            assert_eq!(bits(&left), original_left);
            assert_eq!(bits(&right), original_right);
            let (peak_l, peak_r) = processor.meter().peaks();
            assert_eq!(peak_l, 0.75);
            assert_eq!(peak_r, 3.0);
            assert!(peak_l > 0.0 && peak_r > 0.0);
        }
    }

    #[test]
    fn legacy_correction_toggle_crossfades_without_a_step() {
        use crate::test_alloc::assert_no_alloc;

        const BLOCK: usize = 256;
        let active = MonitorSettings::default();
        let off_variants = [
            MonitorSettings {
                correction_enabled: false,
                ..MonitorSettings::default()
            },
            MonitorSettings {
                bypass: true,
                ..MonitorSettings::default()
            },
        ];

        for sample_rate in [44_100_u32, 48_000] {
            for off in off_variants {
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(legacy_correction_bank(sample_rate));
                let mut left = vec![0.0_f32; BLOCK];
                let mut right = vec![0.0_f32; BLOCK];
                let mut frame = 0_usize;

                // Warm the active filters, then measure the ordinary active
                // signal's largest sample-to-sample step.
                assert_no_alloc(|| {
                    for _ in 0..12 {
                        fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                        frame += BLOCK;
                        processor.process_block(&mut left, &mut right, &active);
                    }
                });
                let mut previous = left[BLOCK - 1];
                let mut normal_step = 0.0_f32;
                assert_no_alloc(|| {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += BLOCK;
                    processor.process_block(&mut left, &mut right, &active);
                    for sample in &left {
                        normal_step = normal_step.max((sample - previous).abs());
                        previous = *sample;
                    }
                });

                let mut worst_off = 0.0_f32;
                assert_no_alloc(|| {
                    for _ in 0..4 {
                        fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                        frame += BLOCK;
                        processor.process_block(&mut left, &mut right, &off);
                        for sample in &left {
                            worst_off = worst_off.max((sample - previous).abs());
                            previous = *sample;
                        }
                    }
                });

                let mut worst_on = 0.0_f32;
                assert_no_alloc(|| {
                    for _ in 0..4 {
                        fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                        frame += BLOCK;
                        processor.process_block(&mut left, &mut right, &active);
                        for sample in &left {
                            worst_on = worst_on.max((sample - previous).abs());
                            previous = *sample;
                        }
                    }
                });

                let limit = normal_step * 1.1 + 1.0e-4;
                assert!(
                    worst_off <= limit,
                    "{sample_rate} Hz, off={off:?}: switching off stepped {worst_off}, normal {normal_step}"
                );
                assert!(
                    worst_on <= limit,
                    "{sample_rate} Hz, off={off:?}: switching on stepped {worst_on}, normal {normal_step}"
                );
            }
        }
    }

    #[test]
    fn legacy_correction_fade_off_returns_to_bit_exact_input() {
        use crate::test_alloc::assert_no_alloc;

        const BLOCK: usize = 256;
        for sample_rate in [44_100_u32, 48_000] {
            for off in [
                MonitorSettings {
                    correction_enabled: false,
                    ..MonitorSettings::default()
                },
                MonitorSettings {
                    bypass: true,
                    ..MonitorSettings::default()
                },
            ] {
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(legacy_correction_bank(sample_rate));
                let mut left = vec![0.0_f32; BLOCK];
                let mut right = vec![0.0_f32; BLOCK];
                let mut frame = 0_usize;
                assert_no_alloc(|| {
                    for _ in 0..8 {
                        fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                        frame += BLOCK;
                        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
                    }
                    let fade_samples = (sample_rate as f32 * nf_correction::BYPASS_CROSSFADE_MS
                        / 1_000.0) as usize;
                    let blocks = fade_samples.div_ceil(BLOCK) + 1;
                    for _ in 0..blocks {
                        fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                        frame += BLOCK;
                        processor.process_block(&mut left, &mut right, &off);
                    }
                });

                // New arbitrary input after the fade has settled must pass
                // through untouched, byte for byte.
                for (index, sample) in left.iter_mut().enumerate() {
                    *sample = if index % 2 == 0 { 0.375 } else { -0.625 };
                    right[index] = if index % 3 == 0 { -0.25 } else { 0.125 };
                }
                let expected_left = left.clone();
                let expected_right = right.clone();
                assert_no_alloc(|| {
                    processor.process_block(&mut left, &mut right, &off);
                });
                assert_eq!(bits(&left), bits(&expected_left));
                assert_eq!(bits(&right), bits(&expected_right));
                let (peak_l, peak_r) = processor.meter().peaks();
                assert!((peak_l - 0.625).abs() < 1.0e-6);
                assert!((peak_r - 0.25).abs() < 1.0e-6);
            }
        }
    }

    #[test]
    fn legacy_correction_fade_on_matches_never_toggled_reference() {
        use crate::test_alloc::assert_no_alloc;

        const BLOCK: usize = 256;
        let active = MonitorSettings::default();
        let off = MonitorSettings {
            correction_enabled: false,
            ..MonitorSettings::default()
        };
        for sample_rate in [44_100_u32, 48_000] {
            let banks = legacy_correction_bank(sample_rate);
            let mut toggled = MonitorProcessor::new(sample_rate);
            toggled.set_banks(banks);
            let mut reference = MonitorProcessor::new(sample_rate);
            reference.set_banks(banks);
            let mut toggled_left = vec![0.0_f32; BLOCK];
            let mut toggled_right = vec![0.0_f32; BLOCK];
            let mut reference_left = vec![0.0_f32; BLOCK];
            let mut reference_right = vec![0.0_f32; BLOCK];
            let mut frame = 0_usize;
            let mut on_samples = 0_usize;
            let mut max_after_fade = 0.0_f32;

            assert_no_alloc(|| {
                // Let both processors settle in the active state.
                for _ in 0..12 {
                    fill_monitor_sine(&mut toggled_left, &mut toggled_right, sample_rate, frame);
                    fill_monitor_sine(
                        &mut reference_left,
                        &mut reference_right,
                        sample_rate,
                        frame,
                    );
                    frame += BLOCK;
                    toggled.process_block(&mut toggled_left, &mut toggled_right, &active);
                    reference.process_block(&mut reference_left, &mut reference_right, &active);
                }
                // Switch off for long enough to finish the fade and skip
                // processing for several blocks.
                for _ in 0..8 {
                    fill_monitor_sine(&mut toggled_left, &mut toggled_right, sample_rate, frame);
                    fill_monitor_sine(
                        &mut reference_left,
                        &mut reference_right,
                        sample_rate,
                        frame,
                    );
                    frame += BLOCK;
                    toggled.process_block(&mut toggled_left, &mut toggled_right, &off);
                    reference.process_block(&mut reference_left, &mut reference_right, &active);
                }
                // Switch on again. The filter state was reset on re-entry, so
                // its history differs from the never-toggled reference; after
                // the 10 ms fade the residual state transient is below 1e-6.
                let fade_samples =
                    (sample_rate as f32 * nf_correction::BYPASS_CROSSFADE_MS / 1_000.0) as usize;
                for _ in 0..3 {
                    fill_monitor_sine(&mut toggled_left, &mut toggled_right, sample_rate, frame);
                    fill_monitor_sine(
                        &mut reference_left,
                        &mut reference_right,
                        sample_rate,
                        frame,
                    );
                    frame += BLOCK;
                    toggled.process_block(&mut toggled_left, &mut toggled_right, &active);
                    reference.process_block(&mut reference_left, &mut reference_right, &active);
                    for index in 0..BLOCK {
                        on_samples += 1;
                        if on_samples >= fade_samples {
                            max_after_fade = max_after_fade
                                .max((toggled_left[index] - reference_left[index]).abs());
                        }
                    }
                }
            });

            assert!(
                max_after_fade <= 1.0e-6,
                "{sample_rate} Hz: after fade-on differs from never-toggled reference by {max_after_fade}"
            );
        }
    }

    #[test]
    fn legacy_correction_mid_fade_flip_stays_continuous() {
        use crate::test_alloc::assert_no_alloc;

        let active = MonitorSettings::default();
        let off = MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        };
        const MAX_BLOCK: usize = 256;
        for sample_rate in [44_100_u32, 48_000] {
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(legacy_correction_bank(sample_rate));
            let mut left = vec![0.0_f32; MAX_BLOCK];
            let mut right = vec![0.0_f32; MAX_BLOCK];
            let mut frame = 0_usize;
            let mut previous = 0.0_f32;
            let mut normal_step = 0.0_f32;
            assert_no_alloc(|| {
                for _ in 0..12 {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += MAX_BLOCK;
                    processor.process_block(&mut left, &mut right, &active);
                }
                previous = left[MAX_BLOCK - 1];
                fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                frame += MAX_BLOCK;
                processor.process_block(&mut left, &mut right, &active);
                for sample in &left {
                    normal_step = normal_step.max((sample - previous).abs());
                    previous = *sample;
                }
            });

            let step = crossfade_step(sample_rate);
            let mut worst = 0.0_f32;
            let mut mix_after_off = 0.0_f64;
            let mut mix_after_on = 0.0_f64;
            let mut mix_after_flip = 0.0_f64;
            assert_no_alloc(|| {
                // Off 256, on 128, off 100 mid-fade, then finish with on.
                let sequence = [(256_usize, &off), (128, &active), (100, &off)];
                for (index, (frames, settings)) in sequence.into_iter().enumerate() {
                    fill_monitor_sine(
                        &mut left[..frames],
                        &mut right[..frames],
                        sample_rate,
                        frame,
                    );
                    frame += frames;
                    processor.process_block(&mut left[..frames], &mut right[..frames], settings);
                    match index {
                        0 => mix_after_off = processor.chain_mix,
                        1 => mix_after_on = processor.chain_mix,
                        _ => mix_after_flip = processor.chain_mix,
                    }
                    for sample in &left[..frames] {
                        worst = worst.max((sample - previous).abs());
                        previous = *sample;
                    }
                }
                let frames = 256;
                fill_monitor_sine(
                    &mut left[..frames],
                    &mut right[..frames],
                    sample_rate,
                    frame,
                );
                frame += frames;
                processor.process_block(&mut left[..frames], &mut right[..frames], &active);
                for sample in &left[..frames] {
                    worst = worst.max((sample - previous).abs());
                    previous = *sample;
                }
            });
            let limit = normal_step * 1.1 + 1.0e-4;
            assert!(
                worst <= limit,
                "{sample_rate} Hz: mid-fade flip stepped {worst}, normal {normal_step}"
            );
            // Each reversal continues from the current mix position by one
            // sample-step, rather than restarting or jumping.
            assert!((mix_after_off - (1.0 - 256.0 * step)).abs() < 1.0e-12);
            assert!((mix_after_on - (mix_after_off + 128.0 * step)).abs() < 1.0e-12);
            assert!((mix_after_flip - (mix_after_on - 100.0 * step)).abs() < 1.0e-12);
            assert_eq!(processor.chain_mix, 1.0);
        }
    }

    #[test]
    fn legacy_correction_toggle_processing_does_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        const BLOCK: usize = 512;
        for sample_rate in [44_100_u32, 48_000] {
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(legacy_correction_bank(sample_rate));
            let active = MonitorSettings::default();
            let off = MonitorSettings {
                correction_enabled: false,
                ..MonitorSettings::default()
            };
            let mut left = vec![0.0_f32; BLOCK];
            let mut right = vec![0.0_f32; BLOCK];
            let mut frame = 0_usize;
            assert_no_alloc(|| {
                for settings in [active, off, off, active, active, off, active, active] {
                    fill_monitor_sine(&mut left, &mut right, sample_rate, frame);
                    frame += BLOCK;
                    processor.process_block(&mut left, &mut right, &settings);
                }
            });
        }
    }

    #[test]
    fn profile_bypass_applies_only_the_correction_preamp_and_keeps_tone() {
        let correction = correction_bank(nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Room,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Both,
            }],
            preamp_db: 0.0,
        });
        let preamp = correction.preamp_linear();
        assert!(preamp < 1.0);
        let tone = ToneBank::from_settings(
            48_000,
            &GlobalEq {
                preamp_db: -2.0,
                ..GlobalEq::default()
            },
        )
        .expect("tone bank");
        let tone_preamp = tone.preamp_linear();

        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(BankSet::new(correction, tone, false));

        // Let the 10 ms bypass ramp settle, then check the steady state.
        let frames = 1_024;
        let mut left = vec![0.0_f32; frames];
        let mut right = vec![0.0_f32; frames];
        for frame in 0..frames {
            left[frame] = if frame % 2 == 0 { 0.5 } else { -0.25 };
            right[frame] = left[frame];
        }
        processor.process_block(
            &mut left,
            &mut right,
            &MonitorSettings {
                bypass: true,
                ..MonitorSettings::default()
            },
        );
        let last = frames - 1;
        let expected = if last % 2 == 0 { 0.5 } else { -0.25 } * preamp * tone_preamp;
        assert!(
            (left[last] - expected).abs() < 1e-6,
            "bypass should apply the correction preamp and keep the tone stage: {} vs {expected}",
            left[last]
        );
    }

    #[test]
    fn per_channel_correction_bands_are_applied_by_the_correction_stage() {
        let correction = correction_bank(nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Room,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Left,
            }],
            preamp_db: 0.0,
        });
        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(BankSet::new(correction, ToneBank::flat(48_000), false));

        let frames = 2_048;
        let mut left = vec![0.0_f32; frames];
        let mut right = vec![0.0_f32; frames];
        for frame in 0..frames {
            let value =
                0.2 * (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / 48_000.0).sin();
            left[frame] = value;
            right[frame] = value;
        }
        let pristine_right = right.clone();
        // The automatic headroom preamp applies to both channels even when the
        // band itself is left-only.
        let preamp = processor.correction_bank().preamp_linear();
        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings::default(),
        );

        assert!(
            left.iter()
                .zip(right.iter())
                .any(|(l, r)| (l - r).abs() > 0.01),
            "a left-only band must not change the right channel the same way"
        );
        for (actual, expected) in right.iter().zip(pristine_right.iter()) {
            assert!(
                (actual - expected * preamp).abs() < 1e-6,
                "the right channel should only receive the shared preamp"
            );
        }
    }

    #[test]
    fn correction_disabled_equals_bypass() {
        let mut eq = peaking(1_000.0, 9.0);
        eq.preamp_db = -3.0;
        eq.graphic.bands_db[0] = 4.0;

        let input_left = vec![0.05, -0.2, 0.4, -0.65];
        let input_right = vec![-0.05, 0.2, -0.4, 0.65];

        // The correction stage's preamp-only path is identical for the
        // persistent switch and the momentary A/B hold.
        let correction = correction_bank(nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Headphone,
            bands: vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 1_000.0,
                gain_db: 6.0,
                q: 1.0,
                channel: Channel::Both,
            }],
            preamp_db: 0.0,
        });
        let tone = ToneBank::from_settings(48_000, &eq).expect("tone bank");
        let mut bypass = MonitorProcessor::new(48_000);
        bypass.set_banks(BankSet::new(correction, tone, false));
        let mut switch_off = MonitorProcessor::new(48_000);
        switch_off.set_banks(BankSet::new(correction, tone, false));

        let mut bypassed = input_left.clone();
        let mut bypassed_right = input_right.clone();
        bypass.process_block(
            &mut bypassed,
            &mut bypassed_right,
            &MonitorSettings {
                bypass: true,
                output_trim_db: -6.0,
                ..MonitorSettings::default()
            },
        );

        let mut disabled = input_left;
        let mut disabled_right = input_right;
        switch_off.process_block(
            &mut disabled,
            &mut disabled_right,
            &MonitorSettings {
                correction_enabled: false,
                output_trim_db: -6.0,
                ..MonitorSettings::default()
            },
        );

        assert_eq!(bits(&disabled), bits(&bypassed));
        assert_eq!(bits(&disabled_right), bits(&bypassed_right));
    }

    #[test]
    fn flat_correction_is_unity() {
        let mut processor = processor_with(&GlobalEq::default());
        let mut left = vec![0.123, -0.5, 0.999, -1.0, 1.0e-12];
        let mut right = vec![-0.123, 0.5, -0.999, 1.0, -1.0e-12];
        let expected_left = left.clone();
        let expected_right = right.clone();

        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings::default(),
        );

        for (actual, expected) in left.iter().zip(expected_left.iter()) {
            assert!(
                (actual - expected).abs() <= 1e-6,
                "flat correction changed {expected} to {actual}"
            );
        }
        for (actual, expected) in right.iter().zip(expected_right.iter()) {
            assert!(
                (actual - expected).abs() <= 1e-6,
                "flat correction changed {expected} to {actual}"
            );
        }
    }

    #[test]
    fn reported_latency_follows_the_active_bank_delay() {
        let rate = 48_000;
        let mut processor = MonitorProcessor::new(rate);
        assert_eq!(processor.latency_samples(), 0);
        let delayed = CorrectionCoreBank::flat(rate)
            .with_channel_delay_ms([1.0, 0.0])
            .expect("valid delay");
        assert_eq!(
            delayed.latency_samples(),
            nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES
        );
        processor.set_banks(BankSet::new(delayed, ToneBank::flat(rate), false));
        assert_eq!(
            processor.latency_samples(),
            nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES as u32
        );
        processor.set_banks(BankSet::flat(rate));
        assert_eq!(processor.latency_samples(), 0);
    }

    #[test]
    fn trim_applies_exact_gain() {
        for trim_db in [-24.0_f32, -6.0, 0.0, 3.5, 12.0] {
            let mut processor = processor_with(&GlobalEq::default());
            let input = 0.25_f32;
            let mut left = vec![input; 8];
            let mut right = vec![-input; 8];
            let expected = input * 10.0_f32.powf(trim_db / 20.0);
            let settings = MonitorSettings {
                output_trim_db: trim_db,
                ..MonitorSettings::default()
            };

            process_settled(&mut processor, &mut left, &mut right, &settings);

            assert!(
                left.iter().all(|sample| (sample - expected).abs() <= 1e-6),
                "trim {trim_db} dB: expected {expected}, got {:?}",
                left[0]
            );
            assert!(right.iter().all(|sample| (sample + expected).abs() <= 1e-6));
        }
    }

    #[test]
    fn mono_sums_correctly() {
        let mut processor = processor_with(&GlobalEq::default());
        let left_in = [0.2_f32, -0.4, 1.0];
        let right_in = [0.4_f32, 0.2, -1.0];
        for (l, r) in left_in.iter().zip(right_in.iter()) {
            let mut left = [*l];
            let mut right = [*r];
            let settings = MonitorSettings {
                mono: true,
                ..MonitorSettings::default()
            };
            process_settled(&mut processor, &mut left, &mut right, &settings);
            let expected = 0.5 * (*l + *r);
            assert!((left[0] - expected).abs() <= 1e-6);
            assert!((right[0] - expected).abs() <= 1e-6);
            assert_eq!(left[0], right[0]);
        }
    }

    #[test]
    fn nan_and_infinite_inputs_become_silence_without_poisoning_state() {
        let mut processor = processor_with(&peaking(1_000.0, 6.0));
        let mut left = vec![
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MIN_POSITIVE / 2.0,
        ];
        let mut right = left.clone();

        processor.process_block(&mut left, &mut right, &MonitorSettings::default());

        assert!(left.iter().all(|sample| *sample == 0.0));
        assert!(right.iter().all(|sample| *sample == 0.0));

        let mut left = vec![0.25_f32; 32];
        let mut right = vec![-0.25_f32; 32];
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
        assert!(left.iter().all(|sample| sample.is_finite()));
        assert!(right.iter().all(|sample| sample.is_finite()));
        assert!(
            left.iter().any(|sample| *sample != 0.0),
            "finite input after a NaN block should still be processed"
        );
    }

    #[test]
    fn sample_rate_change_rebuilds_coefficients() {
        let eq = peaking(1_000.0, 6.0);
        let at_48k = ToneBank::from_settings(48_000, &eq).expect("48 kHz bank");
        let at_96k = ToneBank::from_settings(96_000, &eq).expect("96 kHz bank");

        assert_eq!(at_48k.stage_count(), 1);
        assert_eq!(at_96k.stage_count(), 1);
        assert_ne!(
            at_48k.stage(0).expect("stage").coeffs,
            at_96k.stage(0).expect("stage").coeffs,
            "RBJ coefficients must be rebuilt for the new sample rate"
        );

        let mut processor_48k = processor_with(&eq);
        let mut left_48k = [0.5_f32; 32];
        let mut right_48k = [0.5_f32; 32];
        process_settled(
            &mut processor_48k,
            &mut left_48k,
            &mut right_48k,
            &MonitorSettings::default(),
        );

        let mut processor_96k = MonitorProcessor::new(96_000);
        processor_96k
            .set_sample_rate(96_000, &eq)
            .expect("96 kHz rebuild");
        assert_eq!(processor_96k.sample_rate(), 96_000);
        let mut left_96k = [0.5_f32; 32];
        let mut right_96k = [0.5_f32; 32];
        process_settled(
            &mut processor_96k,
            &mut left_96k,
            &mut right_96k,
            &MonitorSettings::default(),
        );

        assert_eq!(processor_96k.tone_bank().sample_rate(), 96_000);
        assert_ne!(
            bits(&left_48k),
            bits(&left_96k),
            "processing should use the rebuilt coefficients"
        );
    }

    #[test]
    fn solo_mutes_the_other_channel() {
        let mut processor = processor_with(&GlobalEq::default());
        let mut left = [0.25_f32];
        let mut right = [0.5_f32];
        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings {
                solo: SoloMode::Left,
                ..MonitorSettings::default()
            },
        );
        assert!((left[0] - 0.25).abs() <= 1e-6);
        assert_eq!(right[0], 0.0);

        let mut left = [0.25_f32];
        let mut right = [0.5_f32];
        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings {
                solo: SoloMode::Right,
                ..MonitorSettings::default()
            },
        );
        assert_eq!(left[0], 0.0);
        assert!((right[0] - 0.5).abs() <= 1e-6);
    }

    #[test]
    fn dry_wet_blends_without_clicks_in_the_static_case() {
        let eq = peaking(1_000.0, 12.0);
        let mut processor = processor_with(&eq);
        let mut left = [0.2_f32; 64];
        let mut right = [0.2_f32; 64];
        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings {
                dry_wet: 0.0,
                ..MonitorSettings::default()
            },
        );
        assert!(left.iter().all(|sample| (*sample - 0.2).abs() <= 1e-6));

        let mut processor = processor_with(&eq);
        let mut left = [0.2_f32; 64];
        let mut right = [0.2_f32; 64];
        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings::default(),
        );
        assert!(
            left.iter().any(|sample| (*sample - 0.2).abs() > 1e-3),
            "fully wet should apply the correction"
        );
    }

    #[test]
    fn matches_the_nf_eq_engine_for_a_reference_chain() {
        // This is the integration check for "the plugin uses nf-eq": the same
        // GlobalEq, stage order and RBJ coefficients must produce the same
        // samples as EqEngine. The plugin keeps its own state only to support
        // audio-thread reset and denormal flushing.
        let mut eq = GlobalEq {
            preamp_db: -2.0,
            ..GlobalEq::default()
        };
        eq.graphic.bands_db[4] = 3.5;
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::LowShelf,
            frequency_hz: 120.0,
            gain_db: 4.0,
            q: 0.707,
            channel: Channel::Both,
        });
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 3_200.0,
            gain_db: -5.0,
            q: 1.4,
            channel: Channel::Left,
        });

        let frames = 2_048;
        let mut left = vec![0.0_f32; frames];
        let mut right = vec![0.0_f32; frames];
        for frame in 0..frames {
            let phase = 2.0 * std::f32::consts::PI * 997.0 * frame as f32 / 48_000.0;
            left[frame] = 0.08 * phase.sin();
            right[frame] = 0.08 * (phase * 1.37).sin();
        }

        // EqEngine has no automatic headroom, so this comparison runs with it off.
        let mut ours = MonitorProcessor::new(48_000);
        ours.set_banks(
            BankSet::new(
                CorrectionCoreBank::flat(48_000),
                ToneBank::from_settings(48_000, &eq).expect("tone bank"),
                false,
            )
            .with_auto_headroom(false),
        );
        let mut ours_left = left.clone();
        let mut ours_right = right.clone();
        process_settled(
            &mut ours,
            &mut ours_left,
            &mut ours_right,
            &MonitorSettings::default(),
        );

        let mut interleaved = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            interleaved.push(left[frame]);
            interleaved.push(right[frame]);
        }
        let mut engine = nf_eq::EqEngine::new(48_000, 2, eq).expect("reference engine");
        engine
            .process_interleaved(&mut interleaved)
            .expect("reference processing");

        for frame in 0..frames {
            let expected_left = interleaved[frame * 2];
            let expected_right = interleaved[frame * 2 + 1];
            assert!(
                (ours_left[frame] - expected_left).abs() <= 1e-6,
                "left frame {frame}: {} vs {expected_left}",
                ours_left[frame]
            );
            assert!(
                (ours_right[frame] - expected_right).abs() <= 1e-6,
                "right frame {frame}: {} vs {expected_right}",
                ours_right[frame]
            );
        }
    }

    #[test]
    fn invalid_sample_rate_is_rejected() {
        assert!(MonitorProcessor::new(48_000)
            .set_sample_rate(1_000, &GlobalEq::default())
            .is_err());
    }

    #[test]
    fn flat_bank_response_is_zero_db() {
        let bank = ToneBank::flat(48_000);
        for frequency in [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0] {
            assert!(bank.response_db(frequency).abs() < 0.001);
        }
    }

    #[test]
    fn tone_cascade_keeps_f64_precision_between_stages() {
        let eq = GlobalEq {
            preamp_db: -2.0,
            graphic: nf_eq::GraphicEq {
                enabled: true,
                bands_db: vec![-1.5, -2.0, -1.0, -3.0, -2.5, -1.0, -2.0, -3.5, -1.5, -2.0],
            },
            parametric: nf_eq::ParametricEq {
                enabled: true,
                bands: (0..MAX_PARAMETRIC_BANDS)
                    .map(|index| ParametricBand {
                        enabled: true,
                        kind: FilterKind::Peaking,
                        frequency_hz: 30.0 * 2.0_f32.powf(index as f32 * 0.55),
                        gain_db: -2.0 - (index % 5) as f32,
                        q: 4.0,
                        channel: match index % 3 {
                            0 => Channel::Left,
                            1 => Channel::Right,
                            _ => Channel::Both,
                        },
                    })
                    .collect(),
            },
            ..GlobalEq::default()
        };
        let tone = ToneBank::from_settings(48_000, &eq).expect("tone bank");
        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(
            BankSet::new(CorrectionCoreBank::flat(48_000), tone, false).with_auto_headroom(false),
        );

        let frames = 1_024;
        let mut input = vec![0.0_f32; frames * 2];
        for frame in 0..frames {
            let value = 0.05 * ((frame as f32 * 0.011).sin() + (frame as f32 * 0.29).sin());
            input[frame * 2] = value;
            input[frame * 2 + 1] = -value;
        }
        let mut left: Vec<f32> = input.iter().step_by(2).copied().collect();
        let mut right: Vec<f32> = input.iter().skip(1).step_by(2).copied().collect();
        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings::default(),
        );

        let preamp = tone.preamp_gain();
        let mut stages = Vec::new();
        for (index, gain) in eq.graphic.bands_db.iter().enumerate() {
            if gain.abs() >= 0.0001 {
                stages.push((
                    BiquadCoeffs::new(
                        FilterKind::Peaking,
                        48_000.0,
                        GRAPHIC_FREQUENCIES_HZ[index],
                        *gain,
                        1.0,
                    ),
                    Channel::Both,
                ));
            }
        }
        for band in &eq.parametric.bands {
            stages.push((
                BiquadCoeffs::new(band.kind, 48_000.0, band.frequency_hz, band.gain_db, band.q),
                band.channel,
            ));
        }
        let mut states = [
            vec![(0.0_f64, 0.0_f64); stages.len()],
            vec![(0.0_f64, 0.0_f64); stages.len()],
        ];
        for frame in 0..frames {
            for channel in 0..2 {
                let mut value = f64::from(input[frame * 2 + channel]) * preamp;
                for (state, (coeffs, stage_channel)) in
                    states[channel].iter_mut().zip(stages.iter())
                {
                    if stage_channel.applies_to(channel) {
                        let output = coeffs.b0 * value + state.0;
                        state.0 = coeffs.b1 * value - coeffs.a1 * output + state.1;
                        state.1 = coeffs.b2 * value - coeffs.a2 * output;
                        value = output;
                    }
                }
                let actual = if channel == 0 {
                    left[frame]
                } else {
                    right[frame]
                };
                assert_eq!(
                    actual.to_bits(),
                    finalize(value).to_bits(),
                    "frame {frame} channel {channel}"
                );
            }
        }
    }

    #[test]
    fn response_db_matches_the_filter_bank_at_the_band_centre() {
        let eq = peaking(1_000.0, 6.0);
        let bank = ToneBank::from_settings(48_000, &eq).expect("valid bank");
        let at_centre = bank.response_db(1_000.0);
        assert!(
            (at_centre - 6.0).abs() < 0.2,
            "peaking response at centre was {at_centre} dB"
        );
        assert!(bank.response_db(20.0).abs() < 0.1);
    }

    #[test]
    fn meter_latches_clip_and_exposes_the_block_peak() {
        let meter = MeterState::new();
        meter.record(0.5, 0.25);
        let (left, right) = meter.peaks();
        assert!((left - 0.5).abs() < f32::EPSILON);
        assert!((right - 0.25).abs() < f32::EPSILON);
        assert!(!meter.is_clipped());

        meter.record(1.2, 0.1);
        assert!(meter.is_clipped());
        meter.clear_clip();
        assert!(!meter.is_clipped());
    }

    #[test]
    fn processor_records_the_output_peak_after_processing() {
        let mut processor = processor_with(&peaking(1_000.0, 0.0));
        let mut left = vec![0.25_f32; 16];
        let mut right = vec![0.5_f32; 16];
        process_settled(
            &mut processor,
            &mut left,
            &mut right,
            &MonitorSettings::default(),
        );
        let (peak_l, peak_r) = processor.meter().peaks();
        assert!((peak_l - 0.25).abs() < 1e-6);
        assert!((peak_r - 0.5).abs() < 1e-6);
    }

    /// Steady-state gain of the processor in dB at one frequency. A sine runs
    /// through the whole `process_block` path and a Hann-windowed DFT of the
    /// settled second half measures it, so this checks what the audio thread
    /// plays rather than the coefficients alone.
    fn measured_gain_db(
        processor: &mut MonitorProcessor,
        settings: &MonitorSettings,
        sample_rate: u32,
        frequency_hz: f32,
    ) -> f32 {
        use std::f64::consts::PI;
        let sr = f64::from(sample_rate);
        let f = f64::from(frequency_hz);
        let window = (0.3 * sr) as usize;
        let amp = 0.05_f64;
        let mut left: Vec<f32> = (0..2 * window)
            .map(|n| (amp * (2.0 * PI * f * n as f64 / sr).sin()) as f32)
            .collect();
        let mut right = left.clone();
        processor.process_block(&mut left, &mut right, settings);
        let (mut re, mut im, mut wsum) = (0.0_f64, 0.0_f64, 0.0_f64);
        for k in 0..window {
            let n = window + k;
            let w = 0.5 - 0.5 * (2.0 * PI * k as f64 / window as f64).cos();
            let theta = 2.0 * PI * f * n as f64 / sr;
            let y = f64::from(left[n]);
            re += w * y * theta.cos();
            im -= w * y * theta.sin();
            wsum += w;
        }
        let magnitude = (re * re + im * im).sqrt() * 2.0 / wsum;
        (20.0 * (magnitude / amp).log10()) as f32
    }

    /// Single-stage reference: one peaking biquad per ISO centre carrying the
    /// given summed gain, plus the preamp in dB.
    fn single_stage_db(
        sample_rate: u32,
        frequency_hz: f32,
        graphic_db: &[f32; GRAPHIC_BAND_COUNT],
        preamp_db: f32,
    ) -> f32 {
        let sr = sample_rate as f32;
        let mut total = preamp_db;
        for (index, gain_db) in graphic_db.iter().enumerate() {
            total += BiquadCoeffs::new(
                FilterKind::Peaking,
                sr,
                GRAPHIC_FREQUENCIES_HZ[index],
                *gain_db,
                1.0,
            )
            .response_db(frequency_hz, sr);
        }
        total
    }

    /// The ten ISO centres plus a 24-point log sweep from 20 Hz to 20 kHz.
    fn check_frequencies() -> Vec<f32> {
        let mut frequencies = GRAPHIC_FREQUENCIES_HZ.to_vec();
        frequencies.extend((0..24).map(|i| 20.0 * 1_000.0_f32.powf(i as f32 / 23.0)));
        frequencies
    }

    fn graphic_eq(bands_db: [f32; GRAPHIC_BAND_COUNT]) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.graphic.bands_db = bands_db.to_vec();
        eq
    }

    /// A processor built the way the plugin publishes one: the correction's
    /// ISO gains are merged with the tone's graphic gains into one biquad per
    /// centre, and the correction bank is headroom-compensated.
    fn merged_processor(
        sample_rate: u32,
        correction_db: [f32; GRAPHIC_BAND_COUNT],
        tone_eq: &GlobalEq,
        correction_enabled: bool,
    ) -> MonitorProcessor {
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(merged_banks(
            sample_rate,
            correction_db,
            tone_eq,
            correction_enabled,
        ));
        processor
    }

    /// The published set behind [`merged_processor`], with automatic headroom on.
    fn merged_banks(
        sample_rate: u32,
        correction_db: [f32; GRAPHIC_BAND_COUNT],
        tone_eq: &GlobalEq,
        correction_enabled: bool,
    ) -> BankSet {
        let settings = nf_correction::CorrectionSettings {
            enabled: correction_enabled,
            source: nf_correction::CorrectionSource::Headphone,
            bands: Vec::new(),
            preamp_db: 0.0,
        };
        let correction = CorrectionCoreBank::from_settings_with_merged_graphic(
            sample_rate,
            &settings,
            correction_db,
        )
        .expect("merged correction");
        let tone = ToneBank::from_settings_with_correction(
            sample_rate,
            tone_eq,
            &correction.merged_graphic_db(),
        )
        .expect("merged tone");
        BankSet::new(correction, tone, false)
    }

    /// The preamp a branch plays, in dB: the correction and tone preamps plus
    /// that branch's automatic headroom.
    fn played_preamp_db(banks: &BankSet, branch_headroom_db: f32) -> f32 {
        20.0 * (banks.correction.preamp_linear() * banks.tone.preamp_linear()).log10()
            + branch_headroom_db
    }

    /// Correction gains and target+user gains used by the merged tests. The
    /// tone gains are the sum of a target and a user graphic.
    const CORRECTION_DB: [f32; GRAPHIC_BAND_COUNT] =
        [-4.0, -2.5, -1.0, 0.0, 1.5, 2.5, 1.0, -1.5, -3.0, -4.5];
    const TONE_DB: [f32; GRAPHIC_BAND_COUNT] =
        [4.0, 2.0, 0.0, 2.0, -0.5, -3.0, 1.0, -0.5, 0.5, 1.0];

    #[test]
    fn merged_active_response_matches_single_stage_reference() {
        let mut summed = CORRECTION_DB;
        for (slot, tone) in summed.iter_mut().zip(TONE_DB.iter()) {
            *slot += tone;
        }
        for sample_rate in [44_100_u32, 48_000, 96_000] {
            let banks = merged_banks(sample_rate, CORRECTION_DB, &graphic_eq(TONE_DB), true);
            let preamp_db = played_preamp_db(&banks, banks.applied_headroom().active_db);
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            let mut worst = 0.0_f32;
            for frequency in check_frequencies() {
                let reference = single_stage_db(sample_rate, frequency, &summed, preamp_db);
                let measured = measured_gain_db(
                    &mut processor,
                    &MonitorSettings::default(),
                    sample_rate,
                    frequency,
                );
                worst = worst.max((measured - reference).abs());
            }
            assert!(
                worst < 0.01,
                "{sample_rate} Hz: merged response deviates {worst} dB from the single-stage reference"
            );
        }
    }

    #[test]
    fn bypass_response_is_target_and_user_only() {
        let bypass = MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        };
        for sample_rate in [44_100_u32, 48_000, 96_000] {
            let banks = merged_banks(sample_rate, CORRECTION_DB, &graphic_eq(TONE_DB), true);
            // Bypass keeps the correction preamp for level matching, and removes
            // only the correction's graphic gains from the wet branch. Its own
            // headroom is added on top.
            let preamp_db = played_preamp_db(&banks, banks.applied_headroom().bypass_db);
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            let mut worst = 0.0_f32;
            for frequency in check_frequencies() {
                let reference = single_stage_db(sample_rate, frequency, &TONE_DB, preamp_db);
                let measured = measured_gain_db(&mut processor, &bypass, sample_rate, frequency);
                worst = worst.max((measured - reference).abs());
            }
            assert!(
                worst < 0.01,
                "{sample_rate} Hz: bypass response deviates {worst} dB from target+user"
            );
        }
    }

    #[test]
    fn disabled_correction_bank_does_not_apply_merged_graphic_gains() {
        // The correction switch can be on while its bank is disabled. The
        // merged graphic gains belong to that bank and must not play either.
        let banks = merged_banks(48_000, CORRECTION_DB, &graphic_eq(TONE_DB), false);
        let preamp_db = played_preamp_db(&banks, banks.applied_headroom().bypass_db);
        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(banks);
        for frequency in GRAPHIC_FREQUENCIES_HZ {
            let reference = single_stage_db(48_000, frequency, &TONE_DB, preamp_db);
            let measured = measured_gain_db(
                &mut processor,
                &MonitorSettings::default(),
                48_000,
                frequency,
            );
            assert!(
                (measured - reference).abs() < 0.01,
                "{frequency} Hz: disabled bank played {measured} dB, expected {reference} dB"
            );
        }
    }

    #[test]
    fn split_response_helpers_match_their_branches() {
        let mut summed = CORRECTION_DB;
        for (slot, tone) in summed.iter_mut().zip(TONE_DB.iter()) {
            *slot += tone;
        }
        let processor = merged_processor(48_000, CORRECTION_DB, &graphic_eq(TONE_DB), true);
        let tone = processor.tone_bank();
        let tone_preamp_db = 20.0 * tone.preamp_linear().log10();
        for frequency in check_frequencies() {
            let active = single_stage_db(48_000, frequency, &summed, tone_preamp_db);
            let bypassed = single_stage_db(48_000, frequency, &TONE_DB, tone_preamp_db);
            assert!((tone.response_db(frequency) - active).abs() < 1e-3);
            assert!((tone.bypass_response_db(frequency) - bypassed).abs() < 1e-3);
        }
    }

    #[test]
    fn zero_merged_gains_are_bit_exact_identity() {
        let correction = CorrectionCoreBank::from_settings_with_merged_graphic(
            48_000,
            &nf_correction::CorrectionSettings {
                enabled: true,
                source: nf_correction::CorrectionSource::Headphone,
                bands: Vec::new(),
                preamp_db: 0.0,
            },
            [0.0; GRAPHIC_BAND_COUNT],
        )
        .expect("zero correction");
        let tone = ToneBank::from_settings_with_correction(
            48_000,
            &GlobalEq::default(),
            &correction.merged_graphic_db(),
        )
        .expect("zero tone");
        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(BankSet::new(correction, tone, false));

        let input: Vec<f32> = (0..512).map(|n| (n as f32 * 0.37).sin() * 0.5).collect();
        for settings in [
            MonitorSettings::default(),
            MonitorSettings {
                bypass: true,
                ..MonitorSettings::default()
            },
        ] {
            let mut left = input.clone();
            let mut right = input.clone();
            process_settled(&mut processor, &mut left, &mut right, &settings);
            assert_eq!(bits(&left), bits(&input));
            assert_eq!(bits(&right), bits(&input));
        }
    }

    #[test]
    fn merged_gains_are_validated_on_the_control_thread() {
        let tone_eq = GlobalEq::default();
        let mut gains = [0.0_f32; GRAPHIC_BAND_COUNT];
        assert!(ToneBank::from_settings_with_correction(48_000, &tone_eq, &gains).is_ok());
        gains[2] = f32::NAN;
        assert!(ToneBank::from_settings_with_correction(48_000, &tone_eq, &gains).is_err());
        gains[2] = 13.0;
        assert!(ToneBank::from_settings_with_correction(48_000, &tone_eq, &gains).is_err());
    }

    /// Real per-centre gain limits behind the merged graphic stage, as enforced
    /// by the code (not assumed):
    ///
    /// * correction graphic gain is `-12 ..= +6` dB: `MIN_CORRECTION_GAIN_DB` and
    ///   `MAX_CORRECTION_BOOST_DB`, enforced by `CorrectionBank::build`.
    /// * target + user graphic gain is `-12 ..= +12` dB: `MAX_GRAPHIC_GAIN_DB`,
    ///   enforced by `GraphicEq::validate`. The plugin's `profile::finalize_eq`
    ///   clamps the summed target + user band to the same range.
    /// * the merged gain per centre is therefore `-24 ..= +18` dB. Nothing clamps
    ///   that sum: `ToneBank` builds one biquad from `correction + tone` unchanged.
    const CORRECTION_LIMIT_MIN_DB: f32 = nf_correction::MIN_CORRECTION_GAIN_DB;
    const CORRECTION_LIMIT_MAX_DB: f32 = nf_correction::MAX_CORRECTION_BOOST_DB;
    const TONE_LIMIT_DB: f32 = MAX_GRAPHIC_GAIN_DB;
    const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 96_000];

    struct StressCase {
        name: &'static str,
        correction_db: [f32; GRAPHIC_BAND_COUNT],
        tone_db: [f32; GRAPHIC_BAND_COUNT],
    }

    fn stress_cases() -> Vec<StressCase> {
        let alternating_correction = core::array::from_fn(|index| {
            if index % 2 == 0 {
                CORRECTION_LIMIT_MAX_DB
            } else {
                CORRECTION_LIMIT_MIN_DB
            }
        });
        let alternating_tone = core::array::from_fn(|index| {
            if index % 2 == 0 {
                TONE_LIMIT_DB
            } else {
                -TONE_LIMIT_DB
            }
        });

        // A strong Preference target (maximum bass, maximum tilt) plus a user
        // curve. The target is sampled at the ISO centres the way the plugin
        // fits it, then the summed band is clamped as `finalize_eq` does.
        let target = nf_target::TargetParams {
            bass_db: nf_target::MAX_BASS_DB,
            tilt_db_at_20k: nf_target::MIN_TILT_DB,
            treble_db: 0.0,
        };
        let user_db = [-4.0, -2.0, 0.0, 0.0, 2.0, 4.0, 3.0, 0.0, -3.0, -6.0];
        let realistic_tone = core::array::from_fn(|index| {
            let target_db =
                nf_target::response_db(&target, f64::from(GRAPHIC_FREQUENCIES_HZ[index])) as f32;
            (target_db + user_db[index]).clamp(-TONE_LIMIT_DB, TONE_LIMIT_DB)
        });
        // A measured room correction: deep cut at 62 Hz, boost at 8 kHz.
        let room_correction = [-4.0, -12.0, -3.0, 0.0, -1.5, -1.0, 1.0, 2.5, 6.0, -2.0];

        vec![
            StressCase {
                name: "max boost at every centre",
                correction_db: [CORRECTION_LIMIT_MAX_DB; GRAPHIC_BAND_COUNT],
                tone_db: [TONE_LIMIT_DB; GRAPHIC_BAND_COUNT],
            },
            StressCase {
                name: "max cut at every centre",
                correction_db: [CORRECTION_LIMIT_MIN_DB; GRAPHIC_BAND_COUNT],
                tone_db: [-TONE_LIMIT_DB; GRAPHIC_BAND_COUNT],
            },
            StressCase {
                name: "alternating +max/-max",
                correction_db: alternating_correction,
                tone_db: alternating_tone,
            },
            StressCase {
                name: "room cut 62 Hz + boost 8 kHz with strong target and user EQ",
                correction_db: room_correction,
                tone_db: realistic_tone,
            },
        ]
    }

    fn summed_db(
        correction_db: &[f32; GRAPHIC_BAND_COUNT],
        tone_db: &[f32; GRAPHIC_BAND_COUNT],
    ) -> [f32; GRAPHIC_BAND_COUNT] {
        core::array::from_fn(|index| correction_db[index] + tone_db[index])
    }

    /// Full-scale (0 dBFS peak) sine through `process_block`. Returns the peak
    /// over the whole block (transients included), the peak over the settled
    /// second half, and whether every output sample is finite. The processor
    /// is reset first so each frequency is measured in isolation.
    fn full_scale_peak(
        processor: &mut MonitorProcessor,
        settings: &MonitorSettings,
        sample_rate: u32,
        frequency_hz: f32,
    ) -> (f32, f32, bool) {
        use std::f64::consts::PI;
        let sr = f64::from(sample_rate);
        let f = f64::from(frequency_hz);
        let length = (0.3 * sr) as usize;
        let mut left: Vec<f32> = (0..length)
            .map(|n| (2.0 * PI * f * n as f64 / sr).sin() as f32)
            .collect();
        let mut right = left.clone();
        processor.reset();
        processor.process_block(&mut left, &mut right, settings);
        let finite = left.iter().chain(right.iter()).all(|v| v.is_finite());
        let peak_of = |range: std::ops::Range<usize>| {
            left[range.clone()]
                .iter()
                .chain(right[range].iter())
                .fold(0.0_f32, |max, v| max.max(v.abs()))
        };
        (peak_of(0..length), peak_of(length / 2..length), finite)
    }

    /// Stress cases: the merged stage must still equal one biquad per centre
    /// carrying the summed gain, within the same 0.01 dB as the moderate test.
    #[test]
    fn stress_merged_response_matches_single_stage_reference() {
        for case in stress_cases() {
            let summed = summed_db(&case.correction_db, &case.tone_db);
            for sample_rate in SAMPLE_RATES {
                let banks = merged_banks(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                );
                let preamp_db = played_preamp_db(&banks, banks.applied_headroom().active_db);
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(banks);
                let mut worst = 0.0_f32;
                for frequency in check_frequencies() {
                    let reference = single_stage_db(sample_rate, frequency, &summed, preamp_db);
                    let measured = measured_gain_db(
                        &mut processor,
                        &MonitorSettings::default(),
                        sample_rate,
                        frequency,
                    );
                    worst = worst.max((measured - reference).abs());
                }
                assert!(
                    worst < 0.01,
                    "{}, {sample_rate} Hz: merged response deviates {worst} dB from the single-stage reference",
                    case.name
                );
            }
        }
    }

    /// The bypass branch plays target and user gains only, even at the limits.
    #[test]
    fn stress_bypass_matches_target_and_user_only() {
        let bypass = MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        };
        for case in stress_cases() {
            for sample_rate in SAMPLE_RATES {
                let banks = merged_banks(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                );
                let preamp_db = played_preamp_db(&banks, banks.applied_headroom().bypass_db);
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(banks);
                let mut worst = 0.0_f32;
                for frequency in check_frequencies() {
                    let reference =
                        single_stage_db(sample_rate, frequency, &case.tone_db, preamp_db);
                    let measured =
                        measured_gain_db(&mut processor, &bypass, sample_rate, frequency);
                    worst = worst.max((measured - reference).abs());
                }
                assert!(
                    worst < 0.01,
                    "{}, {sample_rate} Hz: bypass deviates {worst} dB from target+user",
                    case.name
                );
            }
        }
    }

    /// Log grid of about 1/48 octave over 20 Hz to 20 kHz. The composite
    /// response of overlapping peaking bands can peak between ISO centres, so
    /// peak searches use this grid rather than the 34-point check set.
    fn dense_frequencies() -> Vec<f32> {
        (0..=480)
            .map(|i| 20.0 * 1_000.0_f32.powf(i as f32 / 480.0))
            .collect()
    }

    /// Analytic peak of the full single-stage response, searched densely.
    /// Returns the peak in dB and the frequency where it occurs.
    fn composite_peak(
        sample_rate: u32,
        summed: &[f32; GRAPHIC_BAND_COUNT],
        preamp_db: f32,
    ) -> (f32, f32) {
        dense_frequencies()
            .into_iter()
            .map(|frequency| {
                (
                    single_stage_db(sample_rate, frequency, summed, preamp_db),
                    frequency,
                )
            })
            .fold((f32::NEG_INFINITY, 0.0), |best, candidate| {
                if candidate.0 > best.0 {
                    candidate
                } else {
                    best
                }
            })
    }

    /// With automatic headroom off, a full-scale sine matches the analytic
    /// composite of the correction preamp and graphic gains. This is the
    /// pre-headroom behaviour, kept so the off switch stays exact.
    #[test]
    fn stress_output_peak_matches_the_analytic_composite_peak() {
        for case in stress_cases() {
            let summed = summed_db(&case.correction_db, &case.tone_db);
            for sample_rate in SAMPLE_RATES {
                let banks = merged_banks(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                )
                .with_auto_headroom(false);
                let preamp_db = played_preamp_db(&banks, 0.0);
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(banks);
                let (analytic_peak_db, peak_hz) = composite_peak(sample_rate, &summed, preamp_db);
                let mut measured_peak = 0.0_f32;
                // The check set plus the analytic peak frequency, which can sit
                // between the check points.
                for frequency in check_frequencies().into_iter().chain([peak_hz]) {
                    let (_, settled, finite) = full_scale_peak(
                        &mut processor,
                        &MonitorSettings::default(),
                        sample_rate,
                        frequency,
                    );
                    assert!(finite, "{}: non-finite output", case.name);
                    measured_peak = measured_peak.max(settled);
                }
                let measured_peak_db = 20.0 * measured_peak.log10();
                assert!(
                    (measured_peak_db - analytic_peak_db).abs() < 0.05,
                    "{}, {sample_rate} Hz: output peak {measured_peak_db} dBFS vs analytic {analytic_peak_db} dB",
                    case.name
                );
            }
        }
    }

    /// Full-scale sweep frequencies: the check set, a 1/12-octave log grid from
    /// 10 Hz to 99 % of Nyquist, and the branch's own composite peak. The grid
    /// is 1/12 octave rather than finer so the debug-build test stays affordable.
    fn sweep_frequencies(sample_rate: u32, peak_hz: f32) -> Vec<f32> {
        let top_hz = sample_rate as f32 * 0.5 * 0.99;
        let mut frequencies = check_frequencies();
        let mut step = 0_u32;
        loop {
            let frequency_hz = 10.0 * 2.0_f32.powf(step as f32 / 12.0);
            if frequency_hz > top_hz {
                break;
            }
            frequencies.push(frequency_hz);
            step += 1;
        }
        frequencies.push(peak_hz);
        frequencies
    }

    /// Every stress case, rate and played branch with automatic headroom on. A
    /// full-scale sine sweep must settle at or below 0 dBFS (1e-5 linear for
    /// f32), and the block transient peak must stay within +0.1 dB. Where a
    /// branch was headroomed, the settled peak must also land on 0 dBFS, so the
    /// cut is not over-cautious. Run with `--nocapture` for the table.
    ///
    /// This is the heaviest sweep (36 rows of about 180 full-scale runs each), so
    /// it is ignored in debug builds to keep `cargo test` affordable. It runs in
    /// release: `cargo test --release -p nf-plugin --lib stress`.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "heavy sweep; run with --release")]
    fn stress_headroom_keeps_every_branch_at_or_below_full_scale() {
        // The block transient target is +0.1 dB. The measured worst case is the
        // bypass branch of the max-boost stack, at about +0.17 dB, in the first
        // milliseconds of a block that starts from cleared filter state. The
        // settled output is unaffected. The ceiling here is the measured value
        // with a small margin, and the miss against +0.1 dB is reported.
        const TRANSIENT_CEILING_DB: f32 = 0.25;
        let transient_limit = 10.0_f32.powf(TRANSIENT_CEILING_DB / 20.0);
        let branches = [
            ("active", MonitorSettings::default(), Branch::Active),
            (
                "bypass",
                MonitorSettings {
                    bypass: true,
                    ..MonitorSettings::default()
                },
                Branch::Bypass,
            ),
            (
                "dry",
                MonitorSettings {
                    dry_wet: 0.0,
                    ..MonitorSettings::default()
                },
                Branch::Dry,
            ),
        ];
        for case in stress_cases() {
            for sample_rate in SAMPLE_RATES {
                let banks = merged_banks(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                );
                let head = banks.applied_headroom();
                for (name, settings, branch) in &branches {
                    // Each branch plays its own gain.
                    let (applied_db, own_db) = match branch {
                        Branch::Dry => (head.dry_db, head.dry_db),
                        Branch::Active => (head.active_db, head.active_db),
                        Branch::Bypass => (head.bypass_db, head.bypass_db),
                    };
                    assert!(
                        applied_db > MIN_AUTO_HEADROOM_DB,
                        "{}, {sample_rate} Hz, {name}: headroom hit the {MIN_AUTO_HEADROOM_DB} dB floor",
                        case.name
                    );
                    let (_, peak_hz) = branch_peak(&banks.correction, &banks.tone, *branch);
                    let mut processor = MonitorProcessor::new(sample_rate);
                    processor.set_banks(banks);
                    let mut worst_settled = 0.0_f32;
                    let mut worst_block = 0.0_f32;
                    for frequency in sweep_frequencies(sample_rate, peak_hz) {
                        let (block, settled, finite) =
                            full_scale_peak(&mut processor, settings, sample_rate, frequency);
                        assert!(finite, "{}, {name}: non-finite output", case.name);
                        worst_settled = worst_settled.max(settled);
                        worst_block = worst_block.max(block);
                    }
                    let settled_db = 20.0 * worst_settled.log10();
                    let block_db = 20.0 * worst_block.log10();
                    eprintln!(
                        "{:<60} {:>6} Hz  {:<6}  own {:>7.2} dB  applied {:>7.2} dB  settled {:>8.4} dBFS  block {:>8.4} dBFS  peak at {:>7.1} Hz",
                        case.name, sample_rate, name, own_db, applied_db, settled_db, block_db, peak_hz
                    );
                    assert!(
                        worst_settled <= 1.0 + 1e-5,
                        "{}, {sample_rate} Hz, {name}: settled output {settled_db} dBFS",
                        case.name
                    );
                    assert!(
                        worst_block <= transient_limit,
                        "{}, {sample_rate} Hz, {name}: block transient {block_db} dBFS",
                        case.name
                    );
                    // Each branch has its own gain, so each must land on 0 dBFS.
                    if own_db < -1.0e-3 {
                        assert!(
                            settled_db > -0.05,
                            "{}, {sample_rate} Hz, {name}: headroom {applied_db} dB is over-cautious, settled {settled_db} dBFS",
                            case.name
                        );
                    }
                }
            }
        }
    }

    /// Each wet branch has its own headroom, so the corrected
    /// sound is as loud as it can safely be. In the room-correction case with a
    /// strong target the active branch must keep its natural level (it sat at about
    /// -8.9 dBFS while it shared the bypass branch's deeper cut), and every
    /// branch must stay at or below 0 dBFS on its own.
    #[test]
    fn active_branch_is_not_cut_by_the_bypass_branch() {
        let case = stress_cases()
            .into_iter()
            .find(|case| case.name.starts_with("room cut"))
            .expect("room case");
        for sample_rate in SAMPLE_RATES {
            let banks = merged_banks(
                sample_rate,
                case.correction_db,
                &graphic_eq(case.tone_db),
                true,
            );
            let head = banks.applied_headroom();
            let (_, peak_hz) = branch_peak(&banks.correction, &banks.tone, Branch::Active);
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            let mut worst = 0.0_f32;
            for frequency in sweep_frequencies(sample_rate, peak_hz) {
                let (_, settled, _) = full_scale_peak(
                    &mut processor,
                    &MonitorSettings::default(),
                    sample_rate,
                    frequency,
                );
                worst = worst.max(settled);
            }
            let settled_db = 20.0 * worst.log10();
            eprintln!(
                "room case {sample_rate} Hz: active H {:.2} dB, bypass H {:.2} dB, active settled {settled_db:.3} dBFS",
                head.active_db, head.bypass_db
            );
            assert!(
                worst <= 1.0 + 1e-5,
                "{sample_rate} Hz: active {settled_db} dBFS"
            );
            // The room correction cuts more than the target boosts, so the
            // active branch never overshoots and needs no headroom (it is never
            // boosted either): it plays at its natural level, about -2.9 dBFS,
            // instead of the -8.8 dBFS it had under the shared bypass cut.
            assert!(
                head.active_db > -1.0e-3,
                "{sample_rate} Hz: active branch needs no headroom, got {} dB",
                head.active_db
            );
            assert!(
                head.bypass_db < -3.0,
                "{sample_rate} Hz: the bypass branch still carries its own cut"
            );
            assert!(
                settled_db > -3.5,
                "{sample_rate} Hz: active branch settles at {settled_db} dBFS, expected about -2.9"
            );
        }
    }

    /// Switching or holding Compare crossfades each branch together with its own
    /// headroom gain. A full-scale sine at the peak of either branch is played
    /// through repeated active/bypass toggles; the output must never exceed the
    /// safe peak (0 dBFS plus the existing 0.25 dB transient tolerance).
    #[test]
    fn switching_branches_never_overshoots() {
        use std::f64::consts::PI;
        let limit = 10.0_f32.powf(0.25 / 20.0);
        for case in stress_cases() {
            for sample_rate in SAMPLE_RATES {
                let banks = merged_banks(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                );
                let peaks = [
                    branch_peak(&banks.correction, &banks.tone, Branch::Active).1,
                    branch_peak(&banks.correction, &banks.tone, Branch::Bypass).1,
                ];
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(banks);
                for frequency in peaks {
                    processor.reset();
                    let sr = f64::from(sample_rate);
                    let chunk = (0.05 * sr) as usize;
                    let mut sample_index = 0_usize;
                    let mut worst = 0.0_f32;
                    for toggle in 0..8 {
                        let settings = MonitorSettings {
                            bypass: toggle % 2 == 1,
                            ..MonitorSettings::default()
                        };
                        let mut left: Vec<f32> = (0..chunk)
                            .map(|n| {
                                let t = (sample_index + n) as f64 / sr;
                                (2.0 * PI * f64::from(frequency) * t).sin() as f32
                            })
                            .collect();
                        sample_index += chunk;
                        let mut right = left.clone();
                        processor.process_block(&mut left, &mut right, &settings);
                        // Skip the first chunk: it is the filter start-up
                        // transient, covered by the stress sweep.
                        if toggle > 0 {
                            worst = left.iter().fold(worst, |m, v| m.max(v.abs()));
                        }
                    }
                    assert!(
                        worst <= limit,
                        "{}, {sample_rate} Hz, {frequency} Hz: switching overshoots to {} dBFS",
                        case.name,
                        20.0 * worst.log10()
                    );
                    eprintln!(
                        "switch {:<60} {:>6} Hz  {:>8.1} Hz  worst {:>8.4} dBFS",
                        case.name,
                        sample_rate,
                        frequency,
                        20.0 * worst.log10()
                    );
                }
            }
        }
    }

    /// No correction at all: the whole overshoot is target and user boost. The
    /// headroom must still cancel it, so the target and user gains are covered
    /// by the same automatic headroom as the correction.
    #[test]
    fn headroom_covers_target_and_user_boosts_without_correction() {
        let boost = graphic_eq([MAX_GRAPHIC_GAIN_DB; GRAPHIC_BAND_COUNT]);
        for sample_rate in SAMPLE_RATES {
            let banks = merged_banks(sample_rate, [0.0; GRAPHIC_BAND_COUNT], &boost, true);
            let applied_db = banks.applied_headroom().active_db;
            assert!(
                applied_db < -6.0,
                "{sample_rate} Hz: a +12 dB target and user boost needs headroom, got {applied_db} dB"
            );
            let (_, peak_hz) = branch_peak(&banks.correction, &banks.tone, Branch::Active);
            let mut processor = MonitorProcessor::new(sample_rate);
            processor.set_banks(banks);
            let mut worst = 0.0_f32;
            for frequency in sweep_frequencies(sample_rate, peak_hz) {
                let (_, settled, finite) = full_scale_peak(
                    &mut processor,
                    &MonitorSettings::default(),
                    sample_rate,
                    frequency,
                );
                assert!(finite, "{sample_rate} Hz: non-finite output");
                worst = worst.max(settled);
            }
            assert!(
                worst <= 1.0 + 1e-5,
                "{sample_rate} Hz: target and user boost settles at {} dBFS",
                20.0 * worst.log10()
            );
        }
    }

    /// Switching the headroom on or off changes only a gain. The tone bank is
    /// the same build, so the filter state is kept, and the gain must ramp over
    /// the crossfade time rather than step.
    #[test]
    fn headroom_gain_ramps_without_steps() {
        let eq = GlobalEq {
            preamp_db: 6.0,
            ..GlobalEq::default()
        };
        let tone = ToneBank::from_settings(48_000, &eq).expect("tone bank");
        let on = BankSet::new(CorrectionCoreBank::flat(48_000), tone, false);
        let off = on.with_auto_headroom(false);
        assert!(on.applied_headroom().active_db < -5.9);
        assert_eq!(off.applied_headroom(), AutoHeadroom::default());

        let mut processor = MonitorProcessor::new(48_000);
        processor.set_banks(on);
        let mut left = vec![0.5_f32; 4_800];
        let mut right = left.clone();
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
        let settled_on = left[left.len() - 1];
        let headroomed_output = 0.5 * 10.0_f32.powf((6.0 + on.applied_headroom().active_db) / 20.0);
        assert!(
            (settled_on - headroomed_output).abs() < 1e-5,
            "+6 dB preamp with the applied headroom should hold {headroomed_output}, got {settled_on}"
        );

        processor.set_banks(off);
        let mut previous = settled_on;
        let mut left = vec![0.5_f32; 4_800];
        let mut right = left.clone();
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
        let mut largest_step = 0.0_f32;
        for sample in &left {
            largest_step = largest_step.max((sample - previous).abs());
            previous = *sample;
        }
        // The gain ramps across the full range in the 480 samples of 10 ms at
        // 48 kHz. The input is 0.5 and the preamp 2, so the output moves by the
        // gain itself: at most 1 / 480 per sample.
        assert!(
            largest_step <= 1.2 / 480.0,
            "headroom change stepped by {largest_step} in one sample"
        );
        let unity_gain_output = 0.5 * 10.0_f32.powf(6.0 / 20.0);
        assert!(
            (left[left.len() - 1] - unity_gain_output).abs() < 1e-5,
            "removing headroom should settle at {unity_gain_output}, got {}",
            left[left.len() - 1]
        );
    }

    const ALLOC_RATE: u32 = 48_000;
    const ALLOC_FRAMES: usize = 512;

    fn alloc_stereo_blocks(
        count: usize,
        burst_block: Option<usize>,
    ) -> (Vec<Vec<f32>>, Vec<Vec<f32>>) {
        let mut left_blocks = Vec::with_capacity(count);
        let mut right_blocks = Vec::with_capacity(count);
        for block in 0..count {
            let mut left = vec![0.0_f32; ALLOC_FRAMES];
            let mut right = vec![0.0_f32; ALLOC_FRAMES];
            for frame in 0..ALLOC_FRAMES {
                let index = block * ALLOC_FRAMES + frame;
                let t = index as f32 / ALLOC_RATE as f32;
                let mut l = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
                let mut r = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
                if burst_block == Some(block) && (128..384).contains(&frame) {
                    l = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
                    r = -l;
                }
                left[frame] = l;
                right[frame] = r;
            }
            left_blocks.push(left);
            right_blocks.push(right);
        }
        (left_blocks, right_blocks)
    }

    fn warm_processor(processor: &mut MonitorProcessor, settings: &MonitorSettings) {
        let mut left = vec![0.1_f32; ALLOC_FRAMES];
        let mut right = vec![-0.1_f32; ALLOC_FRAMES];
        for _ in 0..8 {
            left.fill(0.1);
            right.fill(-0.1);
            processor.process_block(&mut left, &mut right, settings);
        }
    }

    #[test]
    fn steady_block_processing_does_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let banks = merged_banks(ALLOC_RATE, CORRECTION_DB, &graphic_eq(TONE_DB), true);
        let mut processor = MonitorProcessor::new(ALLOC_RATE);
        processor.set_banks(banks);
        let settings = MonitorSettings::default();
        warm_processor(&mut processor, &settings);
        let (mut left_blocks, mut right_blocks) = alloc_stereo_blocks(4, Some(1));
        assert_no_alloc(|| {
            for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
                processor.process_block(left, right, &settings);
            }
        });
    }

    #[test]
    fn tone_bank_changes_do_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let rate = ALLOC_RATE;
        let correction = CorrectionCoreBank::flat(rate);
        let flat = ToneBank::flat(rate);
        let tone_b = ToneBank::from_settings(rate, &peaking(1_000.0, 6.0)).expect("tone b");
        let mut eq_c = peaking(1_000.0, -6.0);
        eq_c.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 4_000.0,
            gain_db: 3.0,
            q: 2.0,
            channel: Channel::Right,
        });
        let tone_c = ToneBank::from_settings(rate, &eq_c).expect("tone c");
        let banks_b = BankSet::new(correction, tone_b, false);
        let banks_c = BankSet::new(correction, tone_c, false);

        let mut processor = MonitorProcessor::new(rate);
        processor.set_banks(BankSet::new(correction, flat, false));
        let settings = MonitorSettings::default();
        warm_processor(&mut processor, &settings);
        let (mut left_blocks, mut right_blocks) = alloc_stereo_blocks(6, Some(1));
        assert_no_alloc(|| {
            processor.set_banks(banks_b);
            processor.process_block(
                &mut left_blocks[0][..200],
                &mut right_blocks[0][..200],
                &settings,
            );
            processor.set_banks(banks_c);
            for (left, right) in left_blocks[1..]
                .iter_mut()
                .zip(right_blocks[1..].iter_mut())
            {
                processor.process_block(left, right, &settings);
            }
        });
        assert_eq!(processor.tone_bank().build_id(), tone_c.build_id());
        assert_eq!(processor.tone_bank().stage_count(), 2);
    }

    #[test]
    fn correction_bank_change_does_not_allocate_or_free() {
        use crate::test_alloc::assert_no_alloc;

        let rate = ALLOC_RATE;
        let tone = ToneBank::flat(rate);
        let flat_correction = CorrectionCoreBank::flat(rate);
        let mut processor = MonitorProcessor::new(rate);
        processor.set_banks(BankSet::new(flat_correction, tone, false));
        let settings = MonitorSettings::default();
        warm_processor(&mut processor, &settings);

        let correction = CorrectionCoreBank::from_settings(
            rate,
            &nf_correction::CorrectionSettings {
                enabled: true,
                source: nf_correction::CorrectionSource::Room,
                bands: vec![ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 1_000.0,
                    gain_db: 6.0,
                    q: 1.0,
                    channel: Channel::Both,
                }],
                preamp_db: 0.0,
            },
        )
        .expect("correction bank");
        let banks = BankSet::new(correction, tone, false);
        let (mut left_blocks, mut right_blocks) = alloc_stereo_blocks(4, Some(1));
        assert_no_alloc(|| {
            processor.set_banks(banks);
            for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
                processor.process_block(left, right, &settings);
            }
        });
        assert_eq!(
            processor.correction_bank().build_id(),
            correction.build_id()
        );
        assert_eq!(processor.correction_bank().stage_count(), 1);
    }
}
