use super::Fix;

/// Whether the live dot follows the mic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackingState {
    /// Recent fixes agree; the dot is reliable.
    Ok,
    /// Fixes are missing or rejected; the dot is a guess.
    Searching,
    /// No fix for too long; the dot is frozen until the next fix.
    Lost,
}

/// Settings for [`Tracker`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackerConfig {
    /// 1-sigma error of one fix on each axis, in metres.
    pub fix_sigma_m: f64,
    /// White-acceleration spectral density in m²/s³: how briskly a hand moves.
    pub accel_density: f64,
    /// Fixes further than this many sigmas from the prediction are ignored.
    pub gate_sigmas: f64,
    /// After this long without an accepted fix the dot is lost and the next
    /// fix restarts it.
    pub lost_after_s: f64,
    /// The dot is searching while its 1-sigma radius is above this, in metres.
    pub searching_radius_m: f64,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            fix_sigma_m: 0.03,
            accel_density: 0.5,
            gate_sigmas: 4.0,
            lost_after_s: 1.5,
            searching_radius_m: 0.15,
        }
    }
}

/// Smoothed position of the live dot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackState {
    /// Floor-plan x in metres.
    pub x_m: f64,
    /// Floor-plan y in metres.
    pub y_m: f64,
    /// 1-sigma radius in metres: sqrt of the summed x and y variances.
    pub uncertainty_m: f64,
    /// Tracking state.
    pub tracking: TrackingState,
}

/// Constant-velocity Kalman filter on one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    pos: f64,
    vel: f64,
    p00: f64,
    p01: f64,
    p11: f64,
}

impl Axis {
    fn new(pos: f64, sigma: f64) -> Self {
        Self {
            pos,
            vel: 0.0,
            p00: sigma * sigma,
            p01: 0.0,
            p11: 0.25,
        }
    }

    fn predict(&mut self, dt: f64, accel_density: f64) {
        self.pos += self.vel * dt;
        let p00 =
            self.p00 + dt * (2.0 * self.p01 + dt * self.p11) + accel_density * dt.powi(3) / 3.0;
        let p01 = self.p01 + dt * self.p11 + accel_density * dt * dt / 2.0;
        let p11 = self.p11 + accel_density * dt;
        self.p00 = p00;
        self.p01 = p01;
        self.p11 = p11;
    }

    fn update(&mut self, z: f64, r: f64) {
        let s = self.p00 + r;
        let k0 = self.p00 / s;
        let k1 = self.p01 / s;
        let innovation = z - self.pos;
        self.pos += k0 * innovation;
        self.vel += k1 * innovation;
        let (p00, p01, p11) = (self.p00, self.p01, self.p11);
        self.p00 = (1.0 - k0) * p00;
        self.p01 = (1.0 - k0) * p01;
        self.p11 = p11 - k1 * p01;
    }
}

/// Smooths fixes into the live dot.
#[derive(Clone, Debug, PartialEq)]
pub struct Tracker {
    config: TrackerConfig,
    axes: Option<[Axis; 2]>,
    since_fix_s: f64,
}

impl Tracker {
    /// A tracker with no position yet.
    pub fn new(config: TrackerConfig) -> Self {
        Self {
            config,
            axes: None,
            since_fix_s: 0.0,
        }
    }

    /// Advance by `dt_s` seconds and fold in `fix` if there is one. Returns
    /// `None` until the first fix.
    pub fn update(&mut self, dt_s: f64, fix: Option<Fix>) -> Option<TrackState> {
        let dt = if dt_s.is_finite() {
            dt_s.clamp(0.0, 10.0)
        } else {
            0.0
        };
        let config = self.config;
        let r = config.fix_sigma_m * config.fix_sigma_m;
        self.since_fix_s += dt;
        let lost = self.since_fix_s > config.lost_after_s;
        let restart = lost || self.axes.is_none();
        if let (true, Some(fix)) = (restart, fix) {
            self.axes = Some([
                Axis::new(fix.x, config.fix_sigma_m),
                Axis::new(fix.y, config.fix_sigma_m),
            ]);
            self.since_fix_s = 0.0;
        } else if let (false, Some(axes)) = (lost, self.axes.as_mut()) {
            for axis in axes.iter_mut() {
                axis.predict(dt, config.accel_density);
            }
            if let Some(fix) = fix {
                let sx = axes[0].p00 + r;
                let sy = axes[1].p00 + r;
                let ix = fix.x - axes[0].pos;
                let iy = fix.y - axes[1].pos;
                if (ix * ix / sx + iy * iy / sy).sqrt() <= config.gate_sigmas {
                    axes[0].update(fix.x, r);
                    axes[1].update(fix.y, r);
                    self.since_fix_s = 0.0;
                }
            }
        }
        let axes = self.axes.as_ref()?;
        let uncertainty_m = (axes[0].p00 + axes[1].p00).sqrt();
        let tracking = if self.since_fix_s > config.lost_after_s {
            TrackingState::Lost
        } else if uncertainty_m > config.searching_radius_m {
            TrackingState::Searching
        } else {
            TrackingState::Ok
        };
        Some(TrackState {
            x_m: axes[0].pos,
            y_m: axes[1].pos,
            uncertainty_m,
            tracking,
        })
    }
}
