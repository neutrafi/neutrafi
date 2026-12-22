//! The monitor processor: block processing, crossfades and bank adoption.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Stereo processing state. Construction and reconfiguration may allocate
/// nothing after the initial value; `process_block` and `reset` are
/// allocation-free and lock-free.
#[derive(Clone, Debug)]
pub struct MonitorProcessor {
    pub(super) sample_rate: u32,
    pub(super) correction: CorrectionStage,
    /// Latency of the newest adopted correction. The stage keeps playing the
    /// one before it while an earlier change is still fading.
    latency_samples: u32,
    pub(super) eq: EqBank,
    /// Identity of the last adopted [`BankSet`]; 0 before the first publish and
    /// after a reset, so the caller adopts the published set again.
    pub(super) banks_build_id: u64,
    /// User parametric stages.
    pub(super) states: [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    /// One filter ladder per graphic coefficient set in [`EqBank`].
    pub(super) graphic_correction_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// Previous EQ bank and its filter memory, kept running during a layout
    /// change crossfade so no coefficient change clears state under a signal.
    pub(super) previous_eq: EqBank,
    pub(super) previous_states: [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    pub(super) previous_graphic_correction_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) previous_graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// 0.0 = only previous EQ, 1.0 = only current EQ (no fade active).
    pub(super) eq_mix: f64,
    /// Newest EQ published during a fade; starts a fade when this one ends.
    pub(super) eq_pending: Option<EqBank>,
    /// 1.0 = processed chain, 0.0 = the untouched input. Ramped over
    /// [`BYPASS_CROSSFADE_MS`] so switching off or bypassing never steps the
    /// output.
    pub(super) chain_mix: f64,
    /// The untouched input, delayed like the processed chain.
    pub(super) raw: RawPath,
    /// Whether any audio has run since construction or reset. The first block
    /// adopts the effective bypass state at once.
    pub(super) running: bool,
    /// Automatic headroom targets in linear gain, from the adopted [`BankSet`]:
    /// `[dry, active]`. Unity when headroom is off or nothing overshoots.
    pub(super) auto_linear: [f64; 2],
    /// Smoothed headroom gains of the dry and the wet branch. Each ramps toward
    /// its fixed target over [`BYPASS_CROSSFADE_MS`], so a change in headroom
    /// never steps the output.
    pub(super) head_dry: f64,
    pub(super) head_active: f64,
    pub(super) meter: Arc<MeterState>,
}

impl MonitorProcessor {
    pub fn new(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE);
        Self {
            sample_rate,
            correction: CorrectionStage::new(sample_rate),
            latency_samples: 0,
            eq: EqBank::flat(sample_rate),
            banks_build_id: 0,
            states: [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS],
            graphic_correction_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_eq: EqBank::flat(sample_rate),
            previous_states: [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS],
            previous_graphic_correction_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            eq_mix: 1.0,
            eq_pending: None,
            chain_mix: 1.0,
            raw: RawPath::default(),
            running: false,
            auto_linear: [1.0; 2],
            head_dry: 1.0,
            head_active: 1.0,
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

    /// The target/EQ bank that follows the correction stage.
    #[cfg(test)]
    pub fn eq_bank(&self) -> &EqBank {
        &self.eq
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

    /// Processing latency of the adopted correction in samples: 0 without
    /// speaker delay, the fixed windowed-sinc bulk latency with it.
    pub fn latency_samples(&self) -> u32 {
        self.latency_samples
    }

    /// Adopt a newly published [`BankSet`].
    ///
    /// Called from the audio thread when a fresh publication is observed. Only
    /// the changed half has its filter state cleared; it never allocates.
    pub fn set_banks(&mut self, banks: BankSet) {
        self.sample_rate = banks.sample_rate();
        self.banks_build_id = banks.build_id();
        self.latency_samples = banks.correction.latency_samples() as u32;
        if banks.correction.build_id() != self.correction.bank().build_id() {
            self.correction.set_bank(banks.correction);
        }
        if banks.eq.build_id() != self.eq.build_id() {
            if !self.running || banks.eq.sample_rate() != self.eq.sample_rate() {
                self.eq = banks.eq;
                self.previous_eq = banks.eq;
                self.reset_eq_states();
                self.reset_previous_eq_states();
                self.eq_mix = 1.0;
                self.eq_pending = None;
            } else if self.eq_mix < 1.0 {
                self.eq_pending = Some(banks.eq);
            } else {
                self.start_eq_fade(banks.eq);
            }
        }
        let headroom = banks.applied_headroom();
        self.auto_linear = [db_to_gain(headroom.dry_db), db_to_gain(headroom.active_db)];
    }

    pub(super) fn reset_eq_states(&mut self) {
        self.states = [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS];
        self.graphic_correction_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
    }

    pub(super) fn reset_previous_eq_states(&mut self) {
        self.previous_states = [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS];
        self.previous_graphic_correction_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.previous_graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
    }

    pub(super) fn start_eq_fade(&mut self, eq: EqBank) {
        self.previous_eq = self.eq;
        self.previous_states = self.states;
        self.previous_graphic_correction_states = self.graphic_correction_states;
        self.previous_graphic_summed_states = self.graphic_summed_states;
        self.eq = eq;
        self.reset_eq_states();
        // A new filter that barely differs from an old one starts from its
        // memory, so the bass does not dip while a low filter builds up again.
        let old_stages = &self.previous_eq.stages[..self.previous_eq.stage_count];
        for (state, stage) in self
            .states
            .iter_mut()
            .zip(&self.eq.stages[..self.eq.stage_count])
        {
            let candidates = old_stages
                .iter()
                .enumerate()
                .filter(|(_, old)| old.channel == stage.channel)
                .map(|(index, old)| (index, &old.coeffs));
            if let Some(index) = stage.coeffs.closest_memory(candidates) {
                *state = self.previous_states[index];
            }
        }
        for index in 0..GRAPHIC_BAND_COUNT {
            let fits = |new: &BiquadCoeffs, old| {
                new.closest_memory(std::iter::once((index, old))).is_some()
            };
            if fits(
                &self.eq.graphic_correction[index],
                &self.previous_eq.graphic_correction[index],
            ) {
                self.graphic_correction_states[index] =
                    self.previous_graphic_correction_states[index];
            }
            if fits(
                &self.eq.graphic_summed[index],
                &self.previous_eq.graphic_summed[index],
            ) {
                self.graphic_summed_states[index] = self.previous_graphic_summed_states[index];
            }
        }
        self.eq_mix = 0.0;
    }

    /// Rebuild the EQ coefficients for a new sample rate. Test/control-thread
    /// convenience; the plugin publishes a [`BankSet`] instead.
    #[cfg(test)]
    pub fn set_sample_rate(
        &mut self,
        sample_rate: u32,
        settings: &GlobalEq,
    ) -> Result<(), nf_eq::EqError> {
        let eq = EqBank::from_settings(sample_rate, settings)?;
        self.set_banks(BankSet::new(CorrectionCoreBank::flat(sample_rate), eq));
        Ok(())
    }

    /// Clear recursive filter state without touching the coefficients.
    pub fn reset(&mut self) {
        self.correction.reset();
        self.reset_eq_states();
        self.reset_previous_eq_states();
        self.eq_mix = 1.0;
        self.eq_pending = None;
        // The headroom gains snap to their targets on reset.
        [self.head_dry, self.head_active] = self.auto_linear;
        self.raw = RawPath::default();
        self.running = false;
        // A change that waited for a fade is dropped above.
        self.banks_build_id = 0;
    }

    /// Process one stereo block in place.
    ///
    /// The dedicated correction stage runs first, followed by the target/EQ
    /// stage and the level controls. With `bypass` on or Correction off the
    /// output is the input itself, delayed by the reported latency and nothing
    /// else. The chain keeps running underneath, so its filters and delay lines
    /// hold the current audio when it fades back in, and every change between
    /// the two crossfades over [`BYPASS_CROSSFADE_MS`].
    pub fn process_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        settings: &MonitorSettings,
    ) {
        let frames = left.len().min(right.len());
        if frames == 0 {
            self.meter.record_silence();
            return;
        }
        let untouched = settings.bypass || !settings.correction_enabled;
        let chain_target = if untouched { 0.0 } else { 1.0 };
        let delay_target = if self.latency_samples() > 0 { 1.0 } else { 0.0 };
        if !self.running {
            self.running = true;
            self.chain_mix = chain_target;
            self.raw.delay_mix = delay_target;
        }

        // Apps -> Correction -> EQ -> Safety -> Output.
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

        let step = crossfade_step(self.sample_rate);
        let fading = self.eq_mix < 1.0;
        let mut eq_mix = self.eq_mix;
        let mut chain_mix = self.chain_mix;
        let mut head_dry = self.head_dry;
        let mut head_active = self.head_active;
        let [dry_target, active_target] = self.auto_linear;
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;

        let mut frame = 0;
        while frame < frames {
            let end = (frame + CHUNK_FRAMES).min(frames);
            let count = end - frame;
            let mut raw_left = [0.0_f32; CHUNK_FRAMES];
            let mut raw_right = [0.0_f32; CHUNK_FRAMES];
            raw_left[..count].copy_from_slice(&left[frame..end]);
            raw_right[..count].copy_from_slice(&right[frame..end]);

            self.correction
                .process_stereo(&mut left[frame..end], &mut right[frame..end], false);

            for index_offset in 0..count {
                let index = frame + index_offset;
                let input_l = f64::from(sanitize(left[index]));
                let input_r = f64::from(sanitize(right[index]));
                chain_mix = approach(chain_mix, chain_target, step);
                head_dry = approach(head_dry, dry_target, step);
                head_active = approach(head_active, active_target, step);

                let (new_dry_l, new_dry_r, new_wet_l, new_wet_r) = eq_frame(
                    &self.eq,
                    EqStates {
                        parametric: &mut self.states,
                        graphic_correction: &mut self.graphic_correction_states,
                        graphic_summed: &mut self.graphic_summed_states,
                    },
                    input_l,
                    input_r,
                    [head_dry, head_active],
                );
                let (dry_l, dry_r, wet_l, wet_r) = if fading && eq_mix < 1.0 {
                    let (old_dry_l, old_dry_r, old_wet_l, old_wet_r) = eq_frame(
                        &self.previous_eq,
                        EqStates {
                            parametric: &mut self.previous_states,
                            graphic_correction: &mut self.previous_graphic_correction_states,
                            graphic_summed: &mut self.previous_graphic_summed_states,
                        },
                        input_l,
                        input_r,
                        [head_dry, head_active],
                    );
                    let alpha = eq_mix;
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
                    eq_mix = (eq_mix + step).min(1.0);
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

                let [raw_l, raw_r] = self.raw.next(
                    [raw_left[index_offset], raw_right[index_offset]],
                    delay_target,
                    step,
                );
                let out_l = blend(raw_l, out_l * trim, chain_mix);
                let out_r = blend(raw_r, out_r * trim, chain_mix);
                peak_l = peak_l.max(out_l.abs());
                peak_r = peak_r.max(out_r.abs());
                left[index] = out_l;
                right[index] = out_r;
            }
            frame = end;
        }

        if fading {
            self.eq_mix = eq_mix;
            if self.eq_mix >= 1.0 {
                if let Some(next) = self.eq_pending.take() {
                    self.start_eq_fade(next);
                }
            }
        }
        self.chain_mix = chain_mix;
        self.head_dry = head_dry;
        self.head_active = head_active;
        self.meter.record(peak_l, peak_r);
    }
}

/// The input exactly as it arrived, delayed by the reported latency.
///
/// The correction stage has two latencies: none, or the fixed one of its
/// speaker delay. A change between them fades like every other change.
#[derive(Clone, Debug, Default)]
pub(super) struct RawPath {
    /// The last samples of each channel, one full latency long.
    history: [[f32; FRACTIONAL_DELAY_LATENCY_SAMPLES]; 2],
    position: usize,
    /// 0.0 = the input as it comes in, 1.0 = delayed by the full latency.
    delay_mix: f64,
}

impl RawPath {
    #[inline]
    fn next(&mut self, input: [f32; 2], delay_target: f64, step: f64) -> [f32; 2] {
        self.delay_mix = approach(self.delay_mix, delay_target, step);
        let mut output = input;
        for (history, sample) in self.history.iter_mut().zip(&mut output) {
            let delayed = std::mem::replace(&mut history[self.position], *sample);
            *sample = if self.delay_mix >= 1.0 {
                delayed
            } else {
                blend(*sample, f64::from(delayed), self.delay_mix)
            };
        }
        self.position = (self.position + 1) % FRACTIONAL_DELAY_LATENCY_SAMPLES;
        output
    }
}

/// The filter memory one EQ bank runs on, borrowed from its owner.
pub(super) struct EqStates<'a> {
    pub(super) parametric: &'a mut [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    pub(super) graphic_correction: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) graphic_summed: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
}

/// Run one stereo frame through one EQ bank, returning the dry and wet
/// branch pair before the dry/wet blend. `head` holds their headroom gains.
#[inline]
pub(super) fn eq_frame(
    bank: &EqBank,
    filters: EqStates<'_>,
    input_l: f64,
    input_r: f64,
    [head_dry, head_active]: [f64; 2],
) -> (f64, f64, f64, f64) {
    let EqStates {
        parametric: states,
        graphic_correction: graphic_correction_states,
        graphic_summed: graphic_summed_states,
    } = filters;
    // Dry branch: the corrected signal, which carries the correction's
    // graphic gain at each centre but not the target or user gain.
    let dry_l = run_graphic(
        graphic_correction_states,
        &bank.graphic_correction,
        0,
        input_l,
    ) * head_dry;
    let dry_r = run_graphic(
        graphic_correction_states,
        &bank.graphic_correction,
        1,
        input_r,
    ) * head_dry;

    // Wet branch: EQ preamp, then the merged graphic stage, which is the summed
    // biquad per centre.
    let wet_in_l = input_l * bank.preamp_gain();
    let wet_in_r = input_r * bank.preamp_gain();
    let mut wet_l =
        run_graphic(graphic_summed_states, &bank.graphic_summed, 0, wet_in_l) * head_active;
    let mut wet_r =
        run_graphic(graphic_summed_states, &bank.graphic_summed, 1, wet_in_r) * head_active;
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

/// The raw sample at mix 0.0, bit for bit, the processed one at 1.0, and a
/// linear blend between them.
#[inline]
pub(super) fn blend(raw: f32, processed: f64, mix: f64) -> f32 {
    if mix <= 0.0 {
        return raw;
    }
    let raw = f64::from(raw);
    finalize(if mix >= 1.0 {
        processed
    } else {
        raw + mix * (processed - raw)
    })
}

/// Step `current` toward `target` by at most `step`.
#[inline]
pub(super) fn approach(current: f64, target: f64, step: f64) -> f64 {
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
pub(super) fn run_graphic(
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

/// Frames processed per stack chunk. The chunk holds the raw input while the
/// chain overwrites the block; its fixed size keeps `process_block` free of
/// heap scratch buffers.
pub(super) const CHUNK_FRAMES: usize = 64;

/// Per-sample step of every crossfade. Matches the correction stage, so all of
/// them take the same 10 ms.
pub(super) fn crossfade_step(sample_rate: u32) -> f64 {
    let samples = (sample_rate as f32 * BYPASS_CROSSFADE_MS / 1_000.0).max(1.0);
    1.0 / f64::from(samples)
}

pub(super) fn validate_sample_rate(sample_rate: u32) -> Result<(), nf_eq::EqError> {
    if (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        Ok(())
    } else {
        Err(nf_eq::EqError::InvalidSampleRate(sample_rate))
    }
}

pub(super) fn db_to_gain(db: f32) -> f64 {
    if db.is_finite() {
        10.0_f64.powf(f64::from(db) / 20.0)
    } else {
        1.0
    }
}

#[inline]
pub(super) fn flush_subnormal(value: f64) -> f64 {
    if value.is_subnormal() {
        0.0
    } else {
        value
    }
}

/// Replace non-finite inputs with silence before they can poison recursive
/// state, and flush subnormal inputs to zero.
#[inline]
pub(super) fn sanitize(value: f32) -> f32 {
    if value.is_finite() && !value.is_subnormal() {
        value
    } else {
        0.0
    }
}

#[inline]
pub(super) fn finalize(value: f64) -> f32 {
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

pub(super) fn next_build_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_BUILD_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_BUILD_ID.fetch_add(1, Ordering::Relaxed)
}
