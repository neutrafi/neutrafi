//! Writing captures to disk and storing phone captures.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Read one legacy mono float WAV: its samples and sample rate.
pub(super) fn read_legacy_ir(path: &Path) -> Result<(Vec<f64>, u32), String> {
    let mut reader = hound::WavReader::open(path)
        .map_err(|error| format!("not a readable WAV file ({error})"))?;
    let spec = reader.spec();
    if spec.channels != 1
        || spec.sample_format != hound::SampleFormat::Float
        || spec.bits_per_sample != 32
    {
        return Err("unsupported WAV format; expected mono 32-bit float".to_string());
    }
    let samples = reader
        .samples::<f32>()
        .map(|sample| sample.map(f64::from))
        .collect::<Result<Vec<f64>, _>>()
        .map_err(|error| format!("damaged WAV data ({error})"))?;
    Ok((samples, spec.sample_rate))
}

pub(super) fn remove_directory(path: &Path) -> Result<(), std::io::Error> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub(super) fn persist(
    dir: &Path,
    summary: &CaptureSummary,
    samples: &[f64],
    metadata: CaptureMetadata,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let name = format!("{}-{}", summary.point_id, summary.channel.as_str());
    let wav_tmp = dir.join(format!("{name}.wav.tmp"));
    let json_tmp = dir.join(format!("{name}.json.tmp"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: summary.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&wav_tmp, spec)?;
    for &sample in samples {
        writer.write_sample(sample as f32)?;
    }
    writer.finalize()?;
    let sidecar = Sidecar {
        sample_rate: summary.sample_rate,
        metrics: summary.clone(),
        metadata,
        created_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
        sha256: digest(&std::fs::read(&wav_tmp)?),
    };
    std::fs::write(&json_tmp, serde_json::to_vec(&sidecar)?)?;
    std::fs::rename(wav_tmp, dir.join(format!("{name}.wav")))?;
    std::fs::rename(json_tmp, dir.join(format!("{name}.json")))?;
    Ok(())
}

/// Persist a deconvolved phone recording using the same store as desktop
/// captures, under the draft, spot and channel it was measured for.
pub fn store_phone_capture(
    store: &CaptureStore,
    capture: crate::survey_session::PhoneCapture<'_>,
) -> Result<CaptureSummary, String> {
    let metadata = CaptureMetadata {
        sweep_params: serde_json::to_value(capture.sweep).ok(),
        input_device_id: Some("phone".into()),
        output_device_id: None,
        upload_sha256: Some(capture.upload_sha256.into()),
        captured_at_ms: Some(capture.captured_at_ms),
    };
    store
        .insert_with_metadata(
            NewCapture {
                survey_id: capture.survey_id.into(),
                point_id: capture.point_id.into(),
                label: capture.label.into(),
                channel: capture.channel,
                sample_rate: capture.sweep.sample_rate_hz,
                samples: capture.samples.to_vec(),
                arrival_ms: None,
                clipped: capture.clipped,
                drift_ppm: capture.drift_ppm,
                drift_warning: capture.warning,
            },
            metadata,
        )
        .map_err(|error| error.to_string())
}
