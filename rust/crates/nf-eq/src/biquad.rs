//! Biquad coefficients, state and the complex helper used for responses.

use crate::FilterKind;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    pub(crate) fn process(&mut self, input: f64, c: &BiquadCoeffs) -> f64 {
        let output = c.b0 * input + self.z1;
        if !output.is_finite() {
            self.z1 = 0.0;
            self.z2 = 0.0;
            return 0.0;
        }
        self.z1 = flush_subnormal(c.b1 * input - c.a1 * output + self.z2);
        self.z2 = flush_subnormal(c.b2 * input - c.a2 * output);
        output
    }
}

#[inline]
pub(crate) fn flush_subnormal(value: f64) -> f64 {
    if value.is_subnormal() {
        0.0
    } else {
        value
    }
}

#[inline]
pub(crate) fn finalize_sample(value: f64) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let out = value as f32;
    if out.is_finite() && !out.is_subnormal() {
        out
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl BiquadCoeffs {
    pub fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    /// The filter in `old` whose memory this one can start from, or `None` when
    /// none is close enough and the memory must start empty.
    ///
    /// Memory fits the coefficients that made it. Other coefficients turn the
    /// mismatch into ringing at the new filter's poles, louder the closer they
    /// are to DC or Nyquist: treble memory in a bass filter is a thump tens of
    /// times the signal. The limit keeps that ringing under a quarter of the
    /// signal, below the build-up an empty start costs. Real-time safe.
    pub fn closest_memory<'a>(
        &self,
        old: impl Iterator<Item = (usize, &'a BiquadCoeffs)>,
    ) -> Option<usize> {
        const MAX_RINGING: f64 = 0.25;
        // Squared distance of the poles from DC and from Nyquist.
        let dc = 1.0 + self.a1 + self.a2;
        let nyquist = 1.0 - self.a1 + self.a2;
        let limit = MAX_RINGING * MAX_RINGING * dc.min(nyquist);
        old.map(|(index, old)| {
            let change = (self.b1 - old.b1)
                .abs()
                .max((self.b2 - old.b2).abs())
                .max((self.a1 - old.a1).abs())
                .max((self.a2 - old.a2).abs());
            (index, change * change)
        })
        .filter(|(_, change)| *change <= limit)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
    }

    /// RBJ cookbook coefficients. `q` is used for shelves as well as
    /// bells/passes; Equalizer APO's `LS`/`HS` also accept a Q.
    pub fn new(
        kind: FilterKind,
        sample_rate: f32,
        frequency_hz: f32,
        gain_db: f32,
        q: f32,
    ) -> Self {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Self::identity();
        }
        // Design and coefficients stay in f64. In f32, `1 - cos(w0)` at low
        // centres and high sample rates (for example 31 Hz at 96 kHz) loses
        // most of its significant digits, which left the 31 Hz peaking band
        // up to ~0.03 dB away from its RBJ response.
        let sample_rate = f64::from(sample_rate);
        let nyquist = sample_rate * 0.5;
        let frequency = f64::from(frequency_hz).clamp(1.0, (nyquist - 1.0).max(1.0));
        let w0 = 2.0 * std::f64::consts::PI * frequency / sample_rate;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let q = f64::from(q).clamp(0.1, 18.0);
        let alpha = sin_w0 / (2.0 * q);
        let a = 10.0_f64.powf(f64::from(gain_db) / 40.0);

        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let beta = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + beta),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - beta),
                    (a + 1.0) + (a - 1.0) * cos_w0 + beta,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - beta,
                )
            }
            FilterKind::HighShelf => {
                let beta = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + beta),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - beta),
                    (a + 1.0) - (a - 1.0) * cos_w0 + beta,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - beta,
                )
            }
            FilterKind::LowPass => (
                (1.0 - cos_w0) * 0.5,
                1.0 - cos_w0,
                (1.0 - cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::HighPass => (
                (1.0 + cos_w0) * 0.5,
                -(1.0 + cos_w0),
                (1.0 + cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::Notch => (
                1.0,
                -2.0 * cos_w0,
                1.0,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha),
            FilterKind::AllPass => (
                1.0 - alpha,
                -2.0 * cos_w0,
                1.0 + alpha,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
        };

        if a0.abs() < f64::EPSILON || !a0.is_finite() {
            return Self::identity();
        }
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// Magnitude response at `frequency_hz` in dB, evaluated at z = e^{-jw}.
    /// Evaluation is f64 so low-frequency shelves do not lose the near-
    /// cancellation between numerator and denominator to f32 precision.
    pub fn response_db(&self, frequency_hz: f32, sample_rate: f32) -> f32 {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return 0.0;
        }
        let w = 2.0 * std::f64::consts::PI * frequency_hz.clamp(1.0, sample_rate * 0.5) as f64
            / sample_rate as f64;
        let (sin_w, cos_w) = w.sin_cos();
        // z^-1 = cos(w) - j sin(w)
        let z1 = Complex::new(cos_w, -sin_w);
        let z2 = z1.mul(z1);
        let numerator = Complex::new(self.b0, 0.0)
            .add(z1.scale(self.b1))
            .add(z2.scale(self.b2));
        let denominator = Complex::new(1.0, 0.0)
            .add(z1.scale(self.a1))
            .add(z2.scale(self.a2));
        let magnitude = numerator.div(denominator).norm();
        if magnitude > 0.0 && magnitude.is_finite() {
            (20.0 * magnitude.log10()) as f32
        } else {
            -120.0
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    pub(crate) fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    pub(crate) fn add(self, other: Self) -> Self {
        Self::new(self.re + other.re, self.im + other.im)
    }
    pub(crate) fn scale(self, factor: f64) -> Self {
        Self::new(self.re * factor, self.im * factor)
    }
    pub(crate) fn mul(self, other: Self) -> Self {
        Self::new(
            self.re * other.re - self.im * other.im,
            self.re * other.im + self.im * other.re,
        )
    }
    pub(crate) fn div(self, other: Self) -> Self {
        let denominator = other.re * other.re + other.im * other.im;
        if denominator <= f64::MIN_POSITIVE {
            return Self::default();
        }
        Self::new(
            (self.re * other.re + self.im * other.im) / denominator,
            (self.im * other.re - self.re * other.im) / denominator,
        )
    }
    pub(crate) fn norm(self) -> f64 {
        (self.re * self.re + self.im * self.im).sqrt()
    }
}
