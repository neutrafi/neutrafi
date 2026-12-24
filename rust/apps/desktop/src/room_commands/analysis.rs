//! Impulse-response and REW import, synthetic rooms and the import and simulate commands.

#[allow(clippy::wildcard_imports)]
use super::*;

fn build_analysis(
    ir: &[f64],
    sample_rate: u32,
    kind: &str,
    source: String,
    ir_available: bool,
) -> Result<RoomAnalysis, RoomCommandError> {
    let analysis = analyze(ir, sample_rate)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let magnitude = smoothed_spectrum(&analysis.magnitude)?;
    let nulls = find_nulls(&fine_spectrum(&analysis.magnitude)?);
    let bands = rt60_bands(ir, sample_rate, &RT60_CENTERS_HZ)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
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
    let notes = match kind {
        "simulated" => vec![
            "Synthetic shoebox image-source simulation; deterministic and not a real room."
                .to_string(),
        ],
        "rew" => vec![
            "REW text carries magnitude only: direct delay, RT60 and SNR are unavailable."
                .to_string(),
            "Import a mono or stereo WAV impulse response to see direct delay, RT60 and SNR."
                .to_string(),
        ],
        "survey" => vec![
            "Captured with the phone microphone during a room survey; the phone is not reference-grade."
                .to_string(),
            "The deconvolved impulse response is stored under room/<survey>/ir/ in the app data folder."
                .to_string(),
        ],
        _ => Vec::new(),
    };
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: String::new(),
        captures: Vec::new(),
        channels: None,
        convergence: None,
        kind: kind.to_string(),
        source,
        sample_rate,
        direct_delay_samples: Some(analysis.direct.delay_samples),
        direct_delay_ms: Some(analysis.direct.delay_samples / f64::from(sample_rate) * 1_000.0),
        direct: Some(RoomDirect {
            peak_index: analysis.direct.peak_index,
            delay_samples: analysis.direct.delay_samples,
            onset_index: analysis.direct.onset_index,
            peak_db: analysis.direct.peak_db,
        }),
        snr_db: analysis.snr_db,
        rt60: analysis.rt60.map(|rt60| RoomRt60 {
            t20_s: rt60.t20_s,
            t30_s: rt60.t30_s,
            rt60_s: rt60.rt60_s,
        }),
        rt60_bands,
        magnitude,
        nulls: Some(nulls),
        modes,
        ir_available,
        notes,
    };
    lock_cache()?.insert(CachedAnalysis {
        sample_rate,
        samples: ir.to_vec(),
        right_samples: None,
        summary: summary.clone(),
    });
    Ok(summary)
}

fn build_stereo_analysis(
    left_samples: &[f64],
    right_samples: &[f64],
    sample_rate: u32,
    source: String,
) -> Result<RoomAnalysis, RoomCommandError> {
    let left = analyze(left_samples, sample_rate)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let right = analyze(right_samples, sample_rate)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
    let left_curve = smoothed_spectrum(&left.magnitude)?;
    let right_curve = smoothed_spectrum(&right.magnitude)?;
    let frequencies: Vec<f64> = left_curve.iter().map(|point| point.hz).collect();
    let magnitude: Vec<RoomPoint> = frequencies
        .iter()
        .enumerate()
        .map(|(index, hz)| RoomPoint {
            hz: *hz,
            db: (left_curve[index].db + right_curve[index].db) / 2.0,
        })
        .collect();
    let bands = rt60_bands(left_samples, sample_rate, &RT60_CENTERS_HZ)
        .map_err(|error| RoomCommandError::new("room.import.analysis", error.to_string()))?;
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
    let delay_ms = |analysis: &nf_room::IrAnalysis| -> Option<f64> {
        Some(analysis.direct.delay_samples / f64::from(sample_rate) * 1_000.0)
    };
    let left_summary = RoomChannelSummary {
        channel: "left".to_string(),
        magnitude: left_curve,
        nulls: Some(find_nulls(&fine_spectrum(&left.magnitude)?)),
        level_db: None,
        direct_delay_ms: delay_ms(&left),
        snr_db: left.snr_db,
        rt60_s: left.rt60.and_then(|rt60| rt60.rt60_s),
        points: 1,
        spots: Vec::new(),
    };
    let right_summary = RoomChannelSummary {
        channel: "right".to_string(),
        magnitude: right_curve,
        nulls: Some(find_nulls(&fine_spectrum(&right.magnitude)?)),
        level_db: None,
        direct_delay_ms: delay_ms(&right),
        snr_db: right.snr_db,
        rt60_s: right.rt60.and_then(|rt60| rt60.rt60_s),
        points: 1,
        spots: Vec::new(),
    };
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: String::new(),
        captures: Vec::new(),
        channels: Some(RoomChannelAnalysis {
            left: Some(left_summary),
            right: Some(right_summary),
            level_match_db: None,
            delay_match_ms: None,
            positions: 1,
        }),
        convergence: None,
        kind: "wav".to_string(),
        source,
        sample_rate,
        direct_delay_samples: Some(left.direct.delay_samples),
        direct_delay_ms: delay_ms(&left),
        direct: Some(RoomDirect {
            peak_index: left.direct.peak_index,
            delay_samples: left.direct.delay_samples,
            onset_index: left.direct.onset_index,
            peak_db: left.direct.peak_db,
        }),
        snr_db: left.snr_db,
        rt60: left.rt60.map(|rt60| RoomRt60 {
            t20_s: rt60.t20_s,
            t30_s: rt60.t30_s,
            rt60_s: rt60.rt60_s,
        }),
        rt60_bands,
        magnitude,
        nulls: None,
        modes,
        ir_available: true,
        notes: vec!["Stereo WAV: left and right are analysed and designed separately.".to_string()],
    };
    lock_cache()?.insert(CachedAnalysis {
        sample_rate,
        samples: left_samples.to_vec(),
        right_samples: Some(right_samples.to_vec()),
        summary: summary.clone(),
    });
    Ok(summary)
}

pub(super) fn analyze_rew_text(
    text: &str,
    source: String,
) -> Result<RoomAnalysis, RoomCommandError> {
    let export = parse_rew_text(text).map_err(import_error)?;
    let points: Vec<RoomPoint> = export
        .points
        .iter()
        .map(|point| RoomPoint {
            hz: point.hz,
            db: point.spl_db,
        })
        .collect();
    // Fewer points are not a response; the design refuses them as they are.
    let (mut magnitude, nulls) = match points.len() {
        0..8 => (points, Vec::new()),
        _ => smoothed_file(&points)?,
    };
    normalize_curve(&mut magnitude)?;
    let modes = detect_modes(&magnitude);
    let summary = RoomAnalysis {
        analysis_id: next_id("analysis"),
        survey_id: String::new(),
        captures: Vec::new(),
        channels: None,
        convergence: None,
        kind: "rew".to_string(),
        source,
        sample_rate: DEFAULT_SAMPLE_RATE,
        direct_delay_samples: None,
        direct_delay_ms: None,
        direct: None,
        snr_db: None,
        rt60: None,
        rt60_bands: Vec::new(),
        magnitude,
        nulls: Some(nulls),
        modes,
        ir_available: false,
        notes: vec![
            "REW text carries magnitude only: direct delay, RT60 and SNR are unavailable."
                .to_string(),
            "Import a mono or stereo WAV impulse response to see direct delay, RT60 and SNR."
                .to_string(),
        ],
    };
    lock_cache()?.insert(CachedAnalysis {
        sample_rate: summary.sample_rate,
        samples: Vec::new(),
        right_samples: None,
        summary: summary.clone(),
    });
    Ok(summary)
}

fn import_error(error: nf_room::ImportError) -> RoomCommandError {
    match error {
        nf_room::ImportError::Line { line, message } => {
            RoomCommandError::line("room.import.line", line, message)
        }
        other => RoomCommandError::new("room.import", other.to_string()),
    }
}

fn load_wav(
    path: Option<String>,
    bytes: Option<String>,
) -> Result<nf_room::ImportedWav, RoomCommandError> {
    match (path, bytes) {
        (Some(_), Some(_)) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide either `path` or `bytes`, not both",
        )),
        (None, None) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide `path` or `bytes`",
        )),
        (Some(path), None) => import_wav_channels(&path).map_err(import_error),
        (None, Some(encoded)) => {
            let decoded = decode_base64(&encoded)?;
            let sequence = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
            let mut temp = std::env::temp_dir();
            temp.push(format!(
                "nf-room-import-{}-{sequence}.wav",
                std::process::id()
            ));
            fs::write(&temp, &decoded).map_err(|error| io_error("write temporary WAV", error))?;
            let imported = import_wav_channels(&temp);
            let _ = fs::remove_file(&temp);
            imported.map_err(import_error)
        }
    }
}

fn load_text(
    path: Option<String>,
    bytes: Option<String>,
) -> Result<(String, String), RoomCommandError> {
    match (path, bytes) {
        (Some(_), Some(_)) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide either `path` or `bytes`, not both",
        )),
        (None, None) => Err(RoomCommandError::new(
            "room.import.arguments",
            "provide `path` or `bytes`",
        )),
        (Some(path), None) => {
            let text =
                fs::read_to_string(&path).map_err(|error| io_error("read REW text", error))?;
            let source = Path::new(&path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("rew-export.txt")
                .to_string();
            Ok((text, source))
        }
        (None, Some(encoded)) => {
            let decoded = decode_base64(&encoded)?;
            let text = String::from_utf8(decoded).map_err(|_| {
                RoomCommandError::new("room.import.encoding", "REW text is not valid UTF-8")
            })?;
            Ok((text, "pasted-rew-export.txt".to_string()))
        }
    }
}

/// The file's own name without any folder part, for files sent as bytes.
fn file_name_only(name: Option<String>) -> Option<String> {
    let name = name?;
    let only = Path::new(&name).file_name()?.to_str()?;
    (!only.is_empty()).then(|| only.to_string())
}

pub(super) fn import_ir_blocking(
    path: Option<String>,
    bytes: Option<String>,
    kind: String,
    name: Option<String>,
) -> Result<RoomAnalysis, RoomCommandError> {
    let name = file_name_only(name);
    match kind.trim().to_ascii_lowercase().as_str() {
        "wav" => {
            let mut imported = load_wav(path, bytes)?;
            if let Some(name) = name {
                imported.source = name;
            }
            if imported.channels.len() == 2 {
                build_stereo_analysis(
                    &imported.channels[0],
                    &imported.channels[1],
                    imported.sample_rate,
                    imported.source,
                )
            } else {
                build_analysis(
                    &imported.channels[0],
                    imported.sample_rate,
                    "wav",
                    imported.source,
                    true,
                )
            }
        }
        "rew" => {
            let (text, source) = load_text(path, bytes)?;
            analyze_rew_text(&text, name.unwrap_or(source))
        }
        other => Err(RoomCommandError::new(
            "room.import.kind",
            format!("unsupported kind `{other}`; expected `wav` or `rew`"),
        )),
    }
}

struct SimulationPreset {
    dimensions: ShoeboxDimensions,
    rt60_s: f64,
    source: Vec3,
    receiver: Vec3,
    label: &'static str,
}

fn simulation_preset(preset: &str) -> Result<SimulationPreset, RoomCommandError> {
    let preset = match preset.trim().to_ascii_lowercase().as_str() {
        "" | "medium" | "medium-room" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(5.0, 4.0, 3.0),
            rt60_s: 0.4,
            source: Vec3::new(1.5, 1.2, 1.1),
            receiver: Vec3::new(3.2, 2.4, 1.4),
            label: "Medium room",
        },
        "small" | "small-treated" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(3.5, 3.0, 2.4),
            rt60_s: 0.25,
            source: Vec3::new(1.0, 1.1, 1.0),
            receiver: Vec3::new(2.4, 1.9, 1.2),
            label: "Small treated room",
        },
        "bright" | "bright-office" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(4.0, 3.5, 2.7),
            rt60_s: 0.55,
            source: Vec3::new(1.2, 1.3, 1.2),
            receiver: Vec3::new(2.8, 2.4, 1.5),
            label: "Bright office",
        },
        "large" | "large-hall" => SimulationPreset {
            dimensions: ShoeboxDimensions::new(9.0, 7.0, 4.5),
            rt60_s: 0.8,
            source: Vec3::new(2.0, 1.8, 1.2),
            receiver: Vec3::new(6.5, 5.0, 1.5),
            label: "Large hall",
        },
        other => {
            return Err(RoomCommandError::new(
                "room.simulate.preset",
                format!(
                    "unknown preset `{other}`; expected small-treated, medium-room, bright-office or large-hall"
                ),
            ))
        }
    };
    Ok(preset)
}

pub(super) fn simulate_analysis(preset: &str) -> Result<RoomAnalysis, RoomCommandError> {
    let preset = simulation_preset(preset)?;
    let room = ShoeboxRoom::with_rt60(
        preset.dimensions,
        preset.rt60_s,
        preset.source,
        preset.receiver,
        DEFAULT_SAMPLE_RATE,
    )
    .map_err(|error| RoomCommandError::new("room.simulate", error.to_string()))?;
    let impulse = room
        .simulate()
        .map_err(|error| RoomCommandError::new("room.simulate", error.to_string()))?;
    let noisy = add_white_noise(&impulse, SIMULATION_SNR_DB, 7)
        .map_err(|error| RoomCommandError::new("room.simulate", error.to_string()))?;
    build_analysis(
        &noisy,
        DEFAULT_SAMPLE_RATE,
        "simulated",
        format!("Simulated: {}", preset.label),
        true,
    )
}

/// Import a WAV impulse response or a REW text export and analyse it.
///
/// Exactly one of `path` and `bytes` must be supplied. `bytes` is base64;
/// `name` is the original file name shown as the source.
#[tauri::command]
pub async fn room_import_ir(
    path: Option<String>,
    bytes: Option<String>,
    kind: String,
    name: Option<String>,
) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || import_ir_blocking(path, bytes, kind, name))
        .await
        .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Analyse a deterministic synthetic shoebox room.
#[tauri::command]
pub async fn room_simulate(preset: String) -> Result<RoomAnalysis, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || simulate_analysis(&preset))
        .await
        .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}
