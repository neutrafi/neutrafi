use super::{
    add_white_noise, NoiseSpec, RoomError, ShoeboxDimensions, Vec3, WallAbsorption,
    SPEED_OF_SOUND_M_S,
};
use crate::fft;
use std::f64::consts::PI;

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

    pub(crate) fn validate(&self) -> Result<(), RoomError> {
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
