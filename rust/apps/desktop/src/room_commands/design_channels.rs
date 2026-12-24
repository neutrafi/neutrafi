//! Per-channel correction design: band fitting and the predicted response.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The curves of the first spot, which is the main seat.
fn seat_curves(analysis: &RoomAnalysis) -> Option<RoomSeatCurves> {
    let point_id = &analysis.captures.first()?.point_id;
    let channels = analysis.channels.as_ref()?;
    let curve = |channel: &Option<RoomChannelSummary>| {
        let spots = &channel.as_ref()?.spots;
        let spot = spots.iter().find(|spot| spot.point_id == *point_id)?;
        Some(spot.magnitude.clone())
    };
    Some(RoomSeatCurves {
        point_id: point_id.clone(),
        left: curve(&channels.left),
        right: curve(&channels.right),
    })
}

pub(super) fn design_from_input_with(
    input: DesignInput,
    options: DesignOptions,
) -> Result<RoomDesignResult, RoomCommandError> {
    let DesignOptions {
        target,
        caps,
        correct_level,
        align_arrival,
        room_target,
        fit_magnitude,
        channel_selection,
    } = options;
    let DesignInput {
        analysis_id,
        sample_rate,
        mut points,
        mut analysis,
    } = input;
    // Rooms saved by older versions have 0 dB at 1 kHz. A curve without that
    // frequency has no level of its own to go by and is taken as it is.
    let _ = normalize_curve(&mut points);
    let channels = analysis
        .as_mut()
        .and_then(|summary| summary.channels.as_mut());
    for channel in channels
        .into_iter()
        .flat_map(|c| [&mut c.left, &mut c.right])
        .flatten()
    {
        let _ = normalize_curve(&mut channel.magnitude);
        for spot in &mut channel.spots {
            let _ = normalize_curve(&mut spot.magnitude);
        }
    }
    let seat = analysis.as_ref().and_then(seat_curves);
    let caps_input = caps.unwrap_or_default();
    if !caps_input.amount.is_finite() || !(0.1..=1.0).contains(&caps_input.amount) {
        return Err(RoomCommandError::new(
            "room.design.caps",
            format!(
                "amount must be between 0.1 and 1 (got {})",
                caps_input.amount
            ),
        ));
    }
    if !caps_input.min_hz.is_finite()
        || !caps_input.max_hz.is_finite()
        || caps_input.min_hz < 20.0
        || caps_input.max_hz > 20_000.0
        || caps_input.min_hz >= caps_input.max_hz
    {
        return Err(RoomCommandError::new(
            "room.design.caps",
            format!(
                "range must be from below to between 20 and 20000 Hz (got {} to {} Hz)",
                caps_input.min_hz, caps_input.max_hz
            ),
        ));
    }
    let resolved_caps = caps_input.resolved();
    if points.len() < 8 {
        return Err(RoomCommandError::new(
            "room.design",
            format!("need at least 8 magnitude points (got {})", points.len()),
        ));
    }
    if points.windows(2).any(|pair| pair[1].hz <= pair[0].hz) {
        return Err(RoomCommandError::new(
            "room.design",
            "magnitude frequencies must be strictly increasing",
        ));
    }
    target
        .validate()
        .map_err(|error| RoomCommandError::new("room.design.target", error.to_string()))?;
    // A finished correction is not designed toward a target.
    let room_target = match room_target.filter(|_| !fit_magnitude) {
        Some(mut room_target) => {
            room_target
                .validate()
                .map_err(|error| RoomCommandError::new("room.design.target", error.to_string()))?;
            if room_target.preset == RoomTargetPreset::RoomAdaptive {
                let measured: Vec<(f64, f64)> =
                    points.iter().map(|point| (point.hz, point.db)).collect();
                room_target.adaptive_slope_db_per_oct = fit_adaptive_slope(&measured);
            }
            Some(room_target)
        }
        None => None,
    };
    // Night follows the listening volume in the live Correction stage, so the
    // fixed filters are designed without it.
    let without_night = room_target.clone().map(|spec| RoomTargetSpec {
        night_amount: 0.0,
        ..spec
    });
    let target_curve = centred(move |hz: f64| match &without_night {
        Some(spec) => spec.response_db(hz),
        None => room_target_db(&target, hz),
    });

    let per_channel = analysis.as_ref().and_then(|summary| {
        let channels = summary.channels.as_ref()?;
        let left = channels.left.as_ref()?;
        let right = channels.right.as_ref()?;
        let both_only = !summary.captures.is_empty()
            && summary
                .captures
                .iter()
                .all(|capture| capture.channel == "both");
        if both_only || left.magnitude.len() < 8 || right.magnitude.len() < 8 {
            return None;
        }
        Some((channels.clone(), left.clone(), right.clone()))
    });
    // A finished correction is played as it is, dips and all.
    let nulls_of = |nulls: &Option<Vec<(f64, f64)>>| match fit_magnitude {
        true => Some(Vec::new()),
        false => nulls.clone(),
    };
    let selection = match channel_selection.as_deref() {
        Some("left") => Some("left"),
        Some("right") => Some("right"),
        _ => None,
    };

    if let Some((channels, left, right)) = per_channel {
        if let Some(chosen_channel) = selection {
            let chosen = if chosen_channel == "left" {
                &left
            } else {
                &right
            };
            let frequencies: Vec<f64> = chosen.magnitude.iter().map(|point| point.hz).collect();
            let chosen_db: Vec<f64> = chosen.magnitude.iter().map(|point| point.db).collect();
            let target_db: Vec<f64> = if fit_magnitude {
                chosen_db.clone()
            } else {
                frequencies.iter().map(|hz| target_curve(*hz)).collect()
            };
            let measured_db = if fit_magnitude {
                vec![0.0; frequencies.len()]
            } else {
                chosen_db
            };
            let parts = channel_design(
                ChannelCurves {
                    frequencies: &frequencies,
                    measured_db: &measured_db,
                    target_db: &target_db,
                    nulls: nulls_of(&chosen.nulls),
                },
                ChannelSpec {
                    sample_rate,
                    caps: &caps_input.to_filter_caps(),
                    channel: chosen_channel,
                    gain_trim_db: 0.0,
                    amount: caps_input.amount,
                },
            )?;
            let fit_max_error_db =
                fit_magnitude.then(|| max_fit_error(&parts.design.target, &parts.design.corrected));
            return Ok(RoomDesignResult {
                channel_delay_ms: Default::default(),
                design_id: next_id("design"),
                analysis_id,
                sample_rate,
                bands: parts.design.bands.clone(),
                preamp_db: parts.preamp_db,
                measured: parts.design.measured.clone(),
                target: parts.design.target.clone(),
                corrected: parts.design.corrected.clone(),
                correction: parts.design.correction.clone(),
                deviation_before: parts.design.deviation_before,
                deviation_after: parts.design.deviation_after,
                caps: resolved_caps,
                target_params: target,
                channels: None,
                room_target,
                correct_level,
                fit_max_error_db,
                channel_selection: selection.map(str::to_string),
                seat,
            });
        }
        let frequencies: Vec<f64> = left.magnitude.iter().map(|point| point.hz).collect();
        if right.magnitude.len() != frequencies.len() {
            return Err(RoomCommandError::new(
                "room.design.channel",
                "left and right magnitudes do not share a frequency grid",
            ));
        }
        let target_db: Vec<f64> = frequencies.iter().map(|hz| target_curve(*hz)).collect();
        let mut channel_caps = caps_input.to_filter_caps();
        let per_channel_bands =
            (channel_caps.max_bands.min(nf_room::MAX_ROOM_FILTER_BANDS) / 2).max(1);
        channel_caps.max_bands = if correct_level {
            per_channel_bands.saturating_sub(1).max(1)
        } else {
            per_channel_bands
        };
        let level_match = channels.level_match_db;
        let (trim_left, trim_right) = if correct_level {
            // The room schema caps a band at -12 dB; a larger mismatch is
            // reported in full but only this much can be trimmed safely.
            let limit = -f64::from(nf_room::MAX_ROOM_CUT_DB);
            match level_match {
                Some(value) if value > 0.0 => ((-value).max(limit), 0.0),
                Some(value) if value < 0.0 => (0.0, value.max(limit)),
                _ => (0.0, 0.0),
            }
        } else {
            (0.0, 0.0)
        };
        let left_file_db: Vec<f64> = left.magnitude.iter().map(|point| point.db).collect();
        let right_file_db: Vec<f64> = right.magnitude.iter().map(|point| point.db).collect();
        let left_db = if fit_magnitude {
            vec![0.0; frequencies.len()]
        } else {
            left_file_db.clone()
        };
        let right_db = if fit_magnitude {
            vec![0.0; frequencies.len()]
        } else {
            right_file_db.clone()
        };
        let left_target = if fit_magnitude {
            left_file_db
        } else {
            target_db.clone()
        };
        let right_target = if fit_magnitude {
            right_file_db
        } else {
            target_db
        };
        let left_parts = channel_design(
            ChannelCurves {
                frequencies: &frequencies,
                measured_db: &left_db,
                target_db: &left_target,
                nulls: nulls_of(&left.nulls),
            },
            ChannelSpec {
                sample_rate,
                caps: &channel_caps,
                channel: "left",
                gain_trim_db: trim_left,
                amount: caps_input.amount,
            },
        )?;
        let right_parts = channel_design(
            ChannelCurves {
                frequencies: &frequencies,
                measured_db: &right_db,
                target_db: &right_target,
                nulls: nulls_of(&right.nulls),
            },
            ChannelSpec {
                sample_rate,
                caps: &channel_caps,
                channel: "right",
                gain_trim_db: trim_right,
                amount: caps_input.amount,
            },
        )?;
        let preamp_db = left_parts.preamp_db.min(right_parts.preamp_db).min(0.0);
        let mut left_design = left_parts.design;
        left_design.level_db = left.level_db;
        left_design.direct_delay_ms = left.direct_delay_ms;
        let mut right_design = right_parts.design;
        right_design.level_db = right.level_db;
        right_design.direct_delay_ms = right.direct_delay_ms;
        let mut bands = left_design.bands.clone();
        bands.extend(right_design.bands.iter().cloned());
        let measured_left: Vec<f64> = left_design.measured.iter().map(|point| point.db).collect();
        let measured_right: Vec<f64> = right_design.measured.iter().map(|point| point.db).collect();
        let corrected_left: Vec<f64> = left_design.corrected.iter().map(|point| point.db).collect();
        let corrected_right: Vec<f64> = right_design
            .corrected
            .iter()
            .map(|point| point.db)
            .collect();
        let correction_left: Vec<f64> = left_design
            .correction
            .iter()
            .map(|point| point.db)
            .collect();
        let correction_right: Vec<f64> = right_design
            .correction
            .iter()
            .map(|point| point.db)
            .collect();
        let measured: Vec<f64> = measured_left
            .iter()
            .zip(measured_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let corrected: Vec<f64> = corrected_left
            .iter()
            .zip(corrected_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let correction: Vec<f64> = correction_left
            .iter()
            .zip(correction_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let target_left: Vec<f64> = left_design.target.iter().map(|point| point.db).collect();
        let target_right: Vec<f64> = right_design.target.iter().map(|point| point.db).collect();
        let average_target: Vec<f64> = target_left
            .iter()
            .zip(target_right.iter())
            .map(|(left, right)| (left + right) / 2.0)
            .collect();
        let before =
            deviation_metrics(&frequencies, &measured, &average_target).map_err(design_error)?;
        let after =
            deviation_metrics(&frequencies, &corrected, &average_target).map_err(design_error)?;
        let fit_max_error_db = fit_magnitude.then(|| {
            max_fit_error(&left_design.target, &left_design.corrected)
                .max(max_fit_error(&right_design.target, &right_design.corrected))
        });
        let target_points: Vec<RoomPoint> = frequencies
            .iter()
            .zip(average_target.iter())
            .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
            .collect();
        let delay = channels
            .delay_match_ms
            .filter(|v| v.is_finite() && v.abs() <= 20.0)
            .unwrap_or(0.0);
        let align = align_arrival.unwrap_or(delay.abs() > 0.1 && delay.abs() < 20.0);
        let channel_delay_ms = if align {
            nf_profile::ChannelDelayMs {
                left: (-delay).max(0.0) as f32,
                right: delay.max(0.0) as f32,
            }
        } else {
            Default::default()
        };
        return Ok(RoomDesignResult {
            channel_delay_ms,
            design_id: next_id("design"),
            analysis_id,
            sample_rate,
            bands,
            preamp_db,
            measured: frequencies
                .iter()
                .zip(measured.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            target: target_points,
            corrected: frequencies
                .iter()
                .zip(corrected.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            correction: frequencies
                .iter()
                .zip(correction.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            deviation_before: deviation(before),
            deviation_after: deviation(after),
            caps: resolved_caps,
            target_params: target,
            channels: Some(RoomChannelDesigns {
                left: left_design,
                right: right_design,
                level_match_db: channels.level_match_db,
                delay_match_ms: channels.delay_match_ms,
            }),
            room_target,
            correct_level,
            fit_max_error_db,
            channel_selection: selection.map(str::to_string),
            seat,
        });
    }

    let frequencies: Vec<f64> = points.iter().map(|point| point.hz).collect();
    let file_db: Vec<f64> = points.iter().map(|point| point.db).collect();
    let target_db: Vec<f64> = if fit_magnitude {
        file_db.clone()
    } else {
        frequencies.iter().map(|hz| target_curve(*hz)).collect()
    };
    let measured: Vec<f64> = if fit_magnitude {
        vec![0.0; frequencies.len()]
    } else {
        file_db
    };
    let channel = selection.unwrap_or("both");
    let parts = channel_design(
        ChannelCurves {
            frequencies: &frequencies,
            measured_db: &measured,
            target_db: &target_db,
            nulls: nulls_of(&analysis.and_then(|summary| summary.nulls)),
        },
        ChannelSpec {
            sample_rate,
            caps: &caps_input.to_filter_caps(),
            channel,
            gain_trim_db: 0.0,
            amount: caps_input.amount,
        },
    )?;
    let fit_max_error_db =
        fit_magnitude.then(|| max_fit_error(&parts.design.target, &parts.design.corrected));
    Ok(RoomDesignResult {
        channel_delay_ms: Default::default(),
        design_id: next_id("design"),
        analysis_id,
        sample_rate,
        bands: parts.design.bands.clone(),
        preamp_db: parts.preamp_db,
        measured: parts.design.measured.clone(),
        target: parts.design.target.clone(),
        corrected: parts.design.corrected.clone(),
        correction: parts.design.correction.clone(),
        deviation_before: parts.design.deviation_before,
        deviation_after: parts.design.deviation_after,
        caps: resolved_caps,
        target_params: target,
        channels: None,
        room_target,
        correct_level,
        fit_max_error_db,
        channel_selection: selection.map(str::to_string),
        seat,
    })
}

struct ChannelDesignParts {
    design: RoomChannelDesign,
    preamp_db: f64,
}

/// One channel's measured and target curves on a shared frequency grid.
struct ChannelCurves<'a> {
    frequencies: &'a [f64],
    measured_db: &'a [f64],
    target_db: &'a [f64],
    /// Narrow dips of the measurement, or `None` when nobody looked for them.
    nulls: Option<Vec<(f64, f64)>>,
}

/// How one channel's correction is designed.
struct ChannelSpec<'a> {
    sample_rate: u32,
    caps: &'a FilterCaps,
    channel: &'a str,
    gain_trim_db: f64,
    amount: f64,
}

fn channel_design(
    curves: ChannelCurves<'_>,
    spec: ChannelSpec<'_>,
) -> Result<ChannelDesignParts, RoomCommandError> {
    let ChannelCurves {
        frequencies,
        measured_db,
        target_db,
        nulls,
    } = curves;
    let ChannelSpec {
        sample_rate,
        caps,
        channel,
        gain_trim_db,
        amount,
    } = spec;
    let before = deviation_metrics(frequencies, measured_db, target_db).map_err(design_error)?;
    // A partial correction designs toward a point between measured and target;
    // curves and deviation are still reported against the real target.
    let design_target_db: Vec<f64> = measured_db
        .iter()
        .zip(target_db.iter())
        .map(|(measured, target)| measured + amount * (target - measured))
        .collect();
    let design = design_filter(&nf_room::DesignRequest {
        frequencies_hz: frequencies,
        measured_db,
        target_db: &design_target_db,
        sample_rate,
        caps: *caps,
        nulls: nulls.as_deref(),
    })
    .map_err(design_error)?;
    let mut bands: Vec<RoomDesignBand> = design
        .bands
        .iter()
        .map(|band| RoomDesignBand {
            hz: band.frequency_hz,
            gain_db: band.gain_db,
            q: band.q,
            kind: "peaking".to_string(),
            channel: channel.to_string(),
        })
        .collect();
    // `design_filter` predicts only inside the caps' frequency range, but its
    // bands reach past both ends of it.
    let mut correction_db =
        nf_room::predicted_correction_db(&design.bands, sample_rate, frequencies)
            .map_err(design_error)?;
    // Each curve is drawn from its own 0 dB, so the prediction leaves
    // the level trim out: with it, a matched pair would look off target.
    let predicted_db: Vec<f64> = measured_db
        .iter()
        .zip(correction_db.iter())
        .map(|(measured, correction)| measured + correction)
        .collect();
    if gain_trim_db.abs() > 1e-9 {
        // A band has no plain gain, and a high shelf at 5 Hz is one from 20 Hz
        // up. The trim only cuts, so it needs no headroom.
        bands.push(RoomDesignBand {
            hz: 5.0,
            gain_db: gain_trim_db,
            q: 0.7,
            kind: "highShelf".to_string(),
            channel: channel.to_string(),
        });
        for value in &mut correction_db {
            *value += gain_trim_db;
        }
    }
    let after = deviation_metrics(frequencies, &predicted_db, target_db).map_err(design_error)?;
    Ok(ChannelDesignParts {
        design: RoomChannelDesign {
            channel: channel.to_string(),
            bands,
            measured: frequencies
                .iter()
                .zip(measured_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            target: frequencies
                .iter()
                .zip(target_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            corrected: frequencies
                .iter()
                .zip(predicted_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            correction: frequencies
                .iter()
                .zip(correction_db.iter())
                .map(|(hz, db)| RoomPoint { hz: *hz, db: *db })
                .collect(),
            deviation_before: deviation(before),
            deviation_after: deviation(after),
            gain_trim_db,
            level_db: None,
            direct_delay_ms: None,
        },
        preamp_db: design.preamp_db,
    })
}
