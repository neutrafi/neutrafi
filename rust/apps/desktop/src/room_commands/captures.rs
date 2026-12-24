//! Per-position analysis of live survey captures and its command.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Minimum impulse-response length accepted from a live capture.
const MIN_CAPTURE_SAMPLES: usize = 256;

pub(super) fn capture_error(error: CaptureStoreError) -> RoomCommandError {
    RoomCommandError::new(error.code(), error.to_string())
}

fn average_curves(curves: &[&Vec<RoomPoint>]) -> Option<Vec<RoomPoint>> {
    let first = curves.first()?;
    let count = curves.len() as f64;
    Some(
        first
            .iter()
            .enumerate()
            .map(|(index, point)| RoomPoint {
                hz: point.hz,
                db: curves.iter().map(|curve| curve[index].db).sum::<f64>() / count,
            })
            .collect(),
    )
}

/// Left minus right, averaged over the spots measured on both speakers. `values`
/// has one for each capture.
fn left_minus_right(resolved: &[ResolvedCapture], values: &[Option<f64>]) -> Option<f64> {
    let of = |channel: CaptureChannel| {
        resolved
            .iter()
            .zip(values)
            .filter(move |(capture, _)| capture.summary.channel == channel)
    };
    let differences: Vec<f64> = of(CaptureChannel::Left)
        .filter_map(|(left, value)| {
            let (_, other) = of(CaptureChannel::Right)
                .find(|(right, _)| right.summary.point_id == left.summary.point_id)?;
            Some((*value)? - (*other)?)
        })
        .collect();
    (!differences.is_empty()).then(|| differences.iter().sum::<f64>() / differences.len() as f64)
}

fn mean_level(resolved: &[ResolvedCapture], indices: &[usize]) -> Option<f64> {
    if indices.is_empty() {
        return None;
    }
    let sum: f64 = indices
        .iter()
        .map(|index| resolved[*index].summary.level_db)
        .sum();
    Some(sum / indices.len() as f64)
}

fn mean_delay(resolved: &[ResolvedCapture], indices: &[usize]) -> Option<f64> {
    let mut values = indices
        .iter()
        .filter_map(|index| resolved[*index].summary.direct_delay_ms);
    let first = values.next()?;
    let (sum, count) = values.fold((first, 1usize), |(sum, count), value| {
        (sum + value, count + 1)
    });
    Some(sum / count as f64)
}

fn channel_summary(
    channel: &str,
    resolved: &[ResolvedCapture],
    curves: &[Vec<RoomPoint>],
    fine_curves: &[Vec<RoomPoint>],
    indices: &[usize],
) -> Option<RoomChannelSummary> {
    if indices.is_empty() {
        return None;
    }
    let borrowed: Vec<&Vec<RoomPoint>> = indices.iter().map(|index| &curves[*index]).collect();
    let magnitude = average_curves(&borrowed)?;
    let fine: Vec<&Vec<RoomPoint>> = indices.iter().map(|index| &fine_curves[*index]).collect();
    let nulls = find_nulls(&average_curves(&fine)?);
    let mut points: Vec<&str> = indices
        .iter()
        .map(|index| resolved[*index].summary.point_id.as_str())
        .collect();
    points.sort_unstable();
    points.dedup();
    let spots = points
        .iter()
        .filter_map(|id| {
            let at_spot: Vec<&Vec<RoomPoint>> = indices
                .iter()
                .filter(|index| resolved[**index].summary.point_id == *id)
                .map(|index| &curves[*index])
                .collect();
            Some(RoomSpotCurve {
                point_id: (*id).to_string(),
                magnitude: average_curves(&at_spot)?,
            })
        })
        .collect();
    let first = &resolved[indices[0]].summary;
    Some(RoomChannelSummary {
        channel: channel.to_string(),
        magnitude,
        nulls: Some(nulls),
        level_db: mean_level(resolved, indices),
        direct_delay_ms: mean_delay(resolved, indices),
        snr_db: first.snr_db,
        rt60_s: first.rt60_s,
        points: points.len(),
        spots,
    })
}

fn capture_ref(capture: &ResolvedCapture) -> RoomCaptureRef {
    let summary = &capture.summary;
    RoomCaptureRef {
        handle: summary.handle.clone(),
        point_id: summary.point_id.clone(),
        label: summary.label.clone(),
        channel: summary.channel.as_str().to_string(),
        sample_rate: summary.sample_rate,
        direct_delay_ms: summary.direct_delay_ms,
        snr_db: summary.snr_db,
        rt60_s: summary.rt60_s,
        level_db: summary.level_db,
        clipped: summary.clipped,
        drift_ppm: summary.drift_ppm,
        drift_warning: summary.drift_warning.clone(),
    }
}

/// Analyse the impulse responses captured at each listening position.
///
/// Handles are resolved from the desktop capture store, so no audio crosses
/// IPC. The reported magnitude averages every position; per-channel curves are
/// reported separately so design and verify can show L and R. The first
/// capture is the timing reference for direct delay, RT60 and SNR.
///
/// `mic_text` is the calibration file of the mic that recorded the captures;
/// its response is taken out of every curve. `earlier_mic_texts` holds, by
/// handle, the files of captures made before that mic replaced another.
pub(super) fn analyze_captures_blocking(
    store: &CaptureStore,
    survey_id: &str,
    handles: &[String],
    mic_text: Option<&str>,
    earlier_mic_texts: &HashMap<String, Option<String>>,
) -> Result<RoomAnalysis, RoomCommandError> {
    if handles.is_empty() {
        return Err(RoomCommandError::new(
            "room.analyze.empty",
            "no measurement captures were provided",
        ));
    }
    let parse_mic = |text: Option<&str>| {
        text.map(MicCalibration::parse)
            .transpose()
            .map_err(mic_error)
    };
    let mic = parse_mic(mic_text)?;
    let earlier_mics = earlier_mic_texts
        .iter()
        .map(|(handle, text)| Ok((handle, parse_mic(text.as_deref())?)))
        .collect::<Result<HashMap<_, _>, RoomCommandError>>()?;
    let resolved = store.resolve(survey_id, handles).map_err(capture_error)?;
    let sample_rate = resolved[0].summary.sample_rate;
    let mut analyses = Vec::with_capacity(resolved.len());
    let mut curves = Vec::with_capacity(resolved.len());
    let mut fine_curves = Vec::with_capacity(resolved.len());
    for (handle, capture) in handles.iter().zip(&resolved) {
        if capture.summary.sample_rate != sample_rate {
            return Err(RoomCommandError::new(
                "room.analyze.sample_rate",
                format!(
                    "capture {} uses {} Hz; every point must share one sample rate",
                    capture.summary.label, capture.summary.sample_rate
                ),
            ));
        }
        if capture.samples.len() < MIN_CAPTURE_SAMPLES {
            return Err(RoomCommandError::new(
                "room.analyze.capture",
                format!(
                    "capture {} has {} samples; need at least {MIN_CAPTURE_SAMPLES}",
                    capture.summary.label,
                    capture.samples.len()
                ),
            ));
        }
        let analysis = analyze(&capture.samples, sample_rate)
            .map_err(|error| RoomCommandError::new("room.analyze.capture", error.to_string()))?;
        let mut curve = smoothed_spectrum(&analysis.magnitude)?;
        if let Some(mic) = earlier_mics.get(handle).unwrap_or(&mic) {
            for point in &mut curve {
                // Outside the file's range the mic counts as flat.
                point.db += mic.correction_db(point.hz).unwrap_or(0.0);
            }
            normalize_curve(&mut curve)?;
        }
        curves.push(curve);
        // Only for its dips, which are far narrower than any slope of a mic.
        fine_curves.push(fine_spectrum(&analysis.magnitude)?);
        analyses.push(analysis);
    }
    let left_indices: Vec<usize> = resolved
        .iter()
        .enumerate()
        .filter(|(_, capture)| {
            matches!(
                capture.summary.channel,
                CaptureChannel::Left | CaptureChannel::Both
            )
        })
        .map(|(index, _)| index)
        .collect();
    let right_indices: Vec<usize> = resolved
        .iter()
        .enumerate()
        .filter(|(_, capture)| {
            matches!(
                capture.summary.channel,
                CaptureChannel::Right | CaptureChannel::Both
            )
        })
        .map(|(index, _)| index)
        .collect();
    let summed = resolved
        .iter()
        .all(|capture| capture.summary.channel == CaptureChannel::Both);
    let left = channel_summary(
        if summed { "summed" } else { "left" },
        &resolved,
        &curves,
        &fine_curves,
        &left_indices,
    );
    let right = channel_summary(
        if summed { "summed" } else { "right" },
        &resolved,
        &curves,
        &fine_curves,
        &right_indices,
    );
    // Summed captures do not contain independent channel levels or delays.
    let levels: Vec<Option<f64>> = (analyses.iter())
        .map(|analysis| analysis.magnitude.reference_db())
        .collect();
    let level_match_db = left_minus_right(&resolved, &levels);
    let delays: Vec<Option<f64>> = (resolved.iter())
        .map(|capture| capture.summary.direct_delay_ms)
        .collect();
    let delay_match_ms = left_minus_right(&resolved, &delays);
    let mut position_ids: Vec<&str> = resolved
        .iter()
        .map(|capture| capture.summary.point_id.as_str())
        .collect();
    position_ids.sort_unstable();
    position_ids.dedup();
    let channels = RoomChannelAnalysis {
        left: left.clone(),
        right: right.clone(),
        level_match_db,
        delay_match_ms,
        positions: position_ids.len(),
    };
    let frequencies: Vec<f64> = curves[0].iter().map(|point| point.hz).collect();
    // Spatial convergence of the plain dB mean, one curve per spot in the
    // order spots were first captured. Each speaker is captured separately at
    // a spot, so its captures are averaged first; a spot is not a capture. A
    // grid without the 30-300 Hz band simply reports none.
    let mut spot_order: Vec<&str> = Vec::new();
    for capture in &resolved {
        let id = capture.summary.point_id.as_str();
        if !spot_order.contains(&id) {
            spot_order.push(id);
        }
    }
    let spot_curves: Vec<Vec<f64>> = spot_order
        .iter()
        .map(|&id| {
            let members: Vec<&Vec<RoomPoint>> = resolved
                .iter()
                .zip(&curves)
                .filter(|(capture, _)| capture.summary.point_id == id)
                .map(|(_, curve)| curve)
                .collect();
            (0..frequencies.len())
                .map(|k| {
                    members.iter().map(|curve| curve[k].db).sum::<f64>() / members.len() as f64
                })
                .collect()
        })
        .collect();
    let convergence = nf_room::spatial_convergence(&frequencies, &spot_curves).ok();
    let magnitude = match (&left, &right) {
        (Some(left), Some(right)) => frequencies
            .iter()
            .enumerate()
            .map(|(index, hz)| RoomPoint {
                hz: *hz,
                db: (left.magnitude[index].db + right.magnitude[index].db) / 2.0,
            })
            .collect(),
        (Some(left), None) => left.magnitude.clone(),
        (None, Some(right)) => right.magnitude.clone(),
        (None, None) => {
            return Err(RoomCommandError::new(
                "room.analyze.capture",
                "the captures had no left or right channel",
            ))
        }
    };
    let nulls = match (&left, &right) {
        (Some(_), Some(_)) if !summed => None,
        (Some(only), _) | (_, Some(only)) => only.nulls.clone(),
        (None, None) => None,
    };
    let seat = &resolved[0];
    let seat_analysis = &analyses[0];
    let bands = rt60_bands(&seat.samples, sample_rate, &RT60_CENTERS_HZ)
        .map_err(|error| RoomCommandError::new("room.analyze.capture", error.to_string()))?;
    let rt60_bands = bands
        .into_iter()
        .map(|band| RoomRt60Band {
            center_hz: band.center_hz,
            t20_s: band.t20_s,
            t30_s: band.t30_s,
            rt60_s: band.rt60_s,
        })
        .collect();
    let modes = detect_modes(&magnitude);
    let mut labels: Vec<String> = Vec::new();
    for capture in &resolved {
        if !labels.iter().any(|label| label == &capture.summary.label) {
            labels.push(capture.summary.label.clone());
        }
    }
    let positions = position_ids.len();
    let mut notes = Vec::new();
    if positions == 1 {
        notes.push("Only one spot is measured, so the bass is less certain.".to_string());
    } else {
        notes.push(format!("The curve is the average of {positions} spots."));
    }
    if let Some(level_match_db) = level_match_db {
        notes.push(format!(
            "Level difference: {level_match_db:+.1} dB (left minus right)."
        ));
    }
    if let Some(delay_match_ms) = delay_match_ms {
        notes.push(format!(
            "Arrival difference: {delay_match_ms:+.2} ms (left minus right)."
        ));
    }
    if let (Some(left), Some(right)) = (&left, &right) {
        if left.points != right.points {
            notes.push(format!(
                "Left is measured at {} spots, right at {}.",
                left.points, right.points
            ));
        }
    }
    notes.push(format!("RT60 is from the spot {}.", seat.summary.label));
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: survey_id.to_string(),
        captures: resolved.iter().map(capture_ref).collect(),
        channels: Some(channels),
        convergence,
        kind: "measured".to_string(),
        source: format!("Measured: {}", labels.join(", ")),
        sample_rate,
        direct_delay_samples: seat
            .summary
            .direct_delay_ms
            .map(|delay| delay * f64::from(sample_rate) / 1_000.0),
        direct_delay_ms: seat.summary.direct_delay_ms,
        direct: Some(RoomDirect {
            peak_index: seat_analysis.direct.peak_index,
            delay_samples: seat_analysis.direct.delay_samples,
            onset_index: seat_analysis.direct.onset_index,
            peak_db: seat_analysis.direct.peak_db,
        }),
        snr_db: seat_analysis.snr_db,
        rt60: seat_analysis.rt60.map(|rt60| RoomRt60 {
            t20_s: rt60.t20_s,
            t30_s: rt60.t30_s,
            rt60_s: rt60.rt60_s,
        }),
        rt60_bands,
        magnitude,
        nulls,
        modes,
        ir_available: true,
        notes,
    };
    lock_cache()?.insert(CachedAnalysis {
        sample_rate,
        samples: seat.samples.clone(),
        right_samples: None,
        summary: summary.clone(),
    });
    Ok(summary)
}

/// Analyse the impulse responses captured at each listening position.
///
/// The UI passes opaque handles from the desktop capture store; no IR crosses
/// IPC. Live measurement positions are averaged with the same `nf-room` path a
/// WAV import uses, and the returned analysis is cached so design, save and
/// verify can reference it by id.
#[tauri::command]
pub async fn room_analyze_captures(
    app: AppHandle,
    survey_id: String,
    handles: Vec<String>,
    mic_text: Option<String>,
    earlier_mic_texts: HashMap<String, Option<String>>,
) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        analyze_captures_blocking(
            &state.captures,
            &survey_id,
            &handles,
            mic_text.as_deref(),
            &earlier_mic_texts,
        )
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Release every IR a cancelled or completed survey left in the capture store.
#[tauri::command]
pub fn room_release_survey(app: AppHandle, survey_id: String) -> Result<usize, RoomCommandError> {
    app.state::<AppState>()
        .captures
        .delete_survey(&survey_id)
        .map_err(|e| RoomCommandError::new("io", e.to_string()))
}
