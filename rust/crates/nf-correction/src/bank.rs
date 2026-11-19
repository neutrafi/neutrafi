//! Immutable, sample-rate-specific correction cascade.

use crate::settings::{
    CorrectionError, CorrectionSettings, CorrectionSource, MAX_CORRECTION_BANDS,
};
use crate::{MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};
use nf_eq::{BiquadCoeffs, Channel};
use nf_profile::Profile;
use std::sync::atomic::{AtomicU64, Ordering};

/// Upper bound on compiled biquad stages per channel.
pub const MAX_CORRECTION_STAGES: usize = MAX_CORRECTION_BANDS;

/// One compiled biquad in a correction cascade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stage {
    pub(crate) coeffs: BiquadCoeffs,
    pub(crate) channel: Channel,
}

impl Stage {
    fn identity() -> Self {
        Self {
            coeffs: BiquadCoeffs::identity(),
            channel: Channel::Both,
        }
    }
}

/// The largest summed cascade gain and where it occurs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CorrectionPeak {
    /// Frequency of the maximum gain in Hz.
    pub frequency_hz: f32,
    /// Maximum summed gain in dB (never negative for headroom purposes).
    pub gain_db: f32,
}

/// An immutable correction chain, fixed-size so it can be published through a
/// triple buffer without the audio thread touching an allocation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CorrectionBank {
    stages: [Stage; MAX_CORRECTION_STAGES],
    stage_count: usize,
    enabled: bool,
    source: CorrectionSource,
    filter_peak: CorrectionPeak,
    /// Attenuation actually applied by the stage (designed preamp and safety
    /// headroom combined).
    preamp_db: f32,
    preamp_linear: f32,
    sample_rate: u32,
    build_id: u64,
    delay_samples: [f32; 2],
}

impl CorrectionBank {
    /// Compile a validated correction for `sample_rate`.
    ///
    /// This performs all coefficient math and the peak-search needed for
    /// headroom. Call it on the control thread, never in the audio callback.
    pub fn from_settings(
        sample_rate: u32,
        settings: &CorrectionSettings,
    ) -> Result<Self, CorrectionError> {
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(CorrectionError::InvalidSampleRate(sample_rate));
        }
        settings.validate()?;

        let mut stages = [Stage::identity(); MAX_CORRECTION_STAGES];
        let mut stage_count = 0_usize;
        for band in &settings.bands {
            if !band.enabled {
                continue;
            }
            if band.kind.uses_gain() && band.gain_db.abs() < 0.0001 {
                continue;
            }
            debug_assert!(stage_count < MAX_CORRECTION_STAGES);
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

        let filter_peak = peak_response(&stages[..stage_count], sample_rate, settings);
        // Cancelling the *summed* peak is stricter than cancelling the largest
        // single band, so overlapping boosts can never exceed 0 dBFS.
        let headroom_db = -filter_peak.gain_db.max(0.0);
        // Keep a design-specified attenuation if it is more conservative than
        // the computed headroom. Never allow positive make-up gain.
        let preamp_db = settings.preamp_db.min(headroom_db).min(0.0);

        Ok(Self {
            stages,
            stage_count,
            enabled: settings.enabled,
            source: settings.source,
            filter_peak,
            preamp_db,
            preamp_linear: db_to_gain(preamp_db),
            sample_rate,
            build_id: next_build_id(),
            delay_samples: [0.0; 2],
        })
    }

    /// Build a bank directly from a profile.
    pub fn from_profile(sample_rate: u32, profile: &Profile) -> Result<Self, CorrectionError> {
        let settings = CorrectionSettings::from_profile(profile)?;
        let bank = Self::from_settings(sample_rate, &settings)?;
        let delay = match &profile.correction {
            nf_profile::Correction::Room(room) => {
                [room.channel_delay_ms.left, room.channel_delay_ms.right]
            }
            _ => [0.0; 2],
        };
        bank.with_channel_delay_ms(delay)
            .map_err(|error| CorrectionError::Profile(error.to_string()))
    }

    /// Set channel alignment in milliseconds. At most one channel may be delayed.
    /// Returns an error for non-finite, negative, or greater than 20 ms values.
    pub fn with_channel_delay_ms(mut self, delay: [f32; 2]) -> Result<Self, &'static str> {
        if delay
            .iter()
            .any(|v| !v.is_finite() || *v < 0.0 || *v > 20.0)
            || (delay[0] > 0.0 && delay[1] > 0.0)
        {
            return Err("invalid channel delay");
        }
        self.delay_samples = delay.map(|v| v * self.sample_rate as f32 / 1_000.0);
        self.build_id = next_build_id();
        Ok(self)
    }

    pub(crate) fn delay_samples(&self) -> [f32; 2] {
        self.delay_samples
    }

    /// The flat, unity-gain correction.
    pub fn flat(sample_rate: u32) -> Self {
        Self::from_settings(sample_rate, &CorrectionSettings::default())
            .expect("the default correction is valid")
    }

    pub fn stage_count(&self) -> usize {
        self.stage_count
    }

    pub(crate) fn stages(&self) -> &[Stage] {
        &self.stages[..self.stage_count]
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn source(&self) -> CorrectionSource {
        self.source
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn build_id(&self) -> u64 {
        self.build_id
    }

    /// Attenuation applied by the stage in dB (≤ 0).
    pub fn preamp_db(&self) -> f32 {
        self.preamp_db
    }

    /// Linear attenuation applied by the stage.
    pub fn preamp_linear(&self) -> f32 {
        self.preamp_linear
    }

    /// The automatic safety attenuation in dB (≤ 0).
    pub fn headroom_db(&self) -> f32 {
        -self.filter_peak.gain_db.max(0.0)
    }

    /// Largest summed cascade gain before attenuation.
    pub fn peak_gain_db(&self) -> f32 {
        self.filter_peak.gain_db
    }

    pub fn peak_frequency_hz(&self) -> f32 {
        self.filter_peak.frequency_hz
    }

    /// Filter cascade response in dB, excluding the preamp.
    pub fn filter_response_db(&self, frequency_hz: f32) -> f32 {
        self.stages[..self.stage_count]
            .iter()
            .map(|stage| {
                stage
                    .coeffs
                    .response_db(frequency_hz, self.sample_rate as f32)
            })
            .sum()
    }

    /// Active-stage response in dB, including the applied preamp.
    pub fn response_db(&self, frequency_hz: f32) -> f32 {
        self.filter_response_db(frequency_hz) + self.preamp_db
    }

    /// Response when bypassed: only the preamp remains (A/B level matching).
    pub fn bypass_response_db(&self) -> f32 {
        self.preamp_db
    }
}

fn peak_response(
    stages: &[Stage],
    sample_rate: u32,
    settings: &CorrectionSettings,
) -> CorrectionPeak {
    let mut peak = CorrectionPeak {
        frequency_hz: 0.0,
        gain_db: 0.0,
    };
    if stages.is_empty() {
        // Still report the band with the largest designed boost for telemetry
        // and tests even when every band is disabled/zero.
        for band in &settings.bands {
            if band.enabled && band.kind.uses_gain() && band.gain_db > peak.gain_db {
                peak = CorrectionPeak {
                    frequency_hz: band.frequency_hz,
                    gain_db: band.gain_db.max(0.0),
                };
            }
        }
        return peak;
    }

    let mut evaluate = |frequency_hz: f32| {
        let response: f32 = stages
            .iter()
            .map(|stage| stage.coeffs.response_db(frequency_hz, sample_rate as f32))
            .sum();
        if response > peak.gain_db {
            peak = CorrectionPeak {
                frequency_hz,
                gain_db: response,
            };
        }
    };

    // A log grid catches the summed peak; each designed centre is evaluated
    // exactly as well so two coincident bands cannot hide between grid points.
    for frequency in nf_eq::response_frequencies(1.0, 24_000.0, 2_048) {
        evaluate(frequency);
    }
    for band in &settings.bands {
        if band.enabled {
            evaluate(band.frequency_hz);
        }
    }
    peak.gain_db = peak.gain_db.max(0.0);
    peak
}

fn db_to_gain(db: f32) -> f32 {
    if db.is_finite() {
        10.0_f32.powf(db / 20.0)
    } else {
        1.0
    }
}

fn next_build_id() -> u64 {
    static NEXT_BUILD_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_BUILD_ID.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::{Channel, FilterKind, ParametricBand};

    fn band(frequency_hz: f32, gain_db: f32) -> ParametricBand {
        ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz,
            gain_db,
            q: 1.0,
            channel: Channel::Both,
        }
    }

    #[test]
    fn flat_bank_is_unity() {
        let bank = CorrectionBank::flat(48_000);
        assert_eq!(bank.stage_count(), 0);
        assert_eq!(bank.preamp_linear(), 1.0);
        assert_eq!(bank.filter_response_db(1_000.0), 0.0);
    }

    #[test]
    fn peer_boost_is_cancelled_by_headroom() {
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: vec![band(1_000.0, 6.0)],
            preamp_db: 0.0,
        };
        let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
        assert!(bank.headroom_db() < -5.9);
        assert!(bank.preamp_db() <= bank.headroom_db() + 1e-6);
        assert!((bank.response_db(1_000.0)).abs() < 0.2);
    }

    #[test]
    fn designed_preamp_is_kept_when_more_conservative() {
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: vec![band(1_000.0, 3.0)],
            preamp_db: -9.0,
        };
        let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
        assert!((bank.preamp_db() + 9.0).abs() < 1e-6);
    }

    #[test]
    fn invalid_rate_and_settings_are_rejected() {
        assert!(CorrectionBank::from_settings(1_000, &CorrectionSettings::default()).is_err());
        let settings = CorrectionSettings {
            bands: vec![band(1_000.0, 99.0)],
            ..CorrectionSettings::default()
        };
        assert!(CorrectionBank::from_settings(48_000, &settings).is_err());
    }
}
