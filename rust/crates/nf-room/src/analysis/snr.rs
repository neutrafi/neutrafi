use crate::fft;

/// Median of the squares of Gaussian noise, as a share of their mean: the
/// median of the chi-squared distribution with one degree of freedom.
const MEDIAN_TO_MEAN_POWER: f64 = 0.454_936;

/// Estimate the SNR of a deconvolved IR from the quiet region before the direct
/// sound.
///
/// `direct_index` should be the direct peak. The estimate compares the peak power
/// in a short window around it with the noise power before that window. The noise
/// power comes from the median, which a click or distortion before the peak does
/// not move. Returns `None` when there is not enough pre-arrival
/// data or the IR is silent.
pub fn estimate_snr_db(ir: &[f64], sample_rate: u32, direct_index: usize) -> Option<f64> {
    if ir.is_empty() || !(8_000..=384_000).contains(&sample_rate) {
        return None;
    }
    let half_window = ((0.002 * f64::from(sample_rate)).round() as usize).max(1);
    let start = direct_index.saturating_sub(half_window);
    let end = (direct_index + half_window + 1).min(ir.len());
    let peak_power = ir[start..end]
        .iter()
        .map(|sample| sample * sample)
        .fold(0.0_f64, f64::max);
    if peak_power <= 0.0 {
        return None;
    }
    if start < 4 {
        return None;
    }
    let pre = &ir[..start];
    let mut powers: Vec<f64> = pre.iter().map(|sample| sample * sample).collect();
    if powers.len() < 4 {
        return None;
    }
    powers.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = powers[powers.len() / 2];
    if median <= 0.0 {
        return None;
    }
    // Peak-to-noise-floor SNR in the deconvolved IR. The direct arrival of a
    // band-limited measurement is a short pulse, so comparing its peak power
    // with the per-sample noise floor is the meaningful quantity; integrating
    // both over a 2 ms window would just trade signal support for noise.
    Some(10.0 * (peak_power * MEDIAN_TO_MEAN_POWER / median).log10())
}

/// Signal-to-noise ratio of an impulse response in the three capture-check bands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandSnr {
    /// 30–300 Hz, in dB.
    pub low_db: f64,
    /// 300 Hz–4 kHz, in dB.
    pub mid_db: f64,
    /// 4–16 kHz, or up to 0.45 × the sample rate when that is lower, in dB.
    pub high_db: f64,
}

/// Minimum band SNR of a usable capture: low, mid and high band, in dB.
pub const BAND_SNR_MIN_DB: [f64; 3] = [20.0, 15.0, 10.0];

impl BandSnr {
    /// Every band meets [`BAND_SNR_MIN_DB`].
    pub fn passes(&self) -> bool {
        self.low_db >= BAND_SNR_MIN_DB[0]
            && self.mid_db >= BAND_SNR_MIN_DB[1]
            && self.high_db >= BAND_SNR_MIN_DB[2]
    }

    /// The bass band falls short, so a longer or extra sweep would help.
    pub fn bass_fails(&self) -> bool {
        self.low_db < BAND_SNR_MIN_DB[0]
    }
}

/// Band SNR of an impulse response: the band energy of its first half second
/// against the same length at its end, where only noise remains.
///
/// Windows are 0.5 s, shortened to a quarter of the IR for short IRs. Returns
/// `None` for a non-finite IR, a window under 1024 samples, a sample rate too
/// low for the high band, or a silent start. Values are capped at 120 dB.
pub fn band_snr(ir: &[f64], sample_rate: u32) -> Option<BandSnr> {
    if !(8_000..=384_000).contains(&sample_rate) || ir.iter().any(|sample| !sample.is_finite()) {
        return None;
    }
    let window = ((0.5 * f64::from(sample_rate)) as usize).min(ir.len() / 4);
    if window < 1_024 {
        return None;
    }
    let fft_size = fft::next_power_of_two(window);
    let signal = fft::spectrum(&ir[..window], fft_size).ok()?;
    let noise = fft::spectrum(&ir[ir.len() - window..], fft_size).ok()?;
    let bin_hz = f64::from(sample_rate) / fft_size as f64;
    let band = |low_hz: f64, high_hz: f64| -> Option<f64> {
        let first = (low_hz / bin_hz).ceil() as usize;
        let last = ((high_hz / bin_hz).floor() as usize).min(signal.len() - 1);
        if last < first {
            return None;
        }
        let signal_energy: f64 = signal[first..=last].iter().map(|bin| bin.norm_sqr()).sum();
        let noise_energy: f64 = noise[first..=last].iter().map(|bin| bin.norm_sqr()).sum();
        if signal_energy <= 0.0 {
            return None;
        }
        Some(if noise_energy <= 0.0 {
            120.0
        } else {
            (10.0 * (signal_energy / noise_energy).log10()).min(120.0)
        })
    };
    let high_top = 16_000.0_f64.min(0.45 * f64::from(sample_rate));
    Some(BandSnr {
        low_db: band(30.0, 300.0)?,
        mid_db: band(300.0, 4_000.0)?,
        high_db: band(4_000.0, high_top)?,
    })
}
