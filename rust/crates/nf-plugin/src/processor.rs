//! Allocation-free monitor-correction processing core.
//!
//! This module deliberately has no dependency on the plugin host or on
//! `nih-plug`. The offline tests drive it directly, and the host wrapper in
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
use nf_eq::{
    BiquadCoeffs, Channel, EqError, FilterKind, GlobalEq, GRAPHIC_BAND_COUNT,
    GRAPHIC_FREQUENCIES_HZ, MAX_GRAPHIC_GAIN_DB, MAX_PARAMETRIC_BANDS,
};

/// Minimum supported sample rate, matching `nf_eq::EqEngine`.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported sample rate, matching `nf_eq::EqEngine`.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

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
    preamp_linear: f32,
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

    pub fn preamp_linear(&self) -> f32 {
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
            20.0 * self.preamp_linear.log10()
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
    /// Monotonic identity of this publish, used for one-compare adoption.
    build_id: u64,
}

impl BankSet {
    /// Bundle two already-compiled banks for publication.
    pub fn new(correction: CorrectionCoreBank, tone: ToneBank, full_chain_bypass: bool) -> Self {
        // The tone graphic stage must have been merged with exactly this
        // correction's graphic gains, or the bypass and dry paths disagree with
        // the summed path.
        debug_assert!(
            correction.merged_graphic_db() == tone.correction_graphic_db(),
            "tone bank was not merged with this correction's graphic gains"
        );
        Self {
            correction,
            tone,
            full_chain_bypass,
            build_id: next_build_id(),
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
    fn process(&mut self, input: f32, coeffs: &BiquadCoeffs) -> f32 {
        let input = f64::from(input);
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
        output as f32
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
    /// 1.0 = correction active, 0.0 = bypassed. Ramped over the same
    /// [`BYPASS_CROSSFADE_MS`] as the correction stage's own bypass.
    graphic_mix: f32,
    graphic_step: f32,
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
            graphic_mix,
            graphic_step: crossfade_step(sample_rate),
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

    /// Adopt a newly published [`BankSet`].
    ///
    /// Called from the audio thread when a fresh publication is observed. Only
    /// the changed half has its filter state cleared; it never allocates.
    pub fn set_banks(&mut self, banks: BankSet) {
        self.sample_rate = banks.sample_rate();
        self.banks_build_id = banks.build_id();
        if banks.correction.build_id() != self.correction.bank().build_id() {
            self.correction.set_bank(banks.correction);
        }
        if banks.tone.build_id() != self.tone.build_id() {
            self.tone = banks.tone;
            self.reset_tone_states();
        }
        self.graphic_step = crossfade_step(self.sample_rate);
        self.full_chain_bypass = banks.full_chain_bypass;
    }

    fn reset_tone_states(&mut self) {
        self.states = [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS];
        self.graphic_correction_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.graphic_tone_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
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
        self.correction.reset();
        self.reset_tone_states();
        self.graphic_mix = if self.correction.bank().enabled() {
            1.0
        } else {
            0.0
        };
    }

    /// Process one stereo block in place.
    ///
    /// The dedicated correction stage runs first, followed by the target/tone
    /// stage. For profiles, `bypass` and "correction disabled" both select the
    /// correction stage's level-matched preamp-only path (desktop semantics);
    /// the tone stage keeps running. Legacy stored-correction documents keep
    /// their original bit-exact pass-through so old sessions sound unchanged.
    pub fn process_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        settings: &MonitorSettings,
    ) {
        let correction_bypassed = settings.bypass || !settings.correction_enabled;
        if self.full_chain_bypass && correction_bypassed {
            self.meter.record_silence();
            return;
        }

        let frames = left.len().min(right.len());
        if frames == 0 {
            self.meter.record_silence();
            return;
        }

        // Apps -> Correction -> Tone -> Safety -> Output.
        self.correction.process_stereo(
            &mut left[..frames],
            &mut right[..frames],
            correction_bypassed,
        );

        let preamp = db_to_gain(settings.preamp_db);
        let wet = if settings.dry_wet.is_finite() {
            settings.dry_wet.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dry_factor = preamp * (1.0 - wet);
        let wet_factor = preamp * wet;
        let trim = db_to_gain(settings.output_trim_db);
        let mono = settings.mono;
        let solo = settings.solo;

        let bank = &self.tone;
        let states = &mut self.states;
        let correction_states = &mut self.graphic_correction_states;
        let tone_states = &mut self.graphic_tone_states;
        let summed_states = &mut self.graphic_summed_states;
        let bank_preamp = bank.preamp_linear();
        let stage_count = bank.stage_count();
        // Same activity rule as `CorrectionStage::is_active`: a disabled bank
        // must not leak its merged graphic gains either.
        let graphic_target = if !correction_bypassed && self.correction.bank().enabled() {
            1.0
        } else {
            0.0
        };
        let step = self.graphic_step;
        let mut graphic_mix = self.graphic_mix;
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;

        for frame in 0..frames {
            let input_l = sanitize(left[frame]);
            let input_r = sanitize(right[frame]);
            graphic_mix = approach(graphic_mix, graphic_target, step);

            // Dry branch: the corrected signal, which carries the correction's
            // graphic gain at each centre but not the target or user gain. While
            // the correction is bypassed it falls back to the uncorrected input,
            // exactly as the correction stage's own bypass does.
            let corrected_l = run_graphic(correction_states, &bank.graphic_correction, 0, input_l);
            let corrected_r = run_graphic(correction_states, &bank.graphic_correction, 1, input_r);
            let dry_l = input_l + graphic_mix * (corrected_l - input_l);
            let dry_r = input_r + graphic_mix * (corrected_r - input_r);

            // Wet branch: tone preamp, then the merged graphic stage. Bypassed
            // it is the target and user gains alone; active it is the summed
            // biquad per centre. Both run every frame, so the crossfade moves
            // between two live filters rather than restarting one.
            let wet_in_l = input_l * bank_preamp;
            let wet_in_r = input_r * bank_preamp;
            let tone_l = run_graphic(tone_states, &bank.graphic_tone, 0, wet_in_l);
            let tone_r = run_graphic(tone_states, &bank.graphic_tone, 1, wet_in_r);
            let summed_l = run_graphic(summed_states, &bank.graphic_summed, 0, wet_in_l);
            let summed_r = run_graphic(summed_states, &bank.graphic_summed, 1, wet_in_r);
            let mut wet_l = tone_l + graphic_mix * (summed_l - tone_l);
            let mut wet_r = tone_r + graphic_mix * (summed_r - tone_r);
            for (stage_index, state_pair) in states.iter_mut().enumerate().take(stage_count) {
                let stage = &bank.stages[stage_index];
                if stage.channel.applies_to(0) {
                    wet_l = state_pair[0].process(wet_l, &stage.coeffs);
                }
                if stage.channel.applies_to(1) {
                    wet_r = state_pair[1].process(wet_r, &stage.coeffs);
                }
            }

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

            let out_l = finalize(out_l * trim);
            let out_r = finalize(out_r * trim);
            peak_l = peak_l.max(out_l.abs());
            peak_r = peak_r.max(out_r.abs());
            left[frame] = out_l;
            right[frame] = out_r;
        }

        self.graphic_mix = graphic_mix;
        self.meter.record(peak_l, peak_r);
    }
}

/// Step `current` toward `target` by at most `step`.
#[inline]
fn approach(current: f32, target: f32, step: f32) -> f32 {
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
    input: f32,
) -> f32 {
    let mut value = input;
    for (state, coeff) in states.iter_mut().zip(coeffs.iter()) {
        value = state[channel].process(value, coeff);
    }
    value
}

/// Per-sample ramp length for the graphic crossfade. Matches the correction
/// stage so both switch over the same 10 ms.
fn crossfade_step(sample_rate: u32) -> f32 {
    let samples = (sample_rate as f32 * BYPASS_CROSSFADE_MS / 1_000.0).max(1.0);
    1.0 / samples
}

fn validate_sample_rate(sample_rate: u32) -> Result<(), nf_eq::EqError> {
    if (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        Ok(())
    } else {
        Err(nf_eq::EqError::InvalidSampleRate(sample_rate))
    }
}

fn db_to_gain(db: f32) -> f32 {
    if db.is_finite() {
        10.0_f32.powf(db / 20.0)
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
fn finalize(value: f32) -> f32 {
    if value.is_finite() {
        if value.is_subnormal() {
            0.0
        } else {
            value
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

    fn bits(slice: &[f32]) -> Vec<u32> {
        slice.iter().map(|sample| sample.to_bits()).collect()
    }

    fn correction_bank(settings: nf_correction::CorrectionSettings) -> CorrectionCoreBank {
        CorrectionCoreBank::from_settings(48_000, &settings).expect("valid correction bank")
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
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());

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

        processor.process_block(&mut left, &mut right, &MonitorSettings::default());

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

            processor.process_block(&mut left, &mut right, &settings);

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
            processor.process_block(&mut left, &mut right, &settings);
            let expected = 0.5 * (*l + *r);
            assert!((left[0] - expected).abs() <= 1e-6);
            assert!((right[0] - expected).abs() <= 1e-6);
            assert_eq!(left[0], right[0]);
        }
    }

    #[test]
    fn nan_and_infinite_inputs_become_silence_without_poisoning_state() {
        let mut processor = processor_with(&peaking(1_000.0, 6.0));
        let mut left = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        let mut right = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];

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
        let mut left_48k = [0.5_f32; 16];
        let mut right_48k = [0.5_f32; 16];
        processor_48k.process_block(&mut left_48k, &mut right_48k, &MonitorSettings::default());

        let mut processor_96k = MonitorProcessor::new(96_000);
        processor_96k
            .set_sample_rate(96_000, &eq)
            .expect("96 kHz rebuild");
        assert_eq!(processor_96k.sample_rate(), 96_000);
        let mut left_96k = [0.5_f32; 16];
        let mut right_96k = [0.5_f32; 16];
        processor_96k.process_block(&mut left_96k, &mut right_96k, &MonitorSettings::default());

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
        processor.process_block(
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
        processor.process_block(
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
        processor.process_block(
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
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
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

        let mut ours_left = left.clone();
        let mut ours_right = right.clone();
        processor_with(&eq).process_block(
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
        processor.process_block(&mut left, &mut right, &MonitorSettings::default());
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
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(BankSet::new(correction, tone, false));
        processor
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
            let mut processor =
                merged_processor(sample_rate, CORRECTION_DB, &graphic_eq(TONE_DB), true);
            let preamp_db = 20.0
                * (processor.correction_bank().preamp_linear()
                    * processor.tone_bank().preamp_linear())
                .log10();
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
            let mut processor =
                merged_processor(sample_rate, CORRECTION_DB, &graphic_eq(TONE_DB), true);
            // Bypass keeps the correction preamp for level matching, and removes
            // only the correction's graphic gains from the wet branch.
            let preamp_db = 20.0
                * (processor.correction_bank().preamp_linear()
                    * processor.tone_bank().preamp_linear())
                .log10();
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
        let mut processor = merged_processor(48_000, CORRECTION_DB, &graphic_eq(TONE_DB), false);
        let preamp_db = 20.0
            * (processor.correction_bank().preamp_linear() * processor.tone_bank().preamp_linear())
                .log10();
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
            processor.process_block(&mut left, &mut right, &settings);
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
        let length = (0.6 * sr) as usize;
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
                let mut processor = merged_processor(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                );
                let preamp_db = 20.0
                    * (processor.correction_bank().preamp_linear()
                        * processor.tone_bank().preamp_linear())
                    .log10();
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
                let mut processor = merged_processor(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                );
                let preamp_db = 20.0
                    * (processor.correction_bank().preamp_linear()
                        * processor.tone_bank().preamp_linear())
                    .log10();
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

    /// Output of a full-scale sine must match the analytic composite peak, and
    /// stay finite. Summed boosts of +18 dB per centre stack to a larger
    /// composite peak between centres. The correction's automatic headroom
    /// cancels only the correction graphic, so target and user boosts are not
    /// headroomed here. This test documents that behaviour.
    #[test]
    fn stress_output_peak_matches_the_analytic_composite_peak() {
        for case in stress_cases() {
            let summed = summed_db(&case.correction_db, &case.tone_db);
            for sample_rate in SAMPLE_RATES {
                let mut processor = merged_processor(
                    sample_rate,
                    case.correction_db,
                    &graphic_eq(case.tone_db),
                    true,
                );
                let preamp_db = 20.0
                    * (processor.correction_bank().preamp_linear()
                        * processor.tone_bank().preamp_linear())
                    .log10();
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

    /// With headroom on, the preamp is set to cancel the full composite peak
    /// (the tone preamp is applied before the summed stage, so it covers both
    /// boosts). A full-scale sine then stays at or below 0 dBFS, and the output
    /// is finite in every case and sample rate.
    #[test]
    fn stress_headroom_for_the_composite_peak_prevents_clipping() {
        for case in stress_cases() {
            let summed = summed_db(&case.correction_db, &case.tone_db);
            for sample_rate in SAMPLE_RATES {
                let correction = CorrectionCoreBank::from_settings_with_merged_graphic(
                    sample_rate,
                    &nf_correction::CorrectionSettings {
                        enabled: true,
                        source: nf_correction::CorrectionSource::Headphone,
                        bands: Vec::new(),
                        preamp_db: 0.0,
                    },
                    case.correction_db,
                )
                .expect("stress correction");
                let correction_preamp_db = 20.0 * correction.preamp_linear().log10();
                let (unity_peak_db, peak_hz) =
                    composite_peak(sample_rate, &summed, correction_preamp_db);
                // The preamp is clamped to the `MIN_PREAMP_DB` floor, as the
                // plugin's `finalize_eq` clamps it. Where the composite peak needs
                // more attenuation than that, the floor wins and the overshoot is
                // asserted below.
                let tone_preamp_db = (-unity_peak_db.max(0.0)).max(nf_eq::MIN_PREAMP_DB);
                let mut tone_eq = graphic_eq(case.tone_db);
                tone_eq.preamp_db = tone_preamp_db;
                let tone = ToneBank::from_settings_with_correction(
                    sample_rate,
                    &tone_eq,
                    &correction.merged_graphic_db(),
                )
                .expect("stress tone");
                let mut processor = MonitorProcessor::new(sample_rate);
                processor.set_banks(BankSet::new(correction, tone, false));

                let mut worst_peak = 0.0_f32;
                let mut worst_settled = 0.0_f32;
                for frequency in check_frequencies().into_iter().chain([peak_hz]) {
                    let (peak, settled, finite) = full_scale_peak(
                        &mut processor,
                        &MonitorSettings::default(),
                        sample_rate,
                        frequency,
                    );
                    assert!(finite, "{}: non-finite output", case.name);
                    worst_peak = worst_peak.max(peak);
                    worst_settled = worst_settled.max(settled);
                }
                let worst_db = 20.0 * worst_peak.log10();
                let settled_db = 20.0 * worst_settled.log10();
                if unity_peak_db <= -nf_eq::MIN_PREAMP_DB {
                    // The preamp can cancel the whole composite peak: no clipping.
                    // The 1e-5 allowance is f32 rounding of an exact cancellation
                    // (about 0.00001 dB), not a real overshoot.
                    assert!(
                        worst_peak <= 1.0 + 1e-5,
                        "{}, {sample_rate} Hz: output peaks at {worst_db} dBFS with headroom on",
                        case.name
                    );
                } else {
                    // The preamp floor is the real limit. The settled output must
                    // land where the clamped headroom predicts; the overshoot is
                    // documented, not hidden.
                    let predicted_db = unity_peak_db + tone_preamp_db;
                    assert!(
                        (settled_db - predicted_db).abs() < 0.05,
                        "{}, {sample_rate} Hz: clamped headroom predicts {predicted_db} dBFS, got {settled_db}",
                        case.name
                    );
                }
            }
        }
    }
}
