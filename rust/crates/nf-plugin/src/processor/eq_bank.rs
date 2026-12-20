//! Graphic and parametric EQ bank: filter stages and their coefficients.
#![allow(clippy::wildcard_imports)]

use super::*;
use nf_correction::CorrectionGainCap;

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
pub(super) enum Branch {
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
    pub(super) fn identity() -> Self {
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
pub struct EqBank {
    /// Correction gain only, one biquad per ISO centre. The dry branch.
    pub(super) graphic_correction: [BiquadCoeffs; GRAPHIC_BAND_COUNT],
    /// Target and user gain only. The wet branch while the correction is bypassed.
    pub(super) graphic_eq: [BiquadCoeffs; GRAPHIC_BAND_COUNT],
    /// Correction, target and user gain summed into one biquad per centre. The
    /// wet branch while the correction is active.
    pub(super) graphic_summed: [BiquadCoeffs; GRAPHIC_BAND_COUNT],
    pub(super) correction_graphic_db: [f32; GRAPHIC_BAND_COUNT],
    /// User parametric bands, applied after the graphic stage.
    pub(super) stages: [Stage; MAX_PARAMETRIC_BANDS],
    pub(super) stage_count: usize,
    pub(super) preamp_linear: f64,
    pub(super) sample_rate: u32,
    pub(super) build_id: u64,
}

impl EqBank {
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
        // Only imported headphone graphic/response corrections reach here, so
        // the headphone caps (±20 dB) are the ones a profile may carry.
        for (index, gain_db) in correction_graphic_db.iter().enumerate() {
            if !CorrectionGainCap::Headphone.contains(*gain_db) {
                return Err(EqError::InvalidGraphicGain {
                    index,
                    value: *gain_db,
                });
            }
        }

        let mut eq_graphic_db = [0.0_f32; GRAPHIC_BAND_COUNT];
        let mut stages = [Stage::identity(); MAX_PARAMETRIC_BANDS];
        let mut stage_count = 0;
        let mut preamp_linear = 1.0;

        if settings.enabled {
            preamp_linear = db_to_gain(settings.preamp_db);

            if settings.graphic.enabled {
                // `settings.validate()` guarantees exactly `GRAPHIC_BAND_COUNT`
                // bands, so the zip covers every centre.
                for (slot, gain_db) in eq_graphic_db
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
        let mut graphic_eq = [BiquadCoeffs::identity(); GRAPHIC_BAND_COUNT];
        let mut graphic_summed = [BiquadCoeffs::identity(); GRAPHIC_BAND_COUNT];
        for index in 0..GRAPHIC_BAND_COUNT {
            let correction_db = correction_graphic_db[index];
            let eq_db = eq_graphic_db[index];
            graphic_correction[index] = graphic_coeffs(sample_rate, index, correction_db);
            graphic_eq[index] = graphic_coeffs(sample_rate, index, eq_db);
            graphic_summed[index] = graphic_coeffs(sample_rate, index, correction_db + eq_db);
        }

        Ok(Self {
            graphic_correction,
            graphic_eq,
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

    pub(super) fn preamp_gain(&self) -> f64 {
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
    /// user parametric bands and the EQ preamp. The correction stage's own
    /// response is separate, see `CorrectionBank::response_db`.
    ///
    /// A channel-specific stage is counted once: the graph shows the response
    /// of either channel, not the sum of both. This is a control/GUI-thread
    /// operation; `process()` never calls it.
    pub fn response_db(&self, frequency_hz: f32) -> f32 {
        self.response_with(frequency_hz, &self.graphic_summed)
    }

    /// Response in dB with the correction switched off: target and user
    /// graphic gains, user parametric bands and the EQ preamp. This is what a
    /// bypassed chain plays.
    #[cfg(test)]
    pub fn bypass_response_db(&self, frequency_hz: f32) -> f32 {
        self.response_with(frequency_hz, &self.graphic_eq)
    }

    pub(super) fn response_with(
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
    /// EQ preamp, the given graphic ladder and the user stages that apply to
    /// that channel. Control-thread only.
    pub(super) fn channel_response_db(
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
pub(super) fn graphic_db(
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
pub(super) fn preamp_db(preamp_linear: f64) -> f64 {
    if preamp_linear > 0.0 {
        20.0 * preamp_linear.log10()
    } else {
        -120.0
    }
}

/// One ISO-centre peaking biquad with the given gain, or the identity when the
/// gain is zero. The identity is bit-exact, so an empty centre adds nothing.
pub(super) fn graphic_coeffs(sample_rate: u32, index: usize, gain_db: f32) -> BiquadCoeffs {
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
