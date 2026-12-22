//! Immutable, sample-rate-specific correction cascade.

use crate::settings::{
    CorrectionError, CorrectionSettings, CorrectionSource, MAX_CORRECTION_BANDS,
};
use crate::{MAX_SAMPLE_RATE, MIN_SAMPLE_RATE};
use nf_eq::{BiquadCoeffs, Channel, FilterKind, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ};
use nf_profile::Profile;
use std::sync::atomic::{AtomicU64, Ordering};

/// Upper bound on compiled biquad stages per channel: the designed bands plus the Night shelves.
pub const MAX_CORRECTION_STAGES: usize = MAX_CORRECTION_BANDS + crate::night::NIGHT_STAGES;

/// Half length of the windowed-sinc fractional delay, and the fixed bulk
/// latency it adds when a bank has a channel delay. 49 taps with a Kaiser
/// window keep the magnitude within 0.05 dB up to 20 kHz at 44.1 kHz for every
/// fractional part. Without a channel delay the stage passes samples straight
/// through and adds no latency.
pub const FRACTIONAL_DELAY_HALF: usize = 24;
pub const FRACTIONAL_DELAY_TAPS: usize = FRACTIONAL_DELAY_HALF * 2 + 1;
pub const FRACTIONAL_DELAY_LATENCY_SAMPLES: usize = FRACTIONAL_DELAY_HALF;
const FRACTIONAL_DELAY_KAISER_BETA: f64 = 6.0;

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
    preamp_linear: f64,
    sample_rate: u32,
    build_id: u64,
    delay_samples: [f32; 2],
    delay_whole: [u32; 2],
    /// Windowed-sinc taps for each channel's fractional delay part, designed
    /// on the control thread and copied into this fixed-size bank.
    delay_taps: [[f32; FRACTIONAL_DELAY_TAPS]; 2],
    /// Graphic gains summed by the caller; never part of this cascade.
    graphic_db: [f32; GRAPHIC_BAND_COUNT],
}

// Realtime payload: this size is copied on the audio thread through the triple
// buffer. A size change needs a realtime review (REALTIME_AUDIO.md).
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<CorrectionBank>() == 1360);

impl CorrectionBank {
    /// Compile a validated correction for `sample_rate`.
    ///
    /// This performs all coefficient math and the peak-search needed for
    /// headroom. Call it on the control thread, never in the audio callback.
    pub fn from_settings(
        sample_rate: u32,
        settings: &CorrectionSettings,
    ) -> Result<Self, CorrectionError> {
        Self::build(sample_rate, settings, [0.0; GRAPHIC_BAND_COUNT], None)
    }

    /// Compile a validated correction whose ISO-centre graphic gains are
    /// applied by the caller, merged into the same biquad as its target and
    /// user graphic gains.
    ///
    /// `settings.bands` become the cascade of this stage. `graphic_db` is not
    /// run here; it is returned by [`merged_graphic_db`](Self::merged_graphic_db)
    /// so the caller can sum it per centre. The automatic headroom still
    /// accounts for it, so a graphic boost is cancelled exactly as it would be
    /// in a cascade. Control-thread only, like [`from_settings`](Self::from_settings).
    pub fn from_settings_with_merged_graphic(
        sample_rate: u32,
        settings: &CorrectionSettings,
        graphic_db: [f32; GRAPHIC_BAND_COUNT],
    ) -> Result<Self, CorrectionError> {
        Self::build(sample_rate, settings, graphic_db, None)
    }

    /// Like [`from_settings`](Self::from_settings), plus the Night shelves
    /// from [`crate::night_bands`] after the designed bands. Control-thread only.
    pub fn from_settings_with_night(
        sample_rate: u32,
        settings: &CorrectionSettings,
        night: Option<[nf_eq::ParametricBand; crate::night::NIGHT_STAGES]>,
    ) -> Result<Self, CorrectionError> {
        Self::build(sample_rate, settings, [0.0; GRAPHIC_BAND_COUNT], night)
    }

    fn build(
        sample_rate: u32,
        settings: &CorrectionSettings,
        graphic_db: [f32; GRAPHIC_BAND_COUNT],
        night: Option<[nf_eq::ParametricBand; crate::night::NIGHT_STAGES]>,
    ) -> Result<Self, CorrectionError> {
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(CorrectionError::InvalidSampleRate(sample_rate));
        }
        settings.validate()?;
        let cap = settings.gain_cap();
        for (index, gain_db) in graphic_db.iter().enumerate() {
            if !cap.contains(*gain_db) {
                return Err(CorrectionError::InvalidGain {
                    index,
                    value: *gain_db,
                    cap,
                });
            }
        }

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

        for band in night.iter().flatten() {
            if band.gain_db.abs() < 0.0001 {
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

        // The headroom search sees the response the stage will produce once
        // the merged graphic gains are summed in: the cascade plus each
        // non-zero graphic gain as a peaking band at its ISO centre.
        let mut headroom_stages = [Stage::identity(); MAX_CORRECTION_STAGES + GRAPHIC_BAND_COUNT];
        headroom_stages[..stage_count].copy_from_slice(&stages[..stage_count]);
        let mut headroom_count = stage_count;
        let mut graphic_centres = [0.0_f32; GRAPHIC_BAND_COUNT];
        let mut graphic_centre_count = 0_usize;
        for (index, gain_db) in graphic_db.iter().enumerate() {
            if gain_db.abs() < 0.0001 {
                continue;
            }
            let frequency_hz = GRAPHIC_FREQUENCIES_HZ[index];
            headroom_stages[headroom_count] = Stage {
                coeffs: BiquadCoeffs::new(
                    FilterKind::Peaking,
                    sample_rate as f32,
                    frequency_hz,
                    *gain_db,
                    1.0,
                ),
                channel: Channel::Both,
            };
            headroom_count += 1;
            graphic_centres[graphic_centre_count] = frequency_hz;
            graphic_centre_count += 1;
        }

        let filter_peak = peak_response(
            &headroom_stages[..headroom_count],
            sample_rate,
            settings,
            &graphic_centres[..graphic_centre_count],
        );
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
            delay_whole: [0; 2],
            delay_taps: [fractional_delay_taps(0.0); 2],
            graphic_db,
        })
    }

    /// The ISO-centre graphic gains this bank leaves for its caller to merge.
    /// All zero for banks built with [`from_settings`](Self::from_settings).
    pub fn merged_graphic_db(&self) -> [f32; GRAPHIC_BAND_COUNT] {
        self.graphic_db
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
        for channel in 0..2 {
            let samples = self.delay_samples[channel].max(0.0);
            let whole = samples.floor() as usize;
            self.delay_whole[channel] = whole as u32;
            self.delay_taps[channel] = fractional_delay_taps(samples - whole as f32);
        }
        self.build_id = next_build_id();
        Ok(self)
    }

    /// Processing latency in samples this bank adds: zero when both channel
    /// delays are zero, because the stage then passes samples straight
    /// through, otherwise the fixed windowed-sinc bulk latency.
    pub fn latency_samples(&self) -> usize {
        if self.delay_samples.iter().any(|samples| *samples > 0.0) {
            FRACTIONAL_DELAY_LATENCY_SAMPLES
        } else {
            0
        }
    }

    pub(crate) fn delay_samples(&self) -> [f32; 2] {
        self.delay_samples
    }

    pub(crate) fn delay_whole(&self) -> [u32; 2] {
        self.delay_whole
    }

    pub(crate) fn delay_taps(&self) -> &[[f32; FRACTIONAL_DELAY_TAPS]; 2] {
        &self.delay_taps
    }

    /// The flat, unity-gain correction.
    ///
    /// # Panics
    ///
    /// Panics only if the built-in default settings stop being valid, which a
    /// unit test guards against.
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
        self.preamp_linear as f32
    }

    pub(crate) fn preamp_gain(&self) -> f64 {
        self.preamp_linear
    }

    /// The automatic safety attenuation in dB (≤ 0).
    pub fn headroom_db(&self) -> f32 {
        -self.filter_peak.gain_db.max(0.0)
    }

    /// Largest summed cascade gain of either side, before attenuation.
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

    /// Filter cascade response in dB for one channel (0 = left, 1 = right),
    /// excluding the preamp. Stages that apply only to the other channel are
    /// left out, so per-channel headroom sees exactly what that channel plays.
    pub fn channel_filter_response_db(&self, channel: usize, frequency_hz: f32) -> f32 {
        self.stages()
            .iter()
            .filter(|stage| stage.channel.applies_to(channel))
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

/// Kaiser-windowed sinc taps for a fractional delay in `[0, 1)`, plus the
/// fixed [`FRACTIONAL_DELAY_HALF`] bulk latency every channel shares.
///
/// `tap[k]` approximates `sinc(k - (half + frac))`; reading sample
/// `x[n - whole - k]` therefore delays by `whole + half + frac` samples.
/// Taps are normalised to unity DC, so `frac = 0` is an exact impulse at the
/// centre tap. Control-thread only; the audio thread uses the stored array.
fn fractional_delay_taps(frac: f32) -> [f32; FRACTIONAL_DELAY_TAPS] {
    let mut taps = [0.0_f32; FRACTIONAL_DELAY_TAPS];
    let frac = if frac.is_finite() {
        frac.clamp(0.0, 1.0) as f64
    } else {
        0.0
    };
    if frac == 0.0 {
        taps[FRACTIONAL_DELAY_HALF] = 1.0;
        return taps;
    }
    let beta = FRACTIONAL_DELAY_KAISER_BETA;
    let normaliser = bessel_i0(beta);
    let mut sum = 0.0_f64;
    for (index, tap) in taps.iter_mut().enumerate() {
        let x = index as f64 - (FRACTIONAL_DELAY_HALF as f64 + frac);
        let sinc = if x.abs() < 1.0e-12 {
            1.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        let distance = (index as f64 - FRACTIONAL_DELAY_HALF as f64) / FRACTIONAL_DELAY_HALF as f64;
        let window = if distance.abs() >= 1.0 {
            0.0
        } else {
            bessel_i0(beta * (1.0 - distance * distance).sqrt()) / normaliser
        };
        let value = sinc * window;
        *tap = value as f32;
        sum += value;
    }
    if sum.abs() > f64::EPSILON {
        for tap in &mut taps {
            *tap = (f64::from(*tap) / sum) as f32;
        }
    }
    taps
}

/// Modified Bessel function of the first kind, order zero, by its series.
fn bessel_i0(x: f64) -> f64 {
    let half = x / 2.0;
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    for order in 1..=64 {
        term *= (half / order as f64) * (half / order as f64);
        sum += term;
        if term < sum * 1.0e-16 {
            break;
        }
    }
    sum
}

fn peak_response(
    stages: &[Stage],
    sample_rate: u32,
    settings: &CorrectionSettings,
    extra_centres: &[f32],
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

    // Each side on its own: a left-only and a right-only boost never add up.
    let mut evaluate = |frequency_hz: f32| {
        let mut sides = [0.0_f32; 2];
        for stage in stages {
            let gain_db = stage.coeffs.response_db(frequency_hz, sample_rate as f32);
            for (channel, side) in sides.iter_mut().enumerate() {
                if stage.channel.applies_to(channel) {
                    *side += gain_db;
                }
            }
        }
        let response = sides[0].max(sides[1]);
        // A flat side rounds to about 1e-15 dB, which is no boost.
        if response > peak.gain_db.max(1e-6) {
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
    for frequency_hz in extra_centres {
        evaluate(*frequency_hz);
    }
    peak.gain_db = peak.gain_db.max(0.0);
    peak
}

fn db_to_gain(db: f32) -> f64 {
    if db.is_finite() {
        10.0_f64.powf(f64::from(db) / 20.0)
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
    fn latency_follows_whether_a_channel_delay_is_set() {
        let flat = CorrectionBank::flat(48_000);
        assert_eq!(flat.latency_samples(), 0);
        let zero = flat.with_channel_delay_ms([0.0, 0.0]).expect("zero delay");
        assert_eq!(zero.latency_samples(), 0);
        let delayed = flat.with_channel_delay_ms([0.25, 0.0]).expect("left delay");
        assert_eq!(delayed.latency_samples(), FRACTIONAL_DELAY_LATENCY_SAMPLES);
        let right = flat.with_channel_delay_ms([0.0, 0.5]).expect("right delay");
        assert_eq!(right.latency_samples(), FRACTIONAL_DELAY_LATENCY_SAMPLES);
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
    fn merged_graphic_headroom_matches_the_cascade_it_replaces() {
        // A graphic boost that the caller merges downstream must be cancelled by
        // the same automatic headroom as the cascade it replaces, so merging
        // never changes the level.
        let graphic = [0.0, 0.0, 0.0, 0.0, 0.0, 6.0, 4.0, 0.0, -2.0, 0.0];
        let cascade_bands: Vec<ParametricBand> = graphic
            .iter()
            .enumerate()
            .filter(|(_, gain)| **gain != 0.0)
            .map(|(index, gain)| band(GRAPHIC_FREQUENCIES_HZ[index], *gain))
            .collect();
        let cascade = CorrectionBank::from_settings(
            48_000,
            &CorrectionSettings {
                enabled: true,
                source: CorrectionSource::Headphone,
                bands: cascade_bands,
                preamp_db: 0.0,
            },
        )
        .expect("cascade bank");
        let merged = CorrectionBank::from_settings_with_merged_graphic(
            48_000,
            &CorrectionSettings {
                enabled: true,
                source: CorrectionSource::Headphone,
                bands: Vec::new(),
                preamp_db: 0.0,
            },
            graphic,
        )
        .expect("merged bank");

        assert_eq!(merged.stage_count(), 0, "graphic gains run downstream");
        assert_eq!(merged.merged_graphic_db(), graphic);
        assert!(merged.headroom_db() < -6.0);
        assert!(
            (merged.preamp_db() - cascade.preamp_db()).abs() < 1e-3,
            "merged headroom {} vs cascade {}",
            merged.preamp_db(),
            cascade.preamp_db()
        );
    }

    #[test]
    fn merged_graphic_gains_are_validated() {
        let mut graphic = [0.0_f32; GRAPHIC_BAND_COUNT];
        graphic[3] = 6.5;
        assert!(CorrectionBank::from_settings_with_merged_graphic(
            48_000,
            &CorrectionSettings::default(),
            graphic
        )
        .is_err());
        graphic[3] = f32::NAN;
        assert!(CorrectionBank::from_settings_with_merged_graphic(
            48_000,
            &CorrectionSettings::default(),
            graphic
        )
        .is_err());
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

    #[test]
    fn night_shelves_join_the_cascade_and_the_headroom() {
        let settings = CorrectionSettings {
            enabled: true,
            source: CorrectionSource::Room,
            bands: Vec::new(),
            preamp_db: 0.0,
        };
        let night = crate::night_bands(1.0, 0.1);
        let bank =
            CorrectionBank::from_settings_with_night(48_000, &settings, night).expect("bank");
        assert_eq!(bank.stage_count(), 2);
        assert!((bank.filter_response_db(30.0) - 5.0).abs() < 0.5);
        assert!(bank.peak_gain_db() > 4.5);
        let quiet =
            CorrectionBank::from_settings_with_night(48_000, &settings, None).expect("bank");
        assert_eq!(quiet.stage_count(), 0);
    }
}
