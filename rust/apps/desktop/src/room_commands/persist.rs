//! Writing room profiles, IR sidecars and capture measurements to disk.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) fn slug(value: &str) -> String {
    let mut output = String::new();
    let mut last_dash = false;
    for character in value.chars().take(40) {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !output.is_empty() {
            output.push('-');
            last_dash = true;
        }
    }
    while output.ends_with('-') {
        output.pop();
    }
    if output.is_empty() {
        "room".to_string()
    } else {
        output
    }
}

pub(super) fn write_ir_sidecar(
    path: &Path,
    samples: &[f64],
    sample_rate: u32,
) -> Result<(), RoomCommandError> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|error| io_error("create IR sidecar", std::io::Error::other(error)))?;
    for sample in samples {
        writer
            .write_sample(*sample as f32)
            .map_err(|error| io_error("write IR sidecar", std::io::Error::other(error)))?;
    }
    writer
        .finalize()
        .map_err(|error| io_error("finalize IR sidecar", std::io::Error::other(error)))
}

pub(super) fn build_mic_ref(
    room_dir: &Path,
    mic: Option<RoomMicInput>,
) -> Result<(RoomMicRef, bool), RoomCommandError> {
    let mut model = "Uncalibrated microphone".to_string();
    let mut serial = None;
    let mut orientation = None;
    let mut calibration = None;
    if let Some(input) = mic {
        if let Some(value) = input.model.filter(|value| !value.trim().is_empty()) {
            model = value;
        }
        serial = input.serial.filter(|value| !value.trim().is_empty());
        orientation = input.orientation.filter(|value| !value.trim().is_empty());
        if let Some(text) = input
            .calibration_text
            .filter(|value| !value.trim().is_empty())
        {
            let parsed = MicCalibration::parse(&text).map_err(mic_error)?;
            if serial.is_none() {
                serial = parsed.serial().map(str::to_string);
            }
            let mic_dir = room_dir.join("mic");
            fs::create_dir_all(&mic_dir)
                .map_err(|error| io_error("create mic directory", error))?;
            let path = mic_dir.join("calibration.txt");
            fs::write(&path, text.as_bytes())
                .map_err(|error| io_error("write mic calibration", error))?;
            calibration = Some(RoomSidecar {
                path: "mic/calibration.txt".to_string(),
                sha256: sha256_hex(text.as_bytes()),
            });
        }
    }
    let applied = calibration.is_some();
    Ok((
        RoomMicRef {
            model,
            serial,
            orientation,
            calibration,
        },
        applied,
    ))
}

pub(super) fn build_room_profile(
    id: &str,
    analysis: &RoomAnalysis,
    design: &RoomDesignResult,
    measurements: Vec<RoomMeasurement>,
    positions: Vec<RoomPositionIndex>,
    mic: RoomMicRef,
    created_at: String,
) -> Result<RoomProfile, RoomCommandError> {
    if design.bands.len() > nf_room::MAX_ROOM_FILTER_BANDS {
        return Err(RoomCommandError::new(
            "room.save.invalid",
            format!(
                "design has {} bands; the room schema allows {}",
                design.bands.len(),
                nf_room::MAX_ROOM_FILTER_BANDS
            ),
        ));
    }
    let filter_bands: Vec<RoomFilterBand> = design
        .bands
        .iter()
        .map(|band| RoomFilterBand {
            kind: band.filter_kind(),
            hz: band.hz as f32,
            gain_db: band.gain_db as f32,
            q: band.q as f32,
            channel: band.eq_channel(),
        })
        .collect();
    let target_curve: Vec<RoomTargetPoint> = design
        .target
        .iter()
        .map(|point| RoomTargetPoint {
            hz: point.hz,
            db: point.db,
        })
        .collect();
    let profile = RoomProfile {
        schema_version: ROOM_PROFILE_SCHEMA_VERSION,
        kind: ROOM_PROFILE_KIND.to_string(),
        id: id.to_string(),
        created_at: Some(created_at),
        device: RoomDevice {
            platform: std::env::consts::OS.to_string(),
            uid: format!("offline-room:{id}"),
            sample_rate: analysis.sample_rate,
            channel_map: vec!["L".to_string(), "R".to_string()],
        },
        seat_id: "main".to_string(),
        mic,
        measurements,
        positions,
        target: RoomTarget {
            curve: target_curve,
            max_boost_db: design.caps.max_boost_db as f32,
            max_cut_db: design.caps.max_cut_db as f32,
            smoothing_octaves: 1.0 / 6.0,
        },
        filter: RoomFilter {
            kind: RoomFilterKind::Iir,
            sample_rate: design.sample_rate,
            bands: filter_bands,
            preamp_db: design.preamp_db as f32,
        },
        verification: Some(RoomVerification {
            deviation_rms_db: Some(design.deviation_after.rms_100_300_db as f32),
            measured_at: None,
        }),
    };
    profile
        .validate()
        .map_err(|error| RoomCommandError::new("room.save.invalid", error.to_string()))?;
    Ok(profile)
}

/// Write one WAV sidecar per capture and build the per-channel measurement list
/// plus the position index stored in the room profile.
pub(super) fn write_capture_measurements(
    ir_dir: &Path,
    captures: &[ResolvedCapture],
    calibration_applied: bool,
) -> Result<(Vec<RoomMeasurement>, Vec<RoomPositionIndex>), RoomCommandError> {
    let mut measurements = Vec::new();
    let mut positions: Vec<RoomPositionIndex> = Vec::new();
    for capture in captures {
        let summary = &capture.summary;
        let stem = format!(
            "{}-{}",
            slug(&summary.point_id),
            match summary.channel {
                CaptureChannel::Left => "L",
                CaptureChannel::Right => "R",
                CaptureChannel::Both => "both",
            }
        );
        let relative = format!("ir/{stem}.wav");
        let path = ir_dir.join(format!("{stem}.wav"));
        write_ir_sidecar(&path, &capture.samples, summary.sample_rate)?;
        let bytes = fs::read(&path).map_err(|error| io_error("read IR sidecar", error))?;
        let sidecar = RoomSidecar {
            path: relative.clone(),
            sha256: sha256_hex(&bytes),
        };
        let direct_delay_samples = summary
            .direct_delay_ms
            .map(|delay| (delay / 1_000.0 * f64::from(summary.sample_rate)).round())
            .unwrap_or(0.0)
            .clamp(0.0, f64::from(u32::MAX)) as u32;
        let mut ids = Vec::new();
        match summary.channel {
            CaptureChannel::Both => {
                for (suffix, channel) in [("L", RoomChannel::Left), ("R", RoomChannel::Right)] {
                    let id = format!("{}-{suffix}", summary.point_id);
                    measurements.push(RoomMeasurement {
                        id: id.clone(),
                        channel,
                        ir: sidecar.clone(),
                        direct_delay_samples,
                        snr_db: summary.snr_db.map(|value| value as f32),
                        calibration_applied,
                    });
                    ids.push(id);
                }
            }
            CaptureChannel::Left | CaptureChannel::Right => {
                let (suffix, channel) = match summary.channel {
                    CaptureChannel::Left => ("L", RoomChannel::Left),
                    CaptureChannel::Right => ("R", RoomChannel::Right),
                    CaptureChannel::Both => unreachable!(),
                };
                let id = format!("{}-{suffix}", summary.point_id);
                measurements.push(RoomMeasurement {
                    id: id.clone(),
                    channel,
                    ir: sidecar.clone(),
                    direct_delay_samples,
                    snr_db: summary.snr_db.map(|value| value as f32),
                    calibration_applied,
                });
                ids.push(id);
            }
        }
        let channel_labels: Vec<String> = ids
            .iter()
            .map(|id| {
                if id.ends_with("-L") {
                    "L".to_string()
                } else {
                    "R".to_string()
                }
            })
            .collect();
        if let Some(position) = positions
            .iter_mut()
            .find(|position| position.id == summary.point_id)
        {
            position.channels.extend(channel_labels);
            position.channels.sort();
            position.channels.dedup();
            position.measurements.extend(ids);
        } else {
            positions.push(RoomPositionIndex {
                id: summary.point_id.clone(),
                label: summary.label.clone(),
                channels: channel_labels,
                measurements: ids,
            });
        }
    }
    Ok((measurements, positions))
}

/// Executable correction bands for the speaker profile, from a design.
pub(super) fn profile_bands(design: &RoomDesignResult) -> Vec<ParametricBand> {
    design
        .bands
        .iter()
        .map(|band| ParametricBand {
            enabled: true,
            kind: band.filter_kind(),
            frequency_hz: band.hz as f32,
            gain_db: band.gain_db as f32,
            q: band.q as f32,
            channel: band.eq_channel(),
        })
        .collect()
}

pub(super) fn build_profile_document(
    id: &str,
    name: &str,
    analysis: &RoomAnalysis,
    design: &RoomDesignResult,
    room_sha256: &str,
    created_at: String,
) -> Profile {
    // The room profile remains the source of truth. Its executable bands live
    // on the dedicated Correction stage (`correction.bands`), never in the
    // user's EQ, so room correction and the user's EQ cannot mix.
    let correction_bands = profile_bands(design);
    let licence = if analysis.kind == "simulated" {
        "synthetic image-source simulation; no third-party data"
    } else {
        "user-supplied measurement; source terms apply"
    };
    Profile {
        schema_version: SCHEMA_VERSION,
        kind: PROFILE_KIND.to_string(),
        id: id.to_string(),
        name: name.to_string(),
        output: OutputBinding::portable(analysis.sample_rate),
        correction: Correction::Room(ProfileRoomRef {
            channel_delay_ms: design.channel_delay_ms,
            profile_id: id.to_string(),
            // App-data-relative. ProfileStore's RoomRef validation accepts a
            // relative path without `..`; profiles themselves live in a sibling
            // `profiles/` directory, so a profile-directory-relative path would
            // have to escape and would be rejected.
            path: format!("room/{id}/profile.json"),
            sha256: room_sha256.to_string(),
            bands: correction_bands,
            preamp_db: design.preamp_db as f32,
            target: design.room_target.clone(),
            saved_targets: Vec::new(),
        }),
        eq: ProfileEq {
            target: TargetRef {
                preset: TargetPreset::Preference,
                params: Some(design.target_params),
                shape: Some(ROOM_TARGET_SHAPE),
            },
            user_eq: nf_eq::GlobalEq::default(),
        },
        safety: Safety {
            headroom_db: (-design.preamp_db).max(0.0) as f32,
            auto_gain: true,
            limiter_ceiling_dbfs: -0.3,
        },
        latency_mode: LatencyMode::ZeroLatency,
        provenance: vec![ProvenanceEntry {
            source: format!("room/{id}/profile.json"),
            licence: licence.to_string(),
            retrieved_at: created_at,
            sha256: room_sha256.to_string(),
        }],
        extra: Default::default(),
    }
}
