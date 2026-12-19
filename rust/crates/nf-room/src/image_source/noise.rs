use super::RoomError;
use std::f64::consts::PI;

/// Additive white Gaussian noise at a requested in-band SNR.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseSpec {
    /// Signal-to-noise ratio in dB, relative to the RMS of the clean signal.
    pub snr_db: f64,
    /// Deterministic seed.
    pub seed: u64,
}

impl NoiseSpec {
    /// Construct and validate a noise specification.
    pub fn new(snr_db: f64, seed: u64) -> Result<Self, RoomError> {
        if !snr_db.is_finite() || !(-40.0..=160.0).contains(&snr_db) {
            return Err(RoomError::InvalidSnr(snr_db));
        }
        Ok(Self { snr_db, seed })
    }
}

/// Add deterministic white Gaussian noise to `signal` at `snr_db` relative to
/// its RMS.
pub fn add_white_noise(signal: &[f64], snr_db: f64, seed: u64) -> Result<Vec<f64>, RoomError> {
    if !snr_db.is_finite() || !(-40.0..=160.0).contains(&snr_db) {
        return Err(RoomError::InvalidSnr(snr_db));
    }
    if signal.is_empty() {
        return Err(RoomError::EmptyExcitation);
    }
    let power = signal.iter().map(|sample| sample * sample).sum::<f64>() / signal.len() as f64;
    if power <= 0.0 {
        return Ok(signal.to_vec());
    }
    let noise_power = power / 10.0_f64.powf(snr_db / 10.0);
    let sigma = noise_power.sqrt();
    let mut rng = Lcg::new(seed);
    let mut output = signal.to_vec();
    for sample in &mut output {
        *sample += sigma * rng.standard_normal();
    }
    Ok(output)
}

/// Minimal deterministic 64-bit LCG and Box-Muller transform. No external RNG
/// dependency and no platform-dependent seeding.
struct Lcg {
    state: u64,
    spare: Option<f64>,
}

impl Lcg {
    fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_mul(6364136223846793005).wrapping_add(1),
            spare: None,
        }
    }

    fn next_f64(&mut self) -> f64 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        // Use the high 53 bits, then map into (0, 1) to avoid log(0).
        let bits = self.state >> 11;
        (bits as f64 + 0.5) / (1_u64 << 53) as f64
    }

    fn standard_normal(&mut self) -> f64 {
        if let Some(value) = self.spare.take() {
            return value;
        }
        let u1 = self.next_f64();
        let u2 = self.next_f64();
        let radius = (-2.0 * u1.ln()).sqrt();
        let angle = 2.0 * PI * u2;
        self.spare = Some(radius * angle.sin());
        radius * angle.cos()
    }
}
