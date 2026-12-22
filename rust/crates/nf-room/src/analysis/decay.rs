use super::AnalysisError;
use crate::fft;

/// Schroeder backward-integrated energy decay curve in dB, normalised to 0 dB
/// at the first sample.
///
/// Returns an empty vector for an empty IR and a curve clamped to −200 dB for a
/// silent IR.
pub fn schroeder_edc_db(ir: &[f64]) -> Vec<f64> {
    if ir.is_empty() {
        return Vec::new();
    }
    let mut total = 0.0;
    let mut reverse = vec![0.0; ir.len()];
    for (index, sample) in ir.iter().enumerate().rev() {
        total += sample * sample;
        reverse[index] = total;
    }
    let initial = reverse[0];
    if initial <= 0.0 || !initial.is_finite() {
        return vec![-200.0; ir.len()];
    }
    reverse
        .into_iter()
        .map(|energy| {
            if energy > 0.0 {
                (10.0 * (energy / initial).log10()).max(-200.0)
            } else {
                -200.0
            }
        })
        .collect()
}

/// RT60 result from a Schroeder decay curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rt60Result {
    /// T20 from the −5 dB to −25 dB slope, extrapolated to 60 dB.
    pub t20_s: Option<f64>,
    /// T30 from the −5 dB to −35 dB slope, extrapolated to 60 dB.
    pub t30_s: Option<f64>,
    /// T30 when available, otherwise T20.
    pub rt60_s: Option<f64>,
}

/// Estimate T20/T30 by Schroeder backward integration.
///
/// The direct sound is included, as in a normal room measurement. A truncated
/// or noisy decay returns `None` for the slopes whose endpoints are not
/// reached. No Lundeby/noise-floor correction is applied in R0, so a decay that
/// runs into the noise floor can bias the result; the synthetic tests are
/// noiseless, and the bench reports the measurement-chain value with noise.
pub fn rt60_from_ir(ir: &[f64], sample_rate: u32) -> Option<Rt60Result> {
    if ir.is_empty() || !(8_000..=384_000).contains(&sample_rate) {
        return None;
    }
    let edc = schroeder_edc_db(ir);
    let t5 = crossing_time(&edc, -5.0, sample_rate)?;
    let t25 = crossing_time(&edc, -25.0, sample_rate);
    let t35 = crossing_time(&edc, -35.0, sample_rate);
    let t20_s = t25.map(|t25| 3.0 * (t25 - t5));
    let t30_s = t35.map(|t35| 2.0 * (t35 - t5));
    let rt60_s = t30_s.or(t20_s);
    Some(Rt60Result {
        t20_s,
        t30_s,
        rt60_s,
    })
}

fn crossing_time(edc_db: &[f64], level_db: f64, sample_rate: u32) -> Option<f64> {
    if edc_db.len() < 2 {
        return None;
    }
    for index in 1..edc_db.len() {
        let previous = edc_db[index - 1];
        let current = edc_db[index];
        if previous >= level_db && current <= level_db {
            let span = previous - current;
            let fraction = if span.abs() > 1e-12 {
                (previous - level_db) / span
            } else {
                0.0
            };
            let sample = (index - 1) as f64 + fraction;
            return Some(sample / f64::from(sample_rate));
        }
    }
    None
}

/// RT60 for a set of band centres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rt60Band {
    /// Band centre in Hz.
    pub center_hz: f64,
    /// T20 for this band.
    pub t20_s: Option<f64>,
    /// T30 for this band.
    pub t30_s: Option<f64>,
    /// T30 when available, otherwise T20.
    pub rt60_s: Option<f64>,
}

/// Estimate RT60 in octave bands by Schroeder integration behind the magnitude
/// of a third-order Butterworth band filter, without its phase.
///
/// The filter itself decays: 0.09 s at 63 Hz, half as long in each band above.
/// Hard band edges would ring for more than 2 s and hide the room.
pub fn rt60_bands(
    ir: &[f64],
    sample_rate: u32,
    centers_hz: &[f64],
) -> Result<Vec<Rt60Band>, AnalysisError> {
    if ir.is_empty() {
        return Err(AnalysisError::EmptyImpulseResponse);
    }
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(AnalysisError::InvalidSampleRate(sample_rate));
    }
    // Room for what the filter smears past both ends, so it does not wrap into the IR.
    let fft_size = fft::next_power_of_two((ir.len() * 2).max(2048));
    let nyquist = f64::from(sample_rate) * 0.5;
    let mut result = Vec::with_capacity(centers_hz.len());
    for center in centers_hz {
        if !center.is_finite() || *center <= 0.0 || *center >= nyquist {
            return Err(AnalysisError::InvalidFrequency(*center));
        }
        let low = center / std::f64::consts::SQRT_2;
        let high = center * std::f64::consts::SQRT_2;
        let mask: Vec<f64> = (0..=fft_size / 2)
            .map(|index| {
                let frequency = index as f64 * f64::from(sample_rate) / fft_size as f64;
                let detuning =
                    (frequency * frequency - center * center) / (frequency * (high - low));
                1.0 / (1.0 + detuning.powi(6)).sqrt()
            })
            .collect();
        let mut filtered = fft::apply_spectrum_mask(ir, fft_size, &mask)?;
        filtered.truncate(ir.len());
        let rt60 = rt60_from_ir(&filtered, sample_rate);
        result.push(Rt60Band {
            center_hz: *center,
            t20_s: rt60.and_then(|value| value.t20_s),
            t30_s: rt60.and_then(|value| value.t30_s),
            rt60_s: rt60.and_then(|value| value.rt60_s),
        });
    }
    Ok(result)
}
