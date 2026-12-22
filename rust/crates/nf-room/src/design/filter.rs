use super::{
    build_candidates, deviation_metrics, dot, enforce_caps, narrow_null_mask,
    predicted_correction_db, refine_gains, residual, Candidate, DesignError, DesignRequest,
    FilterDesign, PlacedBand, RoomBand, DEFAULT_MAX_BANDS, SKIRT_BOOST_DB,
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

    // The most boost allowed at each frequency. Bands peak between the design
    // points and reach past the range, so other frequencies are watched as well.
    let (min_hz, max_hz) = (caps.min_frequency_hz, caps.max_frequency_hz);
    let boost_limit = |protected: bool| match protected {
        true => SKIRT_BOOST_DB.min(caps.max_boost_db),
        false => caps.max_boost_db,
    };
    let checks = check_frequencies(frequencies[0].max(20.0), min_hz, max_hz, nyquist);
    let max_boost_db: Vec<f64> = null_mask
        .iter()
        .map(|null| boost_limit(*null))
        .chain(checks.iter().map(|hz| {
            let next = frequencies.partition_point(|point| point < hz);
            let in_null =
                (1..frequencies.len()).contains(&next) && null_mask[next - 1] && null_mask[next];
            boost_limit(in_null || *hz <= min_hz || *hz >= max_hz)
        }))
        .collect();
    let watched: Vec<f64> = frequencies.iter().copied().chain(checks).collect();

    let candidates =
        build_candidates(&watched, frequencies.len(), request.sample_rate, caps.max_q)?;
    if candidates.is_empty() {
        return Err(DesignError::TooFewPoints(frequencies.len()));
    }

    let mut selected: Vec<PlacedBand> = Vec::new();
    let mut predicted = vec![0.0; watched.len()];
    let max_iterations = caps.max_bands.min(DEFAULT_MAX_BANDS);
    for _ in 0..max_iterations {
        let residual = residual(&goal, &predicted);
        let mut best: Option<(&Candidate, f64)> = None;
        let mut most = 1e-6; // the improvement of the best one
        for candidate in &candidates {
            if null_mask[candidate.frequency_index] {
                continue;
            }
            let fit = dot(&residual, &candidate.response);
            let gain = fit / candidate.energy;
            // The limits can only make a band less useful than it is here.
            if gain.abs() < 0.05 || gain * fit <= most {
                continue;
            }
            let gain = enforce_caps(&predicted, &candidate.response, gain, caps, &max_boost_db);
            let improvement = gain * (2.0 * fit - gain * candidate.energy);
            if gain.abs() >= 0.05 && improvement > most {
                best = Some((candidate, gain));
                most = improvement;
            }
        }
        let Some((candidate, gain)) = best else {
            break;
        };
        let place = |gain| PlacedBand::new(candidate, gain, request.sample_rate, &watched);
        let gain = enforce_caps(&predicted, &place(gain).unit(), gain, caps, &max_boost_db);
        if gain == 0.0 {
            break;
        }
        let band = place(gain);
        band.add_to(&mut predicted, 1.0);
        selected.push(band);
    }

    refine_gains(
        &mut selected,
        &goal,
        &mut predicted,
        caps,
        &max_boost_db,
        request.sample_rate,
        &watched,
    );

    let bands: Vec<RoomBand> = selected
        .iter()
        .filter(|band| band.gain_db.abs() >= 0.05)
        .map(|band| RoomBand {
            frequency_hz: band.candidate.frequency_hz,
            gain_db: band.gain_db,
            q: band.candidate.q,
        })
        .collect();

    let correction_db = predicted_correction_db(&bands, request.sample_rate, &frequencies)?;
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

/// Frequencies where the limits are checked besides the design points: 96 per
/// octave from 20 Hz to 20 kHz, and both ends of the design range. Band centres
/// are 1/12 octave apart from `centre_hz` on, so each of them is one of these.
fn check_frequencies(centre_hz: f64, min_hz: f64, max_hz: f64, nyquist: f64) -> Vec<f64> {
    let (low, high) = (20.0, 20_000.0_f64.min(nyquist));
    let step = |hz: f64| (96.0 * (hz / centre_hz).log2()) as i32;
    (step(low)..=step(high))
        .map(|step| centre_hz * 2.0_f64.powf(f64::from(step) / 96.0))
        .chain([min_hz, max_hz])
        .filter(|hz| *hz > low && *hz < high)
        .collect()
}
