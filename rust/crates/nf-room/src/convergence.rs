//! Spatial convergence of the running average, used to stop measuring when
//! more spots would not change the correction.
//!
//! The average is a plain mean of dB values with no position input
//! (the positioning rules, rule R1).

/// Band whose change decides convergence, in Hz (inclusive).
pub const CONVERGENCE_BAND_HZ: (f64, f64) = (30.0, 300.0);
/// The average counts as settled when the newest spot moved it less than this.
pub const SETTLE_THRESHOLD_DB: f64 = 0.3;
/// Fewest spots before the average may count as settled.
pub const MIN_SPOTS: usize = 5;
/// Most spots the flow asks for.
pub const MAX_SPOTS: usize = 15;

/// Convergence after the newest capture.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Convergence {
    /// Number of captures.
    pub spots: usize,
    /// RMS change in dB over the band caused by the newest capture;
    /// `None` with fewer than two captures.
    pub change_db: Option<f64>,
    /// At least [`MIN_SPOTS`] captures and `change_db` below [`SETTLE_THRESHOLD_DB`].
    pub settled: bool,
    /// At least [`MAX_SPOTS`] captures.
    pub at_cap: bool,
}

/// Why convergence could not be computed.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ConvergenceError {
    /// The frequency grid has no point inside [`CONVERGENCE_BAND_HZ`].
    #[error("no frequency between 30 and 300 Hz")]
    NoBandPoints,
    /// A curve's length differs from the frequency grid.
    #[error("curve {index} has {len} points, expected {expected}")]
    LengthMismatch {
        /// Capture index.
        index: usize,
        /// Its length.
        len: usize,
        /// Grid length.
        expected: usize,
    },
    /// A frequency or level is not finite.
    #[error("non-finite value in the input")]
    NotFinite,
}

/// Convergence of the plain dB mean after the newest capture.
///
/// `curves[i][k]` is capture `i`'s level in dB at `frequencies_hz[k]`, in
/// capture order. The change is the RMS over in-band points of
/// `mean(all captures) - mean(all but the newest)`.
pub fn spatial_convergence(
    frequencies_hz: &[f64],
    curves: &[Vec<f64>],
) -> Result<Convergence, ConvergenceError> {
    if frequencies_hz.iter().any(|&f| !f.is_finite()) {
        return Err(ConvergenceError::NotFinite);
    }
    let band: Vec<usize> = (0..frequencies_hz.len())
        .filter(|&k| {
            frequencies_hz[k] >= CONVERGENCE_BAND_HZ.0 && frequencies_hz[k] <= CONVERGENCE_BAND_HZ.1
        })
        .collect();
    if band.is_empty() {
        return Err(ConvergenceError::NoBandPoints);
    }
    let expected = frequencies_hz.len();
    for (i, curve) in curves.iter().enumerate() {
        if curve.len() != expected {
            return Err(ConvergenceError::LengthMismatch {
                index: i,
                len: curve.len(),
                expected,
            });
        }
        if band.iter().any(|&k| !curve[k].is_finite()) {
            return Err(ConvergenceError::NotFinite);
        }
    }
    let n = curves.len();
    if n < 2 {
        return Ok(Convergence {
            spots: n,
            change_db: None,
            settled: false,
            at_cap: n >= MAX_SPOTS,
        });
    }
    let mut sum_sq = 0.0;
    for &k in &band {
        let mut sum_all = 0.0;
        for curve in curves {
            sum_all += curve[k];
        }
        let mut sum_prev = 0.0;
        for curve in &curves[..n - 1] {
            sum_prev += curve[k];
        }
        let mean_all = sum_all / n as f64;
        let mean_prev = sum_prev / (n - 1) as f64;
        let d = mean_all - mean_prev;
        sum_sq += d * d;
    }
    let change = (sum_sq / band.len() as f64).sqrt();
    Ok(Convergence {
        spots: n,
        change_db: Some(change),
        settled: n >= MIN_SPOTS && change < SETTLE_THRESHOLD_DB,
        at_cap: n >= MAX_SPOTS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 61 log-spaced frequencies from 20 Hz to 20 kHz.
    fn grid() -> Vec<f64> {
        (0..61)
            .map(|k| 20.0 * 1000f64.powf(k as f64 / 60.0))
            .collect()
    }

    /// `base(f) = 6.0 * (f / 100.0).log2().sin()`.
    fn base_curve(grid: &[f64]) -> Vec<f64> {
        grid.iter()
            .map(|&f| 6.0 * (f / 100.0).log2().sin())
            .collect()
    }

    /// One spot: `base(f) + sigma * u`, drawing a fresh `u` per frequency.
    fn next_spot(state: &mut u64, sigma: f64, base: &[f64]) -> Vec<f64> {
        base.iter()
            .map(|&b| {
                *state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let u = ((*state >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0;
                b + sigma * u
            })
            .collect()
    }

    #[test]
    fn identical_curves_settle_at_min_spots() {
        let g = grid();
        let four = vec![vec![6.0; 61]; 4];
        let c = spatial_convergence(&g, &four).unwrap();
        assert_eq!(c.change_db, Some(0.0));
        assert!(!c.settled);
        let five = vec![vec![6.0; 61]; 5];
        let c = spatial_convergence(&g, &five).unwrap();
        assert_eq!(c.change_db, Some(0.0));
        assert!(c.settled);
    }

    #[test]
    fn one_capture_has_no_change() {
        let g = grid();
        let one = vec![vec![0.0; 61]];
        let c = spatial_convergence(&g, &one).unwrap();
        assert_eq!(c.spots, 1);
        assert_eq!(c.change_db, None);
        assert!(!c.settled);
        let c = spatial_convergence(&g, &[]).unwrap();
        assert_eq!(c.spots, 0);
        assert_eq!(c.change_db, None);
    }

    #[test]
    fn only_the_band_counts() {
        let g = grid();
        let mut a = vec![0.0; 61];
        let mut b = vec![0.0; 61];
        for k in 0..61 {
            a[k] = k as f64;
            b[k] = if g[k] > 1000.0 { a[k] + 10.0 } else { a[k] };
        }
        let c = spatial_convergence(&g, &[a, b]).unwrap();
        assert_eq!(c.change_db, Some(0.0));
    }

    #[test]
    fn known_change_value() {
        let c = spatial_convergence(&[100.0], &[vec![0.0], vec![3.0]]).unwrap();
        assert!((c.change_db.unwrap() - 1.5).abs() < 1e-12);
    }

    #[test]
    fn small_spread_settles_large_spread_does_not() {
        let g = grid();
        let base = base_curve(&g);

        let mut state = 42u64;
        let mut curves: Vec<Vec<f64>> = Vec::new();
        for _ in 0..15 {
            curves.push(next_spot(&mut state, 1.0, &base));
        }
        let mut first_settled: Option<usize> = None;
        for n in 2..=15 {
            let c = spatial_convergence(&g, &curves[..n]).unwrap();
            if c.settled {
                first_settled = Some(n);
                break;
            }
        }
        let first = first_settled.expect("sigma 1.0 must settle by 15 spots");
        assert!(first <= 8, "settled at {first}, expected <= 8");

        let mut state = 42u64;
        let mut curves: Vec<Vec<f64>> = Vec::new();
        for _ in 0..15 {
            curves.push(next_spot(&mut state, 12.0, &base));
        }
        let c = spatial_convergence(&g, &curves).unwrap();
        assert!(!c.settled);
        assert!(c.at_cap);
    }

    #[test]
    fn errors() {
        let g = grid();
        let mut curves = vec![vec![0.0; 61], vec![0.0; 5]];
        let err = spatial_convergence(&g, &curves).unwrap_err();
        assert_eq!(
            err,
            ConvergenceError::LengthMismatch {
                index: 1,
                len: 5,
                expected: 61
            }
        );
        curves[0][10] = f64::NAN;
        curves[1] = vec![0.0; 61];
        let err = spatial_convergence(&g, &curves).unwrap_err();
        assert_eq!(err, ConvergenceError::NotFinite);
        let err = spatial_convergence(&[1000.0, 2000.0], &[]).unwrap_err();
        assert_eq!(err, ConvergenceError::NoBandPoints);
    }

    #[test]
    fn plain_mean_ignores_order_of_earlier_spots() {
        let g = grid();
        let base = base_curve(&g);
        let mut state = 42u64;
        let mut curves: Vec<Vec<f64>> = Vec::new();
        for _ in 0..6 {
            curves.push(next_spot(&mut state, 3.0, &base));
        }
        let before = spatial_convergence(&g, &curves).unwrap();
        let mut reversed = curves.clone();
        reversed[..5].reverse();
        let after = spatial_convergence(&g, &reversed).unwrap();
        let (a, b) = (before.change_db.unwrap(), after.change_db.unwrap());
        assert!((a - b).abs() < 1e-12, "{a} vs {b}");
    }
}
