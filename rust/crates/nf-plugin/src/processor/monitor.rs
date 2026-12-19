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
    pub(super) eq: EqBank,
    /// Legacy stored corrections contain the whole chain, so their Correction
    /// switch and bypass remain a bit-exact pass-through.
    pub(super) full_chain_bypass: bool,
    /// Identity of the last adopted [`BankSet`]; 0 before the first publish.
    pub(super) banks_build_id: u64,
    /// User parametric stages.
    pub(super) states: [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    /// One filter ladder per graphic coefficient set in [`EqBank`]. All three
    /// run on every block so the crossfade between them never resets state.
    pub(super) graphic_correction_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) graphic_eq_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// Previous EQ bank and its filter memory, kept running during a layout
    /// change crossfade so no coefficient change clears state under a signal.
    pub(super) previous_eq: EqBank,
    pub(super) previous_states: [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    pub(super) previous_graphic_correction_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) previous_graphic_eq_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) previous_graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// 0.0 = only previous EQ, 1.0 = only current EQ (no fade active).
    pub(super) eq_mix: f64,
    /// Newest EQ published during a fade; starts a fade when this one ends.
    pub(super) eq_pending: Option<EqBank>,
    /// 1.0 = correction active, 0.0 = bypassed. Ramped over the same
    /// [`BYPASS_CROSSFADE_MS`] as the correction stage's own bypass.
    pub(super) graphic_mix: f64,
    pub(super) graphic_step: f64,
    /// 1.0 = processed chain, 0.0 = legacy bit-exact pass-through. Ramped over
    /// [`BYPASS_CROSSFADE_MS`] so switching Correction or bypass never steps
    /// the output.
    pub(super) chain_mix: f64,
    /// Whether the processed path ran since construction or reset. When false
    /// its filter state is stale and must be reset before processing resumes.
    pub(super) processed_running: bool,
    /// Whether any audio has run since construction or reset. The first block
    /// adopts the effective bypass state at once.
    pub(super) running: bool,
    /// Automatic headroom targets in linear gain, from the adopted [`BankSet`]:
    /// `[dry, active, bypass]`. Unity when headroom is off or nothing overshoots.
    pub(super) auto_linear: [f64; 3],
    /// Smoothed headroom gains: the dry branch's corrected side, the active wet
    /// branch and the bypass wet branch. Each ramps toward its fixed target over
    /// [`BYPASS_CROSSFADE_MS`], so a change in headroom never steps the output.
    pub(super) head_dry: f64,
    pub(super) head_active: f64,
    pub(super) head_bypass: f64,
    pub(super) meter: Arc<MeterState>,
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
            eq: EqBank::flat(sample_rate),
            full_chain_bypass: false,
            banks_build_id: 0,
            states: [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS],
            graphic_correction_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            graphic_eq_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_eq: EqBank::flat(sample_rate),
            previous_states: [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS],
            previous_graphic_correction_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_graphic_eq_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            eq_mix: 1.0,
            eq_pending: None,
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
        if banks.eq.build_id() != self.eq.build_id() {
            if first_publish || banks.eq.sample_rate() != self.eq.sample_rate() {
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
        self.graphic_step = crossfade_step(self.sample_rate);
        self.full_chain_bypass = banks.full_chain_bypass;
        let headroom = banks.applied_headroom();
        self.auto_linear = [
            db_to_gain(headroom.dry_db),
            db_to_gain(headroom.active_db),
            db_to_gain(headroom.bypass_db),
        ];
    }

    pub(super) fn reset_eq_states(&mut self) {
        self.states = [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS];
        self.graphic_correction_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.graphic_eq_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
    }

    pub(super) fn reset_previous_eq_states(&mut self) {
        self.previous_states = [[BiquadState::default(); 2]; MAX_PARAMETRIC_BANDS];
        self.previous_graphic_correction_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.previous_graphic_eq_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
        self.previous_graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
    }

    pub(super) fn start_eq_fade(&mut self, eq: EqBank) {
        self.previous_eq = self.eq;
        self.previous_states = self.states;
        self.previous_graphic_correction_states = self.graphic_correction_states;
        self.previous_graphic_eq_states = self.graphic_eq_states;
        self.previous_graphic_summed_states = self.graphic_summed_states;
        self.eq = eq;
        self.reset_eq_states();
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
        self.set_banks(BankSet::new(
            CorrectionCoreBank::flat(sample_rate),
            eq,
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
    pub(super) fn reset_processed_state(&mut self) {
        self.correction.reset();
        self.reset_eq_states();
        self.reset_previous_eq_states();
        self.eq_mix = 1.0;
        self.eq_pending = None;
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
    /// The dedicated correction stage runs first, followed by the target/EQ
    /// stage. For profiles, `bypass` and "correction disabled" both select the
    /// correction stage's level-matched preamp-only path (desktop semantics);
    /// the EQ stage keeps running. Legacy stored-correction documents keep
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

        // Same activity rule as `CorrectionStage::is_active`: a disabled bank
        // must not leak its merged graphic gains either.
        let graphic_target = if !correction_bypassed && self.correction.bank().enabled() {
            1.0
        } else {
            0.0
        };
        let step = self.graphic_step;
        let eq_step = crossfade_step(self.sample_rate);
        let chain_step = crossfade_step(self.sample_rate);
        let fading = self.eq_mix < 1.0;
        let mut eq_mix = self.eq_mix;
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

                let (new_dry_l, new_dry_r, new_wet_l, new_wet_r) = eq_frame(
                    &self.eq,
                    EqStates {
                        parametric: &mut self.states,
                        graphic_correction: &mut self.graphic_correction_states,
                        graphic_eq: &mut self.graphic_eq_states,
                        graphic_summed: &mut self.graphic_summed_states,
                    },
                    input_l,
                    input_r,
                    EqGains {
                        graphic_mix,
                        head_dry,
                        head_active,
                        head_bypass,
                    },
                );
                let (dry_l, dry_r, wet_l, wet_r) = if fading && eq_mix < 1.0 {
                    let (old_dry_l, old_dry_r, old_wet_l, old_wet_r) = eq_frame(
                        &self.previous_eq,
                        EqStates {
                            parametric: &mut self.previous_states,
                            graphic_correction: &mut self.previous_graphic_correction_states,
                            graphic_eq: &mut self.previous_graphic_eq_states,
                            graphic_summed: &mut self.previous_graphic_summed_states,
                        },
                        input_l,
                        input_r,
                        EqGains {
                            graphic_mix,
                            head_dry,
                            head_active,
                            head_bypass,
                        },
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
                    eq_mix = (eq_mix + eq_step).min(1.0);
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
            self.eq_mix = eq_mix;
            if self.eq_mix >= 1.0 {
                if let Some(next) = self.eq_pending.take() {
                    self.start_eq_fade(next);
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

/// The filter memory one EQ bank runs on, borrowed from its owner.
pub(super) struct EqStates<'a> {
    pub(super) parametric: &'a mut [[BiquadState; 2]; MAX_PARAMETRIC_BANDS],
    pub(super) graphic_correction: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) graphic_eq: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    pub(super) graphic_summed: &'a mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
}

/// Per-sample gains: the graphic crossfade and the three headroom branches.
pub(super) struct EqGains {
    pub(super) graphic_mix: f64,
    pub(super) head_dry: f64,
    pub(super) head_active: f64,
    pub(super) head_bypass: f64,
}

/// Run one stereo frame through one EQ bank, returning the dry and wet
/// branch pair before the dry/wet blend.
#[inline]
pub(super) fn eq_frame(
    bank: &EqBank,
    filters: EqStates<'_>,
    input_l: f64,
    input_r: f64,
    gains: EqGains,
) -> (f64, f64, f64, f64) {
    let EqStates {
        parametric: states,
        graphic_correction: graphic_correction_states,
        graphic_eq: graphic_eq_states,
        graphic_summed: graphic_summed_states,
    } = filters;
    let EqGains {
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

    // Wet branch: EQ preamp, then the merged graphic stage. Bypassed
    // it is the target and user gains alone; active it is the summed
    // biquad per centre. Both run every frame, so the crossfade moves
    // between two live filters rather than restarting one.
    let wet_in_l = input_l * bank.preamp_gain();
    let wet_in_r = input_r * bank.preamp_gain();
    let eq_l = run_graphic(graphic_eq_states, &bank.graphic_eq, 0, wet_in_l) * head_bypass;
    let eq_r = run_graphic(graphic_eq_states, &bank.graphic_eq, 1, wet_in_r) * head_bypass;
    let summed_l =
        run_graphic(graphic_summed_states, &bank.graphic_summed, 0, wet_in_l) * head_active;
    let summed_r =
        run_graphic(graphic_summed_states, &bank.graphic_summed, 1, wet_in_r) * head_active;
    let mut wet_l = eq_l + graphic_mix * (summed_l - eq_l);
    let mut wet_r = eq_r + graphic_mix * (summed_r - eq_r);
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

/// Frames processed per stack chunk while crossfading. The chunk only holds
/// the raw input for the blend; its fixed size keeps `process_block` free of
/// heap scratch buffers.
pub(super) const FADE_CHUNK_FRAMES: usize = 64;

/// Per-sample ramp length for the graphic crossfade. Matches the correction
/// stage so both switch over the same 10 ms.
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
