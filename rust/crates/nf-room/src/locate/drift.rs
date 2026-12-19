/// Running sums for one group of evenly timed clicks, relative to its first click.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct DriftGroup {
    origin: (f64, f64),
    n: f64,
    st: f64,
    sa: f64,
    stt: f64,
    sta: f64,
}

/// Estimates how fast the capture clock runs against playback.
///
/// Feed it clicks that should arrive evenly timed: a still mic hearing one
/// speaker, such as the grille step or a still capture spot. Each group keeps
/// its own offset; only the slope is pooled across groups.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DriftEstimator {
    groups: Vec<(u32, DriftGroup)>,
}

impl DriftEstimator {
    /// An estimator with no clicks.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one click: when it was scheduled (playback samples) and where it
    /// arrived (capture samples). Non-finite values are ignored.
    pub fn add(&mut self, group: u32, scheduled_sample: f64, arrival_sample: f64) {
        if !scheduled_sample.is_finite() || !arrival_sample.is_finite() {
            return;
        }
        let index = match self.groups.iter().position(|(id, _)| *id == group) {
            Some(index) => index,
            None => {
                self.groups.push((
                    group,
                    DriftGroup {
                        origin: (scheduled_sample, arrival_sample),
                        ..DriftGroup::default()
                    },
                ));
                self.groups.len() - 1
            }
        };
        let sums = &mut self.groups[index].1;
        let t = scheduled_sample - sums.origin.0;
        let a = arrival_sample - sums.origin.1;
        sums.n += 1.0;
        sums.st += t;
        sums.sa += a;
        sums.stt += t * t;
        sums.sta += t * a;
    }

    /// Capture samples per playback sample. `None` until groups with at least
    /// two clicks hold three clicks in all, or when the estimate is more than
    /// 1000 ppm from 1.
    pub fn clock_ratio(&self) -> Option<f64> {
        let mut sxx = 0.0;
        let mut sxy = 0.0;
        let mut points = 0.0;
        for (_, sums) in &self.groups {
            if sums.n < 2.0 {
                continue;
            }
            sxx += sums.stt - sums.st * sums.st / sums.n;
            sxy += sums.sta - sums.st * sums.sa / sums.n;
            points += sums.n;
        }
        if points < 3.0 || sxx <= 0.0 {
            return None;
        }
        let ratio = sxy / sxx;
        (ratio.is_finite() && (ratio - 1.0).abs() <= 1e-3).then_some(ratio)
    }

    /// Clock drift in parts per million; positive when the capture clock runs fast.
    pub fn drift_ppm(&self) -> Option<f64> {
        self.clock_ratio().map(|ratio| (ratio - 1.0) * 1e6)
    }
}
