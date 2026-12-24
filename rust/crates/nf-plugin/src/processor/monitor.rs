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
    /// Gains of the uncorrected and the corrected side of Strength,
    /// `[dry, wet]`, see [`branch_gains`]. They belong to [`Self::eq`]: a change
    /// fades both together, so neither side ever plays without its cut.
    pub(super) head: [f64; 2],
    /// Identity of the last adopted [`BankSet`]; 0 before the first publish and
    /// after a reset, so the caller adopts the published set again.
    pub(super) banks_build_id: u64,
    /// Target and parametric stages.
    pub(super) states: [[BiquadState; 2]; MAX_STAGES],
    /// The graphic stage.
    pub(super) graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// Previous EQ bank and its filter memory, kept running during a layout
    /// change crossfade so no coefficient change clears state under a signal.
    pub(super) previous_eq: EqBank,
    pub(super) previous_head: [f64; 2],
    pub(super) previous_states: [[BiquadState; 2]; MAX_STAGES],
    pub(super) previous_graphic_summed_states: [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    /// 0.0 = only previous EQ, 1.0 = only current EQ (no fade active).
    pub(super) eq_mix: f64,
    /// Newest EQ and headroom published during a fade; starts a fade when this
    /// one ends.
    pub(super) eq_pending: Option<(EqBank, [f64; 2])>,
    /// 1.0 = processed chain, 0.0 = the untouched input. Ramped over
    /// [`BYPASS_CROSSFADE_MS`] so switching off or bypassing never steps the
    /// output.
    pub(super) chain_mix: f64,
    /// Strength, headroom, trim, mono and solo.
    pub(super) levels: Levels,
    /// The untouched input, delayed like the processed chain.
    pub(super) raw: RawPath,
    /// Whether any audio has run since construction or reset. The first block
    /// adopts the effective bypass state at once.
    pub(super) running: bool,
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
            head: [1.0; 2],
            banks_build_id: 0,
            states: [[BiquadState::default(); 2]; MAX_STAGES],
            graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            previous_eq: EqBank::flat(sample_rate),
            previous_head: [1.0; 2],
            previous_states: [[BiquadState::default(); 2]; MAX_STAGES],
            previous_graphic_summed_states: [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT],
            eq_mix: 1.0,
            eq_pending: None,
            chain_mix: 1.0,
            levels: Levels::default(),
            raw: RawPath::default(),
            running: false,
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
    /// Called from the audio thread when a fresh publication is observed. While
    /// audio plays a change fades in; it never allocates.
    pub fn set_banks(&mut self, banks: BankSet) {
        self.sample_rate = banks.sample_rate();
        self.banks_build_id = banks.build_id();
        self.latency_samples = banks.correction.latency_samples() as u32;
        if banks.correction.build_id() != self.correction.bank().build_id() {
            self.correction.set_bank(banks.correction);
        }
        let head = branch_gains(&banks);
        if !self.running || banks.eq.sample_rate() != self.eq.sample_rate() {
            self.eq = banks.eq;
            self.head = head;
            self.reset_eq_states();
            self.eq_mix = 1.0;
            self.eq_pending = None;
        } else if banks.eq.build_id() != self.eq.build_id() || head != self.head {
            if self.eq_mix < 1.0 {
                self.eq_pending = Some((banks.eq, head));
            } else {
                self.start_eq_fade(banks.eq, head);
            }
        }
    }

    pub(super) fn reset_eq_states(&mut self) {
        self.states = [[BiquadState::default(); 2]; MAX_STAGES];
        self.graphic_summed_states = [[BiquadState::default(); 2]; GRAPHIC_BAND_COUNT];
    }

    pub(super) fn start_eq_fade(&mut self, eq: EqBank, head: [f64; 2]) {
        self.previous_eq = self.eq;
        self.previous_head = self.head;
        self.previous_states = self.states;
        self.previous_graphic_summed_states = self.graphic_summed_states;
        self.eq = eq;
        self.head = head;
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
            let old = std::iter::once((index, &self.previous_eq.graphic_summed[index]));
            if self.eq.graphic_summed[index].closest_memory(old).is_some() {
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
        self.eq_mix = 1.0;
        self.eq_pending = None;
        self.raw = RawPath::default();
        self.running = false;
        // A change that waited for a fade is dropped above.
        self.banks_build_id = 0;
    }

    /// Process one stereo block in place.
    ///
    /// The dedicated correction stage runs first, followed by the target/EQ
    /// stage and the level controls. Strength blends the result with the input
    /// as the correction stage leaves it without any filter: after its speaker
    /// delay, so the two sides are in time and no comb appears. With `bypass`
    /// on or Neutrafi off the output is the input itself, delayed by the
    /// reported latency and nothing else. The chain keeps running underneath, so
    /// its filters and delay lines hold the current audio when it fades back in,
    /// and every change between the two crossfades over [`BYPASS_CROSSFADE_MS`].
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
        let untouched = settings.bypass || !settings.neutrafi_enabled;
        let chain_target = if untouched { 0.0 } else { 1.0 };
        let delay_target = if self.latency_samples() > 0 { 1.0 } else { 0.0 };
        let step = crossfade_step(self.sample_rate);
        let running = std::mem::replace(&mut self.running, true);
        if !running {
            self.chain_mix = chain_target;
            self.raw.delay_mix = delay_target;
        }
        self.levels
            .set(settings, (1.0 / step).round() as u32, running);

        let fading = self.eq_mix < 1.0;
        let mut eq_mix = self.eq_mix;
        let mut chain_mix = self.chain_mix;
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;

        // Apps -> Correction -> EQ -> Safety -> Output.
        let mut frame = 0;
        while frame < frames {
            let end = (frame + CHUNK_FRAMES).min(frames);
            let count = end - frame;
            let mut corrected = [0.0_f32; 2 * CHUNK_FRAMES];
            let mut uncorrected = [0.0_f32; 2 * CHUNK_FRAMES];
            for (pair, index) in corrected.as_chunks_mut::<2>().0.iter_mut().zip(frame..end) {
                *pair = [left[index], right[index]];
            }
            // Only a wrong slice length fails, and both are whole frames.
            let _ = self.correction.process_interleaved_with_dry(
                &mut corrected[..2 * count],
                &mut uncorrected[..2 * count],
                false,
                0.0,
                0.0,
            );

            for index_offset in 0..count {
                let index = frame + index_offset;
                let [input_l, input_r] = [0, 1]
                    .map(|channel| f64::from(sanitize(corrected[2 * index_offset + channel])));
                let mut dry_gain = self.head[0];
                chain_mix = approach(chain_mix, chain_target, step);

                let (mut wet_l, mut wet_r) = eq_frame(
                    &self.eq,
                    &mut self.states,
                    &mut self.graphic_summed_states,
                    input_l,
                    input_r,
                    self.head[1],
                );
                if fading && eq_mix < 1.0 {
                    let (old_wet_l, old_wet_r) = eq_frame(
                        &self.previous_eq,
                        &mut self.previous_states,
                        &mut self.previous_graphic_summed_states,
                        input_l,
                        input_r,
                        self.previous_head[1],
                    );
                    let alpha = eq_mix;
                    dry_gain = self.previous_head[0] + alpha * (dry_gain - self.previous_head[0]);
                    wet_l = old_wet_l + alpha * (wet_l - old_wet_l);
                    wet_r = old_wet_r + alpha * (wet_r - old_wet_r);
                }
                if fading {
                    eq_mix = (eq_mix + step).min(1.0);
                }

                let dry = [0, 1]
                    .map(|channel| f64::from(uncorrected[2 * index_offset + channel]) * dry_gain);
                let [out_l, out_r] = self.levels.mix(dry, [wet_l, wet_r]);
                let [raw_l, raw_r] = self
                    .raw
                    .next([left[index], right[index]], delay_target, step);
                let out_l = blend(raw_l, out_l, chain_mix);
                let out_r = blend(raw_r, out_r, chain_mix);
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
                if let Some((eq, head)) = self.eq_pending.take() {
                    self.start_eq_fade(eq, head);
                }
            }
        }
        self.chain_mix = chain_mix;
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

/// Gains of the uncorrected and the corrected side of Strength, `[dry, wet]`.
///
/// The corrected side plays its automatic headroom; its preamps are in the
/// banks. The uncorrected side gets the same cut, so both ends of Strength are
/// equally loud where no filter works, but never a boost over full scale.
fn branch_gains(banks: &BankSet) -> [f64; 2] {
    let headroom = db_to_gain(banks.applied_headroom_db());
    [(banks.eq.preamp_gain() * headroom).min(1.0), headroom]
}

/// Run one stereo frame through one EQ bank: its preamp, the headroom gain, the
/// graphic stage, then the target and the parametric bands.
#[inline]
pub(super) fn eq_frame(
    bank: &EqBank,
    states: &mut [[BiquadState; 2]; MAX_STAGES],
    graphic_states: &mut [[BiquadState; 2]; GRAPHIC_BAND_COUNT],
    input_l: f64,
    input_r: f64,
    headroom: f64,
) -> (f64, f64) {
    let wet_in_l = input_l * bank.preamp_gain();
    let wet_in_r = input_r * bank.preamp_gain();
    let mut wet_l = run_graphic(graphic_states, &bank.graphic_summed, 0, wet_in_l) * headroom;
    let mut wet_r = run_graphic(graphic_states, &bank.graphic_summed, 1, wet_in_r) * headroom;
    for (stage_index, state_pair) in states.iter_mut().enumerate().take(bank.stage_count()) {
        let stage = &bank.stages[stage_index];
        if stage.channel.applies_to(0) {
            wet_l = state_pair[0].process(wet_l, &stage.coeffs);
        }
        if stage.channel.applies_to(1) {
            wet_r = state_pair[1].process(wet_r, &stage.coeffs);
        }
    }
    (wet_l, wet_r)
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

/// Frames processed per stack chunk. The chunk holds both sides of Strength as
/// the correction stage makes them; its fixed size keeps `process_block` free
/// of heap scratch buffers.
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
