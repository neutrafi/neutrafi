use super::{
    build_candidates, deviation_metrics, dot, enforce_caps, fit_together, predicted_correction_db,
    refine_gains, residual, smeared_nulls, Candidate, DesignError, DesignRequest, FilterCaps,
    FilterDesign, PlacedBand, RoomBand, SKIRT_BOOST_DB,
};

/// What the bands have to do, and the bands there are to choose from.
pub(crate) struct Task {
    /// The wanted correction at the design points, in dB.
    pub(crate) goal: Vec<f64>,
    /// The design points, followed by the other frequencies where limits hold.
    pub(crate) watched: Vec<f64>,
    /// The most boost allowed at each watched frequency.
    pub(crate) max_boost_db: Vec<f64>,
    pub(crate) candidates: Vec<Candidate>,
    pub(crate) caps: FilterCaps,
    pub(crate) sample_rate: u32,
}

impl Task {
    pub(crate) fn place<'a>(&self, candidate: &'a Candidate, gain_db: f64) -> PlacedBand<'a> {
        PlacedBand::new(candidate, gain_db, self.sample_rate, &self.watched)
    }

    /// The summed response of the bands at the watched frequencies.
    pub(crate) fn sum(&self, bands: &[PlacedBand]) -> Vec<f64> {
        let mut sum = vec![0.0; self.watched.len()];
        for band in bands {
            band.add_to(&mut sum, 1.0);
        }
        sum
    }
}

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

    let nulls = match request.nulls {
        Some(nulls) => nulls.to_vec(),
        None => smeared_nulls(request.frequencies_hz, request.measured_db, &caps),
    };
    let in_null = |hz: f64| nulls.iter().any(|(low, high)| (*low..=*high).contains(&hz));

    // Total correction we are allowed to aim for. Clamping the goal first keeps
    // a single huge modal peak from dominating the fit.
    let goal: Vec<f64> = measured
        .iter()
        .zip(target.iter())
        .zip(&frequencies)
        .map(|((measured, target), hz)| {
            let mut value = (target - measured).clamp(-caps.max_cut_db, caps.max_boost_db);
            if in_null(*hz) && value > 0.0 {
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
    let null_ends = nulls.iter().flat_map(|(low, high)| [*low, *high]);
    let ends = null_ends.chain([min_hz, max_hz]);
    let checks = check_frequencies(frequencies[0].max(20.0), ends, nyquist);
    let max_boost_db: Vec<f64> = frequencies
        .iter()
        .map(|hz| boost_limit(in_null(*hz)))
        .chain(
            checks
                .iter()
                .map(|hz| boost_limit(in_null(*hz) || *hz <= min_hz || *hz >= max_hz)),
        )
        .collect();
    let watched: Vec<f64> = frequencies.iter().copied().chain(checks).collect();

    let mut candidates =
        build_candidates(&watched, frequencies.len(), request.sample_rate, caps.max_q)?;
    if candidates.is_empty() {
        return Err(DesignError::TooFewPoints(frequencies.len()));
    }
    // A band in a null would fill it.
    candidates.retain(|candidate| !in_null(candidate.frequency_hz));
    let task = Task {
        goal,
        watched,
        max_boost_db,
        candidates,
        caps,
        sample_rate: request.sample_rate,
    };

    // The bands of a fit, their correction and how far that ends up from the
    // target.
    let result = |placed: Vec<PlacedBand>| {
        let bands: Vec<RoomBand> = placed
            .iter()
            .filter(|band| band.gain_db.abs() >= 0.05)
            .map(|band| RoomBand {
                frequency_hz: band.candidate.frequency_hz,
                gain_db: band.gain_db,
                q: band.candidate.q,
            })
            .collect();
        let correction_db = predicted_correction_db(&bands, task.sample_rate, &frequencies)?;
        let off: f64 = (measured.iter().zip(&target).zip(&correction_db))
            .map(|((measured, target), correction)| (measured + correction - target).powi(2))
            .sum();
        Ok::<_, DesignError>((off, bands, correction_db))
    };
    let mut best = result(fit_one_by_one(&task))?;
    if let Some(placed) = fit_together(&task) {
        let together = result(placed)?;
        if together.0 < best.0 {
            best = together;
        }
    }
    let (_, bands, correction_db) = best;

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

/// Choose the most useful band, give it the best gain the limits still allow, and
/// repeat; then fit each gain again with the others in place.
fn fit_one_by_one(task: &Task) -> Vec<PlacedBand<'_>> {
    let mut selected: Vec<PlacedBand> = Vec::new();
    let mut predicted = vec![0.0; task.watched.len()];
    for _ in 0..task.caps.max_bands {
        let residual = residual(&task.goal, &predicted);
        let allowed = |unit: &[f64], gain| {
            enforce_caps(&predicted, unit, gain, task.caps, &task.max_boost_db)
        };
        let mut best: Option<(&Candidate, f64)> = None;
        let mut most = 1e-6; // the improvement of the best one
        for candidate in &task.candidates {
            let fit = dot(&residual, &candidate.response);
            let gain = fit / candidate.energy;
            // The limits can only make a band less useful than it is here.
            if gain.abs() < 0.05 || gain * fit <= most {
                continue;
            }
            let gain = allowed(&candidate.response, gain);
            let improvement = gain * (2.0 * fit - gain * candidate.energy);
            if gain.abs() >= 0.05 && improvement > most {
                best = Some((candidate, gain));
                most = improvement;
            }
        }
        let Some((candidate, gain)) = best else {
            break;
        };
        let gain = allowed(&task.place(candidate, gain).unit(), gain);
        if gain == 0.0 {
            break;
        }
        let band = task.place(candidate, gain);
        band.add_to(&mut predicted, 1.0);
        selected.push(band);
    }
    refine_gains(
        &mut selected,
        &task.goal,
        &mut predicted,
        task.caps,
        &task.max_boost_db,
        task.sample_rate,
        &task.watched,
    );
    selected
}

/// Frequencies where the limits are checked besides the design points: 96 per
/// octave from 5 Hz to half the sample rate, and the `ends` of every range that
/// has a limit of its own. Band centres are 1/12 octave apart from `centre_hz`
/// on, so each of them is one of these.
fn check_frequencies(centre_hz: f64, ends: impl Iterator<Item = f64>, nyquist: f64) -> Vec<f64> {
    let (low, high) = (5.0, nyquist);
    let step = |hz: f64| (96.0 * (hz / centre_hz).log2()) as i32;
    (step(low)..=step(high))
        .map(|step| centre_hz * 2.0_f64.powf(f64::from(step) / 96.0))
        .chain(ends)
        .filter(|hz| *hz > low && *hz < high)
        .collect()
}
