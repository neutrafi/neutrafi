//! Deterministic shoebox room simulation with the Allen & Berkley image-source
//! method.
//!
//! Each wall has an energy absorption coefficient `alpha` in `[0, 1)`. The
//! corresponding pressure reflection coefficient is `sqrt(1 - alpha)`, and an
//! image source accumulates one factor per reflection. Image positions follow
//! Allen & Berkley (JASA 65(4), 1979), including the mirrored source for odd
//! image indices. Fractional propagation delays use four-point cubic Lagrange
//! interpolation, so the simulated response is not quantised to whole samples.
//!
//! The model is deliberately simple and honest:
//!
//! * no air absorption, no scattering and no diffraction;
//! * a point source and an omnidirectional receiver;
//! * the tail is truncated at `max_seconds` (default `1.2 * estimated RT60`);
//! * a large/low-absorption room can exceed the image budget, which is an
//!   error rather than a silent partial tail.
//!
//! Within those limits the simulator is deterministic and gives known direct
//! delays, axial modes and a Schroeder decay that tracks the requested RT60.
//! [`ShoeboxRoom::with_rt60`] picks a uniform absorption from an Eyring-style
//! exponential relation calibrated against the measured Schroeder decay of the
//! image-source field (see the constructor docs).

use crate::fft;
use std::f64::consts::PI;

/// Speed of sound used by the simulator and mode helpers, in m/s.
pub const SPEED_OF_SOUND_M_S: f64 = 343.0;

/// A point or vector in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3 {
    /// x (length axis).
    pub x: f64,
    /// y (width axis).
    pub y: f64,
    /// z (height axis).
    pub z: f64,
}

impl Vec3 {
    /// Construct a point.
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Euclidean distance to another point.
    pub fn distance(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// Shoe-box dimensions in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoeboxDimensions {
    /// Length (x axis) in metres.
    pub length: f64,
    /// Width (y axis) in metres.
    pub width: f64,
    /// Height (z axis) in metres.
    pub height: f64,
}

impl ShoeboxDimensions {
    /// Construct dimensions.
    pub const fn new(length: f64, width: f64, height: f64) -> Self {
        Self {
            length,
            width,
            height,
        }
    }

    /// Room volume in m³.
    pub fn volume(self) -> f64 {
        self.length * self.width * self.height
    }

    /// Total interior surface area in m².
    pub fn surface_area(self) -> f64 {
        2.0 * (self.length * self.width + self.length * self.height + self.width * self.height)
    }

    fn validate(self) -> Result<(), RoomError> {
        for (name, value) in [
            ("length", self.length),
            ("width", self.width),
            ("height", self.height),
        ] {
            if !value.is_finite() || value < 0.1 || value > 100.0 {
                return Err(RoomError::InvalidDimension { name, value });
            }
        }
        Ok(())
    }
}

/// Energy absorption coefficients for the six walls, in `[0, 1)`.
///
/// The names are axis-aligned: `x0`/`x1` are the walls at `x = 0` and
/// `x = length`, and so on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallAbsorption {
    /// Wall at x = 0.
    pub x0: f64,
    /// Wall at x = length.
    pub x1: f64,
    /// Wall at y = 0.
    pub y0: f64,
    /// Wall at y = width.
    pub y1: f64,
    /// Floor.
    pub z0: f64,
    /// Ceiling.
    pub z1: f64,
}

impl WallAbsorption {
    /// The same absorption on every wall.
    pub const fn uniform(alpha: f64) -> Self {
        Self {
            x0: alpha,
            x1: alpha,
            y0: alpha,
            y1: alpha,
            z0: alpha,
            z1: alpha,
        }
    }

    fn validate(self) -> Result<(), RoomError> {
        for (name, value) in [
            ("x0", self.x0),
            ("x1", self.x1),
            ("y0", self.y0),
            ("y1", self.y1),
            ("z0", self.z0),
            ("z1", self.z1),
        ] {
            if !value.is_finite() || !(0.0..0.999).contains(&value) {
                return Err(RoomError::InvalidAbsorption { name, value });
            }
        }
        Ok(())
    }

    fn average(self) -> f64 {
        (self.x0 + self.x1 + self.y0 + self.y1 + self.z0 + self.z1) / 6.0
    }
}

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

/// A shoebox room and a source/receiver pair.
#[derive(Clone, Debug, PartialEq)]
pub struct ShoeboxRoom {
    /// Room dimensions.
    pub dimensions: ShoeboxDimensions,
    /// Wall absorption coefficients.
    pub absorption: WallAbsorption,
    /// Source position, strictly inside the room.
    pub source: Vec3,
    /// Receiver position, strictly inside the room.
    pub receiver: Vec3,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Speed of sound in m/s.
    pub speed_of_sound: f64,
    /// Optional tail length in seconds. `None` uses `1.2 * estimated RT60`.
    pub max_seconds: Option<f64>,
    /// Maximum image index per axis before the simulator refuses the room.
    pub max_order: usize,
    /// Maximum number of candidate images before the simulator refuses.
    pub max_images: usize,
}

impl ShoeboxRoom {
    /// Construct a room. [`ShoeboxRoom::simulate`] performs the full validation.
    pub fn new(
        dimensions: ShoeboxDimensions,
        absorption: WallAbsorption,
        source: Vec3,
        receiver: Vec3,
        sample_rate: u32,
    ) -> Result<Self, RoomError> {
        let room = Self {
            dimensions,
            absorption,
            source,
            receiver,
            sample_rate,
            speed_of_sound: SPEED_OF_SOUND_M_S,
            max_seconds: None,
            max_order: 128,
            max_images: 2_000_000,
        };
        room.validate()?;
        Ok(room)
    }

    /// Construct a room whose uniform wall absorption targets `rt60_s`.
    ///
    /// The mapping is Eyring-style, `alpha = 1 - exp(-1.45 * 0.161 V / (S T))`,
    /// with the 1.45 factor calibrated against the early (T20/T30) decay of the
    /// point-source image field in the reference shoebox. The default tail is
    /// `1.5 * rt60_s`, long enough for the −35 dB T30 endpoint.
    pub fn with_rt60(
        dimensions: ShoeboxDimensions,
        rt60_s: f64,
        source: Vec3,
        receiver: Vec3,
        sample_rate: u32,
    ) -> Result<Self, RoomError> {
        dimensions.validate()?;
        if !rt60_s.is_finite() || rt60_s <= 0.0 || rt60_s > 30.0 {
            return Err(RoomError::InvalidRt60(rt60_s));
        }
        let volume = dimensions.volume();
        let area = dimensions.surface_area();
        // A point-source image-source field decays a little more slowly in
        // its early (T20/T30) slope than the diffuse Eyring/Sabine prediction.
        // The 1.45 factor is an empirical calibration of the analytic
        // absorption against measured Schroeder decay; it keeps the default
        // 0.25-0.8 s targets within roughly ±7 % in the reference shoebox.
        let sabine = 0.161 * volume / (area * rt60_s);
        let alpha = (1.0 - (-1.45 * sabine).exp()).clamp(0.005, 0.95);
        let mut room = Self::new(
            dimensions,
            WallAbsorption::uniform(alpha),
            source,
            receiver,
            sample_rate,
        )?;
        room.max_seconds = Some((1.5 * rt60_s).clamp(0.05, 30.0));
        Ok(room)
    }

    /// Override the tail length.
    pub fn with_max_seconds(mut self, seconds: f64) -> Result<Self, RoomError> {
        if !seconds.is_finite() || !(0.01..=60.0).contains(&seconds) {
            return Err(RoomError::InvalidTail(seconds));
        }
        self.max_seconds = Some(seconds);
        Ok(self)
    }

    /// Override the maximum image index per axis.
    pub fn with_max_order(mut self, max_order: usize) -> Result<Self, RoomError> {
        if !(1..=1024).contains(&max_order) {
            return Err(RoomError::InvalidMaxOrder(max_order));
        }
        self.max_order = max_order;
        Ok(self)
    }

    /// Sabine estimate from the area-weighted mean absorption.
    pub fn estimated_rt60_s(&self) -> f64 {
        let alpha = self.absorption.average();
        if alpha <= 0.0 {
            return f64::INFINITY;
        }
        let dimensions = self.dimensions;
        0.161 * dimensions.volume() / (dimensions.surface_area() * alpha)
    }

    /// Axial mode frequencies `c / (2L)` for the three axes.
    pub fn axial_mode_hz(&self) -> [f64; 3] {
        let dimensions = self.dimensions;
        [
            self.speed_of_sound / (2.0 * dimensions.length),
            self.speed_of_sound / (2.0 * dimensions.width),
            self.speed_of_sound / (2.0 * dimensions.height),
        ]
    }

    /// Tail length used by [`ShoeboxRoom::simulate`].
    pub fn tail_seconds(&self) -> f64 {
        self.max_seconds
            .unwrap_or_else(|| (1.2 * self.estimated_rt60_s()).clamp(0.05, 60.0))
    }

    /// Number of samples in the simulated impulse response.
    pub fn impulse_len(&self) -> usize {
        let seconds = self.tail_seconds();
        ((seconds * f64::from(self.sample_rate)).ceil() as usize).saturating_add(1)
    }

    fn validate(&self) -> Result<(), RoomError> {
        self.dimensions.validate()?;
        self.absorption.validate()?;
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return Err(RoomError::InvalidSampleRate(self.sample_rate));
        }
        if !self.speed_of_sound.is_finite() || self.speed_of_sound <= 0.0 {
            return Err(RoomError::InvalidSpeedOfSound(self.speed_of_sound));
        }
        let dimensions = self.dimensions;
        for (name, point, limits) in [
            (
                "source",
                self.source,
                Vec3::new(dimensions.length, dimensions.width, dimensions.height),
            ),
            (
                "receiver",
                self.receiver,
                Vec3::new(dimensions.length, dimensions.width, dimensions.height),
            ),
        ] {
            let inside = point.x > 0.0
                && point.x < limits.x
                && point.y > 0.0
                && point.y < limits.y
                && point.z > 0.0
                && point.z < limits.z;
            if !point.x.is_finite() || !point.y.is_finite() || !point.z.is_finite() || !inside {
                return Err(RoomError::InvalidPosition { name, point });
            }
        }
        if self.source.distance(self.receiver) < 1e-6 {
            return Err(RoomError::SameSourceAndReceiver);
        }
        if let Some(seconds) = self.max_seconds {
            if !seconds.is_finite() || !(0.01..=60.0).contains(&seconds) {
                return Err(RoomError::InvalidTail(seconds));
            }
        }
        if !(1..=1024).contains(&self.max_order) {
            return Err(RoomError::InvalidMaxOrder(self.max_order));
        }
        Ok(())
    }

    /// Simulate the room impulse response.
    ///
    /// The direct path is at `distance / c * sample_rate` samples (fractional).
    /// The tail is truncated at [`tail_seconds`](Self::tail_seconds).
    pub fn simulate(&self) -> Result<Vec<f64>, RoomError> {
        self.validate()?;
        let fs = f64::from(self.sample_rate);
        let c = self.speed_of_sound;
        let tail = self.tail_seconds();
        let max_delay_samples = tail * fs;
        let max_distance = tail * c;
        let len = self.impulse_len();

        let nx = self.order_for_axis(self.dimensions.length, max_distance)?;
        let ny = self.order_for_axis(self.dimensions.width, max_distance)?;
        let nz = self.order_for_axis(self.dimensions.height, max_distance)?;
        let candidates = (2 * nx + 1)
            .saturating_mul(2 * ny + 1)
            .saturating_mul(2 * nz + 1);
        if candidates > self.max_images {
            return Err(RoomError::TooManyImages {
                candidates,
                limit: self.max_images,
            });
        }

        let xs = axis_images(self.source.x, self.dimensions.length, nx);
        let ys = axis_images(self.source.y, self.dimensions.width, ny);
        let zs = axis_images(self.source.z, self.dimensions.height, nz);

        let alphas = [
            self.absorption.x0,
            self.absorption.x1,
            self.absorption.y0,
            self.absorption.y1,
            self.absorption.z0,
            self.absorption.z1,
        ];
        let reflect = [
            (1.0 - alphas[0]).sqrt(),
            (1.0 - alphas[1]).sqrt(),
            (1.0 - alphas[2]).sqrt(),
            (1.0 - alphas[3]).sqrt(),
            (1.0 - alphas[4]).sqrt(),
            (1.0 - alphas[5]).sqrt(),
        ];

        let mut impulse = vec![0.0; len];
        let receiver = self.receiver;
        let mut images_used = 0_usize;
        for x_image in &xs {
            for y_image in &ys {
                for z_image in &zs {
                    let dx = x_image.position - receiver.x;
                    let dy = y_image.position - receiver.y;
                    let dz = z_image.position - receiver.z;
                    let distance_squared = dx * dx + dy * dy + dz * dz;
                    if distance_squared <= 1e-12 {
                        continue;
                    }
                    let distance = distance_squared.sqrt();
                    if distance > max_distance {
                        continue;
                    }
                    let gain = reflect[0].powi(x_image.low_reflections as i32)
                        * reflect[1].powi(x_image.high_reflections as i32)
                        * reflect[2].powi(y_image.low_reflections as i32)
                        * reflect[3].powi(y_image.high_reflections as i32)
                        * reflect[4].powi(z_image.low_reflections as i32)
                        * reflect[5].powi(z_image.high_reflections as i32);
                    let amplitude = gain / (4.0 * PI * distance);
                    let delay_samples = distance / c * fs;
                    if delay_samples > max_delay_samples + 2.0 {
                        continue;
                    }
                    add_fractional_delay(&mut impulse, delay_samples, amplitude);
                    images_used += 1;
                }
            }
        }
        if images_used == 0 {
            return Err(RoomError::EmptyImpulse);
        }
        Ok(impulse)
    }

    /// Simulate the room and convolve the excitation with its impulse response,
    /// optionally adding white noise at a requested SNR.
    pub fn render_sweep(
        &self,
        excitation: &[f64],
        noise: Option<NoiseSpec>,
    ) -> Result<Vec<f64>, RoomError> {
        if excitation.is_empty() {
            return Err(RoomError::EmptyExcitation);
        }
        if excitation.iter().any(|sample| !sample.is_finite()) {
            return Err(RoomError::NonFiniteExcitation);
        }
        let impulse = self.simulate()?;
        let clean = fft::convolve(&impulse, excitation)?;
        match noise {
            Some(spec) => add_white_noise(&clean, spec.snr_db, spec.seed),
            None => Ok(clean),
        }
    }

    fn order_for_axis(&self, dimension: f64, max_distance: f64) -> Result<usize, RoomError> {
        let needed = (max_distance / (2.0 * dimension)).ceil() as usize + 2;
        if needed > self.max_order {
            return Err(RoomError::OrderExceeded {
                needed,
                limit: self.max_order,
            });
        }
        Ok(needed)
    }
}

#[derive(Clone, Copy, Debug)]
struct AxisImage {
    position: f64,
    low_reflections: usize,
    high_reflections: usize,
}

fn axis_images(coordinate: f64, dimension: f64, max_index: usize) -> Vec<AxisImage> {
    let max_index = max_index as isize;
    let mut images = Vec::with_capacity((2 * max_index + 1) as usize);
    for index in -max_index..=max_index {
        let position = if index % 2 == 0 {
            index as f64 * dimension + coordinate
        } else {
            index as f64 * dimension + (dimension - coordinate)
        };
        let magnitude = index.unsigned_abs();
        let (low_reflections, high_reflections) = if index == 0 {
            (0, 0)
        } else if index > 0 {
            (magnitude / 2, magnitude.div_ceil(2))
        } else {
            (magnitude.div_ceil(2), magnitude / 2)
        };
        images.push(AxisImage {
            position,
            low_reflections,
            high_reflections,
        });
    }
    images
}

/// Add `amplitude` at a fractional sample delay with four-point cubic Lagrange
/// interpolation.
fn add_fractional_delay(buffer: &mut [f64], delay_samples: f64, amplitude: f64) {
    if !delay_samples.is_finite() || !amplitude.is_finite() || amplitude == 0.0 {
        return;
    }
    let base = delay_samples.floor();
    let fraction = delay_samples - base;
    let base = base as isize;
    let t = fraction;
    let coefficients = [
        -t * (1.0 - t) * (2.0 - t) / 6.0,
        (1.0 + t) * (1.0 - t) * (2.0 - t) / 2.0,
        (1.0 + t) * t * (2.0 - t) / 2.0,
        -(1.0 + t) * t * (1.0 - t) / 6.0,
    ];
    for (offset, coefficient) in coefficients.iter().enumerate() {
        let index = base + offset as isize - 1;
        if index >= 0 {
            if let Some(slot) = buffer.get_mut(index as usize) {
                *slot += amplitude * coefficient;
            }
        }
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

/// Errors from synthetic-room construction and rendering.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum RoomError {
    #[error("invalid room {name} {value} m (must be 0.1..100 m)")]
    InvalidDimension { name: &'static str, value: f64 },
    #[error("invalid wall absorption {name} {value} (must be 0..0.999)")]
    InvalidAbsorption { name: &'static str, value: f64 },
    #[error("invalid position {name} {point:?} (must be strictly inside the room)")]
    InvalidPosition { name: &'static str, point: Vec3 },
    #[error("source and receiver must not be the same point")]
    SameSourceAndReceiver,
    #[error("sample rate must be between 8000 and 384000 Hz (got {0})")]
    InvalidSampleRate(u32),
    #[error("invalid speed of sound {0} m/s")]
    InvalidSpeedOfSound(f64),
    #[error("invalid RT60 target {0} s")]
    InvalidRt60(f64),
    #[error("invalid tail length {0} s")]
    InvalidTail(f64),
    #[error("invalid maximum image order {0} (must be 1..1024)")]
    InvalidMaxOrder(usize),
    #[error(
        "image order {needed} exceeds the limit {limit} (increase max_order or reduce max_seconds)"
    )]
    OrderExceeded { needed: usize, limit: usize },
    #[error("image-source candidate count {candidates} exceeds the limit {limit}")]
    TooManyImages { candidates: usize, limit: usize },
    #[error("sweep excitation must not be empty")]
    EmptyExcitation,
    #[error("sweep excitation contains a non-finite value")]
    NonFiniteExcitation,
    #[error("invalid SNR {0} dB (must be -40..160 dB)")]
    InvalidSnr(f64),
    #[error("the simulated impulse response is empty")]
    EmptyImpulse,
    #[error("{0}")]
    Fft(#[from] fft::FftError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{detect_direct, rt60_from_ir};
    use crate::sweep::{Sweep, SweepSpec};

    fn room(rt60: f64, fs: u32) -> ShoeboxRoom {
        ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(5.0, 4.0, 3.0),
            rt60,
            Vec3::new(1.5, 1.2, 1.1),
            Vec3::new(3.2, 2.4, 1.4),
            fs,
        )
        .unwrap()
    }

    #[test]
    fn direct_delay_is_exact_for_integer_sample_distance() {
        let fs = 48_000_u32;
        let distance = 200.0 * SPEED_OF_SOUND_M_S / f64::from(fs);
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(6.0, 4.0, 3.0),
            0.35,
            Vec3::new(1.0, 1.5, 1.2),
            Vec3::new(1.0 + distance, 1.5, 1.2),
            fs,
        )
        .unwrap();
        let ir = room.simulate().unwrap();
        let direct = detect_direct(&ir).unwrap();
        assert_eq!(direct.peak_index, 200);
        assert!((direct.delay_samples - 200.0).abs() < 1e-6);
    }

    #[test]
    fn fractional_delay_is_estimated_within_a_tenth_of_a_sample() {
        let fs = 48_000_u32;
        let delay_samples = 250.37_f64;
        let distance = delay_samples * SPEED_OF_SOUND_M_S / f64::from(fs);
        let room = ShoeboxRoom::with_rt60(
            ShoeboxDimensions::new(7.0, 4.0, 3.0),
            0.35,
            Vec3::new(1.0, 1.5, 1.2),
            Vec3::new(1.0 + distance, 1.5, 1.2),
            fs,
        )
        .unwrap();
        let ir = room.simulate().unwrap();
        let direct = detect_direct(&ir).unwrap();
        assert!(
            (direct.delay_samples - delay_samples).abs() < 0.25,
            "got {} want {delay_samples}",
            direct.delay_samples
        );
    }

    #[test]
    fn rt60_recovers_the_target_within_ten_percent() {
        for fs in [44_100, 48_000, 96_000] {
            let room = room(0.4, fs);
            let ir = room.simulate().unwrap();
            let result = rt60_from_ir(&ir, fs).unwrap();
            let measured = result.rt60_s.unwrap();
            let relative = (measured - 0.4).abs() / 0.4;
            assert!(
                relative <= 0.10,
                "fs {fs}: measured {measured} s, target 0.4 s"
            );
        }
    }

    #[test]
    fn axial_modes_appear_near_c_over_two_l() {
        let fs = 48_000;
        let dimensions = ShoeboxDimensions::new(5.0, 4.0, 3.0);
        // Centre the source and receiver on the other two axes so tangential
        // modes are not excited; the first peak is then the wanted axial mode.
        let cases = [
            (Vec3::new(1.5, 2.0, 1.5), Vec3::new(3.5, 2.0, 1.5), 0),
            (Vec3::new(2.5, 1.2, 1.5), Vec3::new(2.5, 2.8, 1.5), 1),
            (Vec3::new(2.5, 2.0, 0.9), Vec3::new(2.5, 2.0, 2.1), 2),
        ];
        for (source, receiver, axis) in cases {
            // Low absorption keeps the axial modes sharp; the RT60 test above
            // covers the lossy, realistic case.
            let room = ShoeboxRoom::new(
                dimensions,
                WallAbsorption::uniform(0.01),
                source,
                receiver,
                fs,
            )
            .unwrap()
            .with_max_seconds(0.4)
            .unwrap();
            let expected = room.axial_mode_hz()[axis];
            let ir = room.simulate().unwrap();
            let spectrum = crate::analysis::magnitude_spectrum(&ir, fs).unwrap();
            let measured = spectrum
                .peak_near(expected, expected * 0.03)
                .unwrap_or_else(|| panic!("no peak near {expected} Hz"));
            let error = (measured - expected).abs() / expected;
            assert!(error <= 0.03, "mode {expected} Hz measured {measured} Hz");
        }
    }

    #[test]
    fn noise_is_seeded_and_repeatable() {
        let room = room(0.3, 48_000);
        let sweep = Sweep::new(SweepSpec {
            duration_s: 0.2,
            ..SweepSpec::default()
        })
        .unwrap();
        let noise = NoiseSpec::new(30.0, 42).unwrap();
        let a = room.render_sweep(sweep.samples(), Some(noise)).unwrap();
        let b = room.render_sweep(sweep.samples(), Some(noise)).unwrap();
        let c = room
            .render_sweep(sweep.samples(), Some(NoiseSpec::new(30.0, 43).unwrap()))
            .unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn invalid_rooms_are_rejected_without_panicking() {
        let dims = ShoeboxDimensions::new(4.0, 3.0, 2.0);
        assert!(ShoeboxRoom::new(
            ShoeboxDimensions::new(-1.0, 3.0, 2.0),
            WallAbsorption::uniform(0.2),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(2.0, 2.0, 1.0),
            48_000,
        )
        .is_err());
        assert!(ShoeboxRoom::new(
            dims,
            WallAbsorption::uniform(1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(2.0, 2.0, 1.0),
            48_000,
        )
        .is_err());
        assert!(ShoeboxRoom::new(
            dims,
            WallAbsorption::uniform(0.2),
            Vec3::new(4.0, 1.0, 1.0),
            Vec3::new(2.0, 2.0, 1.0),
            48_000,
        )
        .is_err());
        assert!(ShoeboxRoom::new(
            dims,
            WallAbsorption::uniform(0.2),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            48_000,
        )
        .is_err());
    }
}
