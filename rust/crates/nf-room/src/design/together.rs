//! All gains of a design fitted together.
//!
//! Chosen one at a time, the first wide band uses up what the limits allow at
//! the edge of the range, and every later boost near it is refused. Fitted
//! together, a small cut beside the edge makes room for the boost inside.

use super::filter::Task;
use super::{dot, residual, Candidate, PlacedBand};

/// What a band pays for its gain, as a share of its energy. Of two ways to the
/// same curve this takes the one with the smaller gains.
const GAIN_PRICE: f64 = 0.05;
/// How far a gain may go past what the room needs at the centre of its band, in
/// dB. Neighbours with large opposite gains would mostly cancel each other.
const PAST_NEED_DB: f64 = 2.0;
/// How far the real responses may stay past a limit, in dB.
const CLOSE_ENOUGH_DB: f64 = 0.02;

/// Choose up to the allowed number of bands and fit all their gains again after
/// each one. `None` when the gains do not settle inside the limits.
pub(crate) fn fit_together<'a>(task: &'a Task) -> Option<Vec<PlacedBand<'a>>> {
    let mut chosen: Vec<&Candidate> = Vec::new();
    let mut fit = Fit {
        gains: Vec::new(),
        response: vec![0.0; task.watched.len()],
        holding: Vec::new(),
    };
    while chosen.len() < task.caps.max_bands {
        let residual = residual(&task.goal, &fit.response);
        // What a little gain brings, less what the limits that hold now take.
        let use_of = |candidate: &Candidate| {
            let held: f64 = fit
                .holding
                .iter()
                .map(|(point, force)| force * candidate.response[*point])
                .sum();
            (dot(&residual, &candidate.response) - held).abs() / candidate.energy.sqrt()
        };
        let next = task
            .candidates
            .iter()
            .filter(|candidate| !chosen.iter().any(|taken| std::ptr::eq(*taken, *candidate)))
            .map(|candidate| (use_of(candidate), candidate))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        match next {
            Some((most, candidate)) if most > 1e-3 => chosen.push(candidate),
            _ => break,
        }
        let units: Vec<&[f64]> = chosen.iter().map(|band| &band.response[..]).collect();
        fit = best_gains(task, &chosen, &units)?;
    }
    // Fitted with the 1 dB responses so far; now with the real ones.
    for _ in 0..6 {
        let bands: Vec<PlacedBand> = chosen
            .iter()
            .zip(&fit.gains)
            .filter(|(_, gain)| gain.abs() >= 0.05)
            .map(|(candidate, gain)| task.place(candidate, *gain))
            .collect();
        let response = task.sum(&bands);
        let kept = response.iter().zip(&task.max_boost_db).all(|(db, most)| {
            *db <= most + CLOSE_ENOUGH_DB && *db >= -task.caps.max_cut_db - CLOSE_ENOUGH_DB
        });
        if kept {
            return Some(bands);
        }
        chosen = bands.iter().map(|band| band.candidate).collect();
        let units: Vec<Vec<f64>> = bands.iter().map(PlacedBand::unit).collect();
        let units: Vec<&[f64]> = units.iter().map(|unit| &unit[..]).collect();
        fit = best_gains(task, &chosen, &units)?;
    }
    None
}

pub(crate) struct Fit {
    pub(crate) gains: Vec<f64>,
    response: Vec<f64>,
    /// The watched points where a limit holds the fit back, and how strongly.
    holding: Vec<(usize, f64)>,
}

/// One side of a limit: on the summed response at a watched point, or on the
/// gain of a band. The sign is 1 for a highest and -1 for a lowest value.
#[derive(Clone, Copy)]
enum Limit {
    Response(usize, f64),
    Gain(usize, f64),
}

/// A limit that holds the gains back.
struct Holding {
    limit: Limit,
    slope: Vec<f64>,
    force: f64,
}

/// The gains that come closest to the goal inside all limits, where `units` are
/// the responses for each dB. This is the dual method of Goldfarb and Idnani:
/// start from the best gains without limits, take in the limit that is broken
/// most, let go of those that hold nothing back any more, and repeat.
pub(crate) fn best_gains(task: &Task, chosen: &[&Candidate], units: &[&[f64]]) -> Option<Fit> {
    let ranges: Vec<(f64, f64)> = chosen.iter().map(|band| gain_range(task, band)).collect();
    let designed = task.goal.len();
    let mut products: Vec<Vec<f64>> = units
        .iter()
        .map(|a| units.iter().map(|b| dot(&a[..designed], b)).collect())
        .collect();
    for (index, band) in chosen.iter().enumerate() {
        products[index][index] += GAIN_PRICE * band.energy;
    }
    let root = Cholesky::new(products)?;
    let wanted: Vec<f64> = units.iter().map(|unit| dot(&task.goal, unit)).collect();
    let mut gains = root.backward(root.forward(wanted));
    let mut holding: Vec<Holding> = Vec::new();
    // Rooms need up to about 40 steps.
    let mut steps = 0..400;
    loop {
        let mut response = vec![0.0; task.watched.len()];
        for (unit, gain) in units.iter().zip(&gains) {
            for (slot, db) in response.iter_mut().zip(*unit) {
                *slot += gain * db;
            }
        }
        let broken = most_broken(task, &response, &gains, &ranges);
        let Some((limit, mut excess)) = broken else {
            return Some(Fit {
                gains,
                response,
                holding: holding
                    .iter()
                    .filter_map(|held| match held.limit {
                        Limit::Response(point, sign) => Some((point, sign * held.force)),
                        Limit::Gain(..) => None,
                    })
                    .collect(),
            });
        };
        let slope = root.forward(match limit {
            Limit::Response(point, sign) => units.iter().map(|unit| sign * unit[point]).collect(),
            Limit::Gain(band, sign) => (0..units.len())
                .map(|index| if index == band { sign } else { 0.0 })
                .collect(),
        });
        let mut force = 0.0;
        loop {
            steps.next()?;
            // Move along the part of the slope that leaves the others in place.
            let shares = shares_of(&holding, &slope)?;
            let mut free = slope.clone();
            for (held, share) in holding.iter().zip(&shares) {
                for (slot, value) in free.iter_mut().zip(&held.slope) {
                    *slot -= share * value;
                }
            }
            let speed = dot(&free, &free);
            let arrive = match speed > 1e-10 * dot(&slope, &slope) {
                true => excess / speed,
                false => f64::INFINITY,
            };
            let (first, release) = holding
                .iter()
                .zip(&shares)
                .enumerate()
                .filter(|(_, (_, share))| **share > 1e-12)
                .map(|(index, (held, share))| (index, held.force / share))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, f64::INFINITY));
            let step = arrive.min(release);
            if !step.is_finite() {
                return None;
            }
            for (held, share) in holding.iter_mut().zip(&shares) {
                held.force -= step * share;
            }
            force += step;
            if arrive.is_finite() {
                excess -= step * speed;
                for (gain, change) in gains.iter_mut().zip(root.backward(free)) {
                    *gain -= step * change;
                }
            }
            if arrive <= release {
                break;
            }
            holding.remove(first);
        }
        holding.push(Holding {
            limit,
            slope,
            force,
        });
    }
}

/// The lowest and the highest gain a band may get.
pub(crate) fn gain_range(task: &Task, band: &Candidate) -> (f64, f64) {
    let need = task.goal[band.frequency_index];
    (
        (need.min(0.0) - PAST_NEED_DB).max(-task.caps.max_cut_db),
        (need.max(0.0) + PAST_NEED_DB).min(task.caps.max_boost_db),
    )
}

/// The limit that is broken most and by how many dB, or `None` when all hold.
fn most_broken(
    task: &Task,
    response: &[f64],
    gains: &[f64],
    ranges: &[(f64, f64)],
) -> Option<(Limit, f64)> {
    let mut worst = (Limit::Gain(0, 1.0), 1e-4);
    let mut check = |limit, excess| {
        if excess > worst.1 {
            worst = (limit, excess);
        }
    };
    for (point, (db, most)) in response.iter().zip(&task.max_boost_db).enumerate() {
        check(Limit::Response(point, 1.0), db - most);
        check(Limit::Response(point, -1.0), -task.caps.max_cut_db - db);
    }
    for (band, (gain, (low, high))) in gains.iter().zip(ranges).enumerate() {
        check(Limit::Gain(band, 1.0), gain - high);
        check(Limit::Gain(band, -1.0), low - gain);
    }
    (worst.1 > 1e-4).then_some(worst)
}

/// How much of each holding limit is in `slope`.
fn shares_of(holding: &[Holding], slope: &[f64]) -> Option<Vec<f64>> {
    let products = holding
        .iter()
        .map(|a| holding.iter().map(|b| dot(&a.slope, &b.slope)).collect())
        .collect();
    let root = Cholesky::new(products)?;
    let wanted = holding.iter().map(|held| dot(&held.slope, slope)).collect();
    Some(root.backward(root.forward(wanted)))
}

/// The lower triangle whose product with its transpose is the given matrix.
struct Cholesky(Vec<Vec<f64>>);

impl Cholesky {
    /// `None` unless the symmetric matrix is positive definite.
    fn new(mut matrix: Vec<Vec<f64>>) -> Option<Self> {
        for row in 0..matrix.len() {
            for column in 0..=row {
                let known = dot(&matrix[row][..column], &matrix[column][..column]);
                let rest = matrix[row][column] - known;
                matrix[row][column] = if row > column {
                    rest / matrix[column][column]
                } else if rest > 0.0 {
                    rest.sqrt()
                } else {
                    return None;
                };
            }
        }
        Some(Self(matrix))
    }

    fn forward(&self, mut values: Vec<f64>) -> Vec<f64> {
        for row in 0..values.len() {
            let known = dot(&self.0[row][..row], &values[..row]);
            values[row] = (values[row] - known) / self.0[row][row];
        }
        values
    }

    fn backward(&self, mut values: Vec<f64>) -> Vec<f64> {
        for row in (0..values.len()).rev() {
            values[row] /= self.0[row][row];
            for column in 0..row {
                values[column] -= self.0[row][column] * values[row];
            }
        }
        values
    }
}
