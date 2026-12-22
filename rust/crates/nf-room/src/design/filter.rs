use super::{
    build_candidates, deviation_metrics, enforce_caps, narrow_null_mask, optimal_gain,
    refine_gains, squared_error, DesignError, DesignRequest, FilterDesign, RoomBand,
    DEFAULT_MAX_BANDS, SKIRT_BOOST_DB,
};

/// Fit peaking IIR bands to `target - measured` under the request's caps.
pub fn design_filter(request: &DesignRequest<'_>) -> Result<FilterDesign, DesignError> {
    let caps = request.caps;
    caps.validate()?;
    if !(8_000..=384_000).contains(&request.sample_rate) {
        return Err(DesignError::InvalidSampleRate(request.sample_rate));
    }
    let len = request.frequencies_hz.len();
    if len != request.measured_db.len() || len != request.target_db.len() {
        return Err(DesignError::MismatchedLengths {
            frequencies: len,
            measured: request.measured_db.len(),
            target: request.target_db.len(),
        });
    }
    if len < 8 {
        return Err(DesignError::TooFewPoints(len));
    }
    if request.frequencies_hz.windows(2).any(|pair| {
        !pair[0].is_finite() || !pair[1].is_finite() || pair[0] <= 0.0 || pair[1] <= pair[0]
    }) {
        return Err(DesignError::NonIncreasingFrequencies);
    }
    if request.measured_db.iter().any(|value| !value.is_finite())
        || request.target_db.iter().any(|value| !value.is_finite())
    {
        return Err(DesignError::NonFiniteResponse);
    }
    let nyquist = f64::from(request.sample_rate) * 0.5;
    let usable: Vec<usize> = (0..len)
        .filter(|index| {
            let hz = request.frequencies_hz[*index];
            hz >= caps.min_frequency_hz && hz <= caps.max_frequency_hz.min(nyquist * 0.95)
        })
        .collect();
    if usable.len() < 8 {
        return Err(DesignError::TooFewPoints(usable.len()));
    }
    let frequencies: Vec<f64> = usable
        .iter()
        .map(|index| request.frequencies_hz[*index])
        .collect();
    let measured: Vec<f64> = usable
        .iter()
        .map(|index| request.measured_db[*index])
        .collect();
    let target: Vec<f64> = usable
        .iter()
        .map(|index| request.target_db[*index])
        .collect();

    let null_mask = narrow_null_mask(
        &frequencies,
        &measured,
        caps.null_depth_db,
        caps.null_width_octaves,
    );

    // Total correction we are allowed to aim for. Clamping the goal first keeps
    // a single huge modal peak from dominating the fit.
    let goal: Vec<f64> = measured
        .iter()
        .zip(target.iter())
        .enumerate()
        .map(|(index, (measured, target))| {
            let mut value = (target - measured).clamp(-caps.max_cut_db, caps.max_boost_db);
            if null_mask[index] && value > 0.0 {
                value = 0.0;
            }
            value
        })
        .collect();

    // The most boost allowed at each frequency. Bands reach past the range
    // they are fitted to, so the frequencies outside it are watched as well.
    let outside = outside_range(caps.min_frequency_hz, caps.max_frequency_hz, nyquist);
    let max_boost_db: Vec<f64> = null_mask
        .iter()
        .map(|null| match null {
            true => SKIRT_BOOST_DB.min(caps.max_boost_db),
            false => caps.max_boost_db,
        })
        .chain(outside.iter().map(|_| SKIRT_BOOST_DB))
        .collect();
    let watched: Vec<f64> = frequencies.iter().copied().chain(outside).collect();

    let candidates =
        build_candidates(&watched, frequencies.len(), request.sample_rate, caps.max_q)?;
    if candidates.is_empty() {
        return Err(DesignError::TooFewPoints(frequencies.len()));
    }

    let mut selected: Vec<(usize, f64)> = Vec::new();
    let mut predicted = vec![0.0; watched.len()];
    let max_iterations = caps.max_bands.min(DEFAULT_MAX_BANDS);
    for _ in 0..max_iterations {
        let residual: Vec<f64> = goal
            .iter()
            .zip(predicted.iter())
            .map(|(goal, predicted)| goal - predicted)
            .collect();
        let mut best: Option<(usize, f64, f64)> = None; // candidate, gain, improvement
        for (candidate_index, candidate) in candidates.iter().enumerate() {
            if null_mask[candidate.frequency_index] {
                continue;
            }
            let gain = optimal_gain(&residual, &candidate.response);
            if gain.abs() < 0.05 {
                continue;
            }
            let gain = enforce_caps(&predicted, &candidate.response, gain, caps, &max_boost_db);
            if gain.abs() < 0.05 {
                continue;
            }
            let improvement = squared_error(&residual)
                - squared_error(
                    &residual
                        .iter()
                        .zip(candidate.response.iter())
                        .map(|(residual, response)| residual - gain * response)
                        .collect::<Vec<_>>(),
                );
            if improvement > 1e-6
                && best
                    .as_ref()
                    .is_none_or(|(_, _, best_improvement)| improvement > *best_improvement)
            {
                best = Some((candidate_index, gain, improvement));
            }
        }
        let Some((candidate_index, gain, _)) = best else {
            break;
        };
        let response = &candidates[candidate_index].response;
        for (slot, unit) in predicted.iter_mut().zip(response.iter()) {
            *slot += gain * unit;
        }
        selected.push((candidate_index, gain));
    }

    refine_gains(
        &mut selected,
        &candidates,
        &goal,
        &mut predicted,
        caps,
        &max_boost_db,
    );
    selected.retain(|(_, gain)| gain.abs() >= 0.05);

    let bands: Vec<RoomBand> = selected
        .iter()
        .map(|(candidate_index, gain)| {
            let candidate = &candidates[*candidate_index];
            RoomBand {
                frequency_hz: candidate.frequency_hz,
                gain_db: *gain,
                q: candidate.q,
            }
        })
        .collect();

    predicted.truncate(frequencies.len());
    let correction_db = predicted;
    let predicted_db: Vec<f64> = measured
        .iter()
        .zip(correction_db.iter())
        .map(|(measured, correction)| measured + correction)
        .collect();
    let deviation = deviation_metrics(&frequencies, &predicted_db, &target)?;
    let preamp_db = -correction_db
        .iter()
        .copied()
        .fold(0.0_f64, f64::max)
        .max(0.0);

    Ok(FilterDesign {
        bands,
        preamp_db,
        predicted_db,
        correction_db,
        deviation,
    })
}

/// Frequencies below and above a limited design range, 24 per octave from 20 Hz
/// to 20 kHz.
fn outside_range(min_hz: f64, max_hz: f64, nyquist: f64) -> Vec<f64> {
    let steps = || (0..).map(|step| 2.0_f64.powf(f64::from(step) / 24.0));
    let below = steps().map(|ratio| min_hz / ratio);
    let above = steps().map(|ratio| max_hz * ratio);
    below
        .take_while(|hz| *hz > 20.0)
        .chain(above.take_while(|hz| *hz < 20_000.0_f64.min(nyquist)))
        .collect()
}
