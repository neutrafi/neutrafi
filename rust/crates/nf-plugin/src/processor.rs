//! Allocation-free monitor-correction processing core.
//!
//! This module deliberately has no dependency on the plugin host or on
//! `nih-plug`. The offline tests drive it directly, and the host wrapper in
//! [`crate::MonitorCorrection`] only lifts host buffers into channel slices.
//!
//! Filter coefficients come from [`nf_eq::BiquadCoeffs`] and the stage order
//! follows [`nf_eq::EqEngine`] exactly: graphic peaking bands first, then
//! enabled parametric bands, with the correction preamp applied before the
//! stages. The plugin keeps its own filter state instead of reusing
//! `EqEngine` so it can:
//!
//! * reset state on the audio thread (no allocation in `Plugin::reset`),
//! * flush denormals in the recursive state, not only at the output, and
//! * guarantee that a non-finite input can never poison the filter state.
//!
//! The correction filter itself is swapped through a lock-free triple buffer
//! as a [`CorrectionBank`]; no coefficients are ever computed on the audio
//! thread.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use nf_eq::{
    BiquadCoeffs, Channel, FilterKind, GlobalEq, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ,
    MAX_PARAMETRIC_BANDS,
};

/// The largest possible correction chain: every graphic band plus every
/// parametric band.
pub const MAX_STAGES: usize = GRAPHIC_BAND_COUNT + MAX_PARAMETRIC_BANDS;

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
pub struct CorrectionBank {
    stages: [Stage; MAX_STAGES],
    stage_count: usize,
    preamp_linear: f32,
    sample_rate: u32,
    build_id: u64,
}

impl CorrectionBank {
    /// Compile a bank from an `nf-eq` configuration.
    ///
    /// The returned bank is validated, so the audio thread can rely on finite
    /// coefficients and a stage count within [`MAX_STAGES`].
    pub fn from_settings(sample_rate: u32, settings: &GlobalEq) -> Result<Self, nf_eq::EqError> {
        validate_sample_rate(sample_rate)?;
        settings.validate()?;

        let mut stages = [Stage::identity(); MAX_STAGES];
        let mut stage_count = 0;
        let mut preamp_linear = 1.0;

        if settings.enabled {
            preamp_linear = db_to_gain(settings.preamp_db);

            if settings.graphic.enabled {
                for (index, gain_db) in settings.graphic.bands_db.iter().enumerate() {
                    if gain_db.abs() < 0.0001 {
                        continue;
                    }
                    // `settings.validate()` guarantees exactly
                    // `GRAPHIC_BAND_COUNT` bands, so `index` is in range and
                    // the stage count can never exceed `MAX_STAGES`.
                    debug_assert!(stage_count < MAX_STAGES);
                    stages[stage_count] = Stage {
                        coeffs: BiquadCoeffs::new(
                            FilterKind::Peaking,
                            sample_rate as f32,
                            GRAPHIC_FREQUENCIES_HZ[index],
                            *gain_db,
                            1.0,
                        ),
                        channel: Channel::Both,
                    };
                    stage_count += 1;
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
                    debug_assert!(stage_count < MAX_STAGES);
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

        Ok(Self {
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

    #[cfg(test)]
    pub fn is_flat(&self) -> bool {
        self.stage_count == 0 && self.preamp_linear == 1.0
    }

    /// Combined magnitude response of the compiled bank in dB at one
    /// frequency, including the bank preamp.
    ///
    /// A channel-specific stage is counted once: the graph shows the response
    /// of either channel, not the sum of both. This is a control/GUI-thread
    /// operation; `process()` never calls it.
    pub fn response_db(&self, frequency_hz: f32) -> f32 {
        let mut total = if self.preamp_linear > 0.0 {
            20.0 * self.preamp_linear.log10()
        } else {
            -120.0
        };
        for stage in self.stages.iter().take(self.stage_count) {
            total += stage
                .coeffs
                .response_db(frequency_hz, self.sample_rate as f32);
        }
        total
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
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, input: f32, coeffs: &BiquadCoeffs) -> f32 {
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
    bank: CorrectionBank,
    states: [[BiquadState; 2]; MAX_STAGES],
    meter: Arc<MeterState>,
}

impl MonitorProcessor {
    pub fn new(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE);
        Self {
            sample_rate,
            bank: CorrectionBank::flat(sample_rate),
            states: [[BiquadState::default(); 2]; MAX_STAGES],
            meter: Arc::new(MeterState::new()),
        }
    }

    /// Shared output meter for the editor. Cloning the `Arc` is a control
    /// thread operation. The audio thread uses [`meter_ref`] instead so it
    /// never touches the refcount.
    pub fn meter(&self) -> Arc<MeterState> {
        Arc::clone(&self.meter)
    }

    /// Borrow the meter without incrementing the `Arc` refcount. Safe to call
    /// from `process()`.
    pub fn meter_ref(&self) -> &MeterState {
        &self.meter
    }

    #[cfg(test)]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn bank(&self) -> &CorrectionBank {
        &self.bank
    }

    /// Replace the active correction and clear filter state.
    ///
    /// This is called from the audio thread when a freshly published bank is
    /// observed; it only copies a fixed-size value and zeroes a fixed-size
    /// array.
    pub fn set_bank(&mut self, bank: CorrectionBank) {
        self.sample_rate = bank.sample_rate();
        self.bank = bank;
        self.states = [[BiquadState::default(); 2]; MAX_STAGES];
    }

    /// Rebuild coefficients for a new sample rate. This allocates nothing in
    /// this crate (the `GlobalEq` is borrowed) and is intended for the control
    /// thread.
    #[cfg(test)]
    pub fn set_sample_rate(
        &mut self,
        sample_rate: u32,
        settings: &GlobalEq,
    ) -> Result<(), nf_eq::EqError> {
        let bank = CorrectionBank::from_settings(sample_rate, settings)?;
        self.set_bank(bank);
        Ok(())
    }

    /// Clear recursive filter state without touching the coefficients.
    pub fn reset(&mut self) {
        self.states = [[BiquadState::default(); 2]; MAX_STAGES];
    }

    /// Process one stereo block in place.
    ///
    /// Bypass and "correction disabled" are intentionally a bit-exact
    /// pass-through of the host buffers: the caller can return before touching
    /// the samples, which is also why those two states compare equal.
    pub fn process_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        settings: &MonitorSettings,
    ) {
        if settings.bypass || !settings.correction_enabled {
            return;
        }

        let frames = left.len().min(right.len());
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

        let bank = &self.bank;
        let states = &mut self.states;
        let bank_preamp = bank.preamp_linear();
        let stage_count = bank.stage_count();
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;

        for frame in 0..frames {
            let input_l = sanitize(left[frame]);
            let input_r = sanitize(right[frame]);

            let mut wet_l = input_l * bank_preamp;
            let mut wet_r = input_r * bank_preamp;
            for (stage_index, state_pair) in states.iter_mut().enumerate().take(stage_count) {
                let stage = &bank.stages[stage_index];
                if stage.channel.applies_to(0) {
                    wet_l = state_pair[0].process(wet_l, &stage.coeffs);
                }
                if stage.channel.applies_to(1) {
                    wet_r = state_pair[1].process(wet_r, &stage.coeffs);
                }
            }

            let mut out_l = input_l * dry_factor + wet_l * wet_factor;
            let mut out_r = input_r * dry_factor + wet_r * wet_factor;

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

        self.meter.record(peak_l, peak_r);
    }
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
fn flush_subnormal(value: f32) -> f32 {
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
        flush_subnormal(value)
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

    #[test]
    fn bypass_is_bit_exact() {
        let mut processor = processor_with(&peaking(1_000.0, 6.0));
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
    fn correction_disabled_equals_bypass() {
        let mut eq = peaking(1_000.0, 9.0);
        eq.preamp_db = -3.0;
        eq.graphic.bands_db[0] = 4.0;

        let input_left = vec![0.05, -0.2, 0.4, -0.65];
        let input_right = vec![-0.05, 0.2, -0.4, 0.65];

        let mut bypassed = input_left.clone();
        let mut bypassed_right = input_right.clone();
        MonitorProcessor::new(48_000).process_block(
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
        processor_with(&eq).process_block(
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
        let at_48k = CorrectionBank::from_settings(48_000, &eq).expect("48 kHz bank");
        let at_96k = CorrectionBank::from_settings(96_000, &eq).expect("96 kHz bank");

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

        assert_eq!(processor_96k.bank().sample_rate(), 96_000);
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
        let bank = CorrectionBank::flat(48_000);
        for frequency in [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0] {
            assert!(bank.response_db(frequency).abs() < 0.001);
        }
    }

    #[test]
    fn response_db_matches_the_filter_bank_at_the_band_centre() {
        let eq = peaking(1_000.0, 6.0);
        let bank = CorrectionBank::from_settings(48_000, &eq).expect("valid bank");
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
}
