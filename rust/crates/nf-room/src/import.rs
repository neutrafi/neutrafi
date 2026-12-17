//! IR and response import: mono WAV impulse responses and REW text exports.
//!
//! Only publicly documented/user-exported text is parsed. REW's proprietary
//! `.mdat` measurement database and its `.req` request format are deliberately
//! **not** parsed; the error says so explicitly. proprietary project files
//! are likewise out of scope.

use crate::text::{is_ignorable, split_columns};
use std::path::Path;

/// A mono impulse response imported from a WAV file.
#[derive(Clone, Debug)]
pub struct ImportedIr {
    /// Native sample rate from the file.
    pub sample_rate: u32,
    /// Samples, converted to `f64` in the file's own scale (never normalised).
    pub samples: Vec<f64>,
    /// File name only; absolute paths are not stored in profiles.
    pub source: String,
    /// Largest absolute sample (no normalisation was applied).
    pub peak: f64,
    /// Duration in seconds.
    pub duration_s: f64,
}

/// Longest WAV accepted for import.
pub const MAX_WAV_SECONDS: f64 = 60.0;

/// A mono or stereo WAV file imported without normalisation.
#[derive(Clone, Debug)]
pub struct ImportedWav {
    /// Native sample rate from the file.
    pub sample_rate: u32,
    /// One sample vector per channel, in file channel order.
    pub channels: Vec<Vec<f64>>,
    /// File name only; absolute paths are not stored in profiles.
    pub source: String,
    /// Largest absolute sample (no normalisation was applied).
    pub peak: f64,
    /// Duration in seconds.
    pub duration_s: f64,
}

/// One point of a REW text export.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RewPoint {
    /// Frequency in Hz.
    pub hz: f64,
    /// Magnitude in dB SPL (or dBFS for a loopback export).
    pub spl_db: f64,
    /// Phase in degrees, when the export contains a third column.
    pub phase_deg: Option<f64>,
}

/// A parsed REW text export.
#[derive(Clone, Debug, PartialEq)]
pub struct RewExport {
    /// Points in strictly increasing frequency order.
    pub points: Vec<RewPoint>,
    /// Whether any row carried a phase column.
    pub phase_present: bool,
}

impl RewExport {
    /// Frequencies only.
    pub fn frequencies(&self) -> Vec<f64> {
        self.points.iter().map(|point| point.hz).collect()
    }

    /// Magnitudes only.
    pub fn magnitudes_db(&self) -> Vec<f64> {
        self.points.iter().map(|point| point.spl_db).collect()
    }
}

/// Read a mono WAV impulse response.
///
/// Integer PCM is scaled by `2^(bits-1)`; IEEE float is used as-is. Multichannel
/// files, unsupported sample formats and empty files are rejected.
pub fn import_wav_ir(path: impl AsRef<Path>) -> Result<ImportedIr, ImportError> {
    let imported = import_wav_channels(path)?;
    if imported.channels.len() != 1 {
        return Err(ImportError::NotMono(imported.channels.len() as u16));
    }
    let samples = imported
        .channels
        .into_iter()
        .next()
        .expect("checked one channel");
    Ok(ImportedIr {
        sample_rate: imported.sample_rate,
        samples,
        source: imported.source,
        peak: imported.peak,
        duration_s: imported.duration_s,
    })
}

/// Read a mono or stereo WAV file into per-channel sample vectors.
///
/// Integer PCM is scaled by `2^(bits-1)`; IEEE float is used as-is. More than
/// two channels, unsupported sample formats, empty files and non-finite
/// samples are rejected.
pub fn import_wav_channels(path: impl AsRef<Path>) -> Result<ImportedWav, ImportError> {
    let path = path.as_ref();
    let source = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("ir.wav")
        .to_string();
    let reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    if spec.channels == 0 || spec.channels > 2 {
        return Err(ImportError::TooManyChannels(spec.channels));
    }
    // Read whole into memory: refuse a long file (a music track picked by mistake) up front.
    if f64::from(reader.duration()) > f64::from(spec.sample_rate) * MAX_WAV_SECONDS {
        return Err(ImportError::TooLong(MAX_WAV_SECONDS));
    }
    let interleaved = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => read_scaled::<f32>(reader, 1.0)?,
        (hound::SampleFormat::Int, bits @ 1..=32) => {
            let scale = 2.0_f64.powi(i32::from(bits) - 1);
            read_int(reader, bits, scale)?
        }
        (format, bits) => {
            return Err(ImportError::UnsupportedSampleFormat { format, bits });
        }
    };
    if interleaved.is_empty() {
        return Err(ImportError::EmptyWav);
    }
    if interleaved.iter().any(|sample| !sample.is_finite()) {
        return Err(ImportError::NonFiniteWav);
    }
    let channel_count = usize::from(spec.channels);
    if interleaved.len() % channel_count != 0 {
        return Err(ImportError::IncompleteFrame);
    }
    let mut channels: Vec<Vec<f64>> = vec![Vec::new(); channel_count];
    for (index, sample) in interleaved.iter().enumerate() {
        channels[index % channel_count].push(*sample);
    }
    let peak = interleaved
        .iter()
        .map(|sample| sample.abs())
        .fold(0.0, f64::max);
    let frames = interleaved.len() / channel_count;
    Ok(ImportedWav {
        sample_rate: spec.sample_rate,
        channels,
        source,
        peak,
        duration_s: frames as f64 / f64::from(spec.sample_rate),
    })
}

fn read_scaled<T>(
    reader: hound::WavReader<std::io::BufReader<std::fs::File>>,
    scale: f64,
) -> Result<Vec<f64>, ImportError>
where
    T: hound::Sample + Into<f64>,
{
    let mut output = Vec::new();
    for sample in reader.into_samples::<T>() {
        output.push(sample?.into() * scale);
    }
    Ok(output)
}

fn read_int(
    reader: hound::WavReader<std::io::BufReader<std::fs::File>>,
    bits: u16,
    scale: f64,
) -> Result<Vec<f64>, ImportError> {
    if bits <= 16 {
        let mut output = Vec::new();
        for sample in reader.into_samples::<i16>() {
            output.push(f64::from(sample?) / scale);
        }
        Ok(output)
    } else {
        let mut output = Vec::new();
        for sample in reader.into_samples::<i32>() {
            output.push(f64::from(sample?) / scale);
        }
        Ok(output)
    }
}

/// Read a REW text export (frequency, SPL, optional phase).
///
/// `.mdat`/`.req` paths are rejected before reading: those proprietary formats
/// are not parsed.
pub fn import_rew_file(path: impl AsRef<Path>) -> Result<RewExport, ImportError> {
    let path = path.as_ref();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        let lower = extension.to_ascii_lowercase();
        if lower == "mdat" || lower == "req" {
            return Err(ImportError::UnsupportedFormat(format!(
                ".{lower} is a proprietary REW format; export a text file (frequency, SPL, phase) instead"
            )));
        }
    }
    let text = std::fs::read_to_string(path)?;
    parse_rew_text(&text)
}

/// Parse REW text content.
///
/// Each data line starts with a number and has `frequency_Hz SPL_dB [phase_deg]`.
/// Commas and/or whitespace separate columns. Non-numeric lines are ignored as
/// headers, which is REW's documented rule. Malformed data lines, NaN values,
/// duplicate/decreasing frequencies and fewer than two points are line-numbered
/// errors.
pub fn parse_rew_text(text: &str) -> Result<RewExport, ImportError> {
    let mut points: Vec<RewPoint> = Vec::new();
    let mut phase_present = false;
    for (index, raw_line) in text.lines().enumerate() {
        let line_number = index + 1;
        if is_ignorable(raw_line) {
            continue;
        }
        let fields = split_columns(raw_line);
        if fields.is_empty() {
            continue;
        }
        let Ok(hz) = fields[0].parse::<f64>() else {
            // Not a data line: header/comment text.
            continue;
        };
        if !hz.is_finite() || hz <= 0.0 {
            return Err(ImportError::line(
                line_number,
                "frequency must be finite and greater than 0 Hz",
            ));
        }
        if fields.len() < 2 {
            return Err(ImportError::line(
                line_number,
                "expected frequency and SPL columns",
            ));
        }
        let spl_db = fields[1]
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| ImportError::line(line_number, "SPL is not a finite number"))?;
        let phase_deg = if fields.len() >= 3 {
            let phase = fields[2]
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| ImportError::line(line_number, "phase is not a finite number"))?;
            phase_present = true;
            Some(phase)
        } else {
            None
        };
        if let Some(previous) = points.last() {
            if hz <= previous.hz {
                return Err(ImportError::line(
                    line_number,
                    format!(
                        "frequencies must be strictly increasing ({} Hz after {} Hz)",
                        hz, previous.hz
                    ),
                ));
            }
        }
        points.push(RewPoint {
            hz,
            spl_db,
            phase_deg,
        });
    }
    if points.len() < 2 {
        return Err(ImportError::TooFewPoints(points.len()));
    }
    Ok(RewExport {
        points,
        phase_present,
    })
}

/// Errors from WAV and REW import.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("line {line}: {message}")]
    Line { line: usize, message: String },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("WAV decode error: {0}")]
    Wav(#[from] hound::Error),
    #[error("expected a mono WAV impulse response (got {0} channels)")]
    NotMono(u16),
    #[error("expected a mono or stereo WAV impulse response (got {0} channels)")]
    TooManyChannels(u16),
    #[error("unsupported WAV sample format {format:?} with {bits} bits")]
    UnsupportedSampleFormat {
        format: hound::SampleFormat,
        bits: u16,
    },
    #[error("WAV file contains no samples")]
    EmptyWav,
    #[error("WAV file contains a non-finite sample")]
    NonFiniteWav,
    #[error("WAV file has an incomplete sample frame")]
    IncompleteFrame,
    #[error("WAV file is longer than {0} s; an impulse response is a few seconds")]
    TooLong(f64),
    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),
    #[error("response file needs at least 2 points (got {0})")]
    TooFewPoints(usize),
}

impl ImportError {
    fn line(line: usize, message: impl Into<String>) -> Self {
        Self::Line {
            line,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use proptest::prelude::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const REW: &str = include_str!("../../../fixtures/room/rew/synthetic-response.txt");
    static NEXT_WAV: AtomicUsize = AtomicUsize::new(0);

    fn proptest_wav_path() -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "nf-room-proptest-{}-{}.wav",
            std::process::id(),
            NEXT_WAV.fetch_add(1, Ordering::Relaxed)
        ));
        path
    }

    fn exercise_wav_bytes(bytes: &[u8]) {
        let path = proptest_wav_path();
        std::fs::write(&path, bytes).expect("write temporary WAV");
        let _ = import_wav_channels(&path);
        let _ = import_wav_ir(&path);
        let _ = std::fs::remove_file(&path);
    }

    fn wav_header_only(spec: hound::WavSpec) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let writer = hound::WavWriter::new(&mut cursor, spec).expect("WAV writer");
        writer.finalize().expect("finalize header");
        cursor.into_inner()
    }

    fn valid_float_wav() -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::new(&mut cursor, spec).expect("float WAV");
        for sample in [0.0_f32, 0.25, -0.5, 0.1] {
            writer.write_sample(sample).expect("float sample");
        }
        writer.finalize().expect("float WAV finalize");
        cursor.into_inner()
    }

    fn valid_int_stereo_wav() -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut cursor, spec).expect("int WAV");
        for sample in [0_i16, i16::MAX / 2, i16::MIN, 1000] {
            writer.write_sample(sample).expect("int sample");
        }
        writer.finalize().expect("int WAV finalize");
        cursor.into_inner()
    }

    #[test]
    fn parses_rew_export_with_phase() {
        let export = parse_rew_text(REW).unwrap();
        assert!(export.phase_present);
        assert_eq!(export.points.len(), 9);
        assert_eq!(export.points[0].hz, 20.0);
        assert_eq!(export.points[0].phase_deg, Some(-3.0));
        assert!(export.points.windows(2).all(|pair| pair[0].hz < pair[1].hz));
    }

    #[test]
    fn parses_rew_export_without_phase() {
        let export = parse_rew_text("* exported\n20 -1.0\n1000 0.0\n20000 2.0\n").unwrap();
        assert!(!export.phase_present);
        assert_eq!(export.points.len(), 3);
        assert_eq!(export.frequencies(), vec![20.0, 1_000.0, 20_000.0]);
    }

    #[test]
    fn rew_errors_are_line_numbered() {
        let error = parse_rew_text("20 -1\n50 not-a-number\n").unwrap_err();
        match error {
            ImportError::Line { line, .. } => assert_eq!(line, 2),
            other => panic!("unexpected error {other:?}"),
        }
        let error = parse_rew_text("20 -1\n20 -2\n").unwrap_err();
        match error {
            ImportError::Line { line, .. } => assert_eq!(line, 2),
            other => panic!("unexpected error {other:?}"),
        }
        assert!(parse_rew_text("20 -1\n").is_err());
        assert!(parse_rew_text("20 NaN\n1000 0\n").is_err());
        assert!(parse_rew_text("0 -1\n1000 0\n").is_err());
    }

    #[test]
    fn proprietary_rew_formats_are_rejected() {
        let result = import_rew_file("/tmp/measurement.mdat");
        match result {
            Err(ImportError::UnsupportedFormat(message)) => {
                assert!(message.contains("proprietary"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    fn temp_path(tag: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "nf-room-{tag}-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        path
    }

    #[test]
    fn imports_mono_float_and_integer_wavs_without_normalising() {
        let path = temp_path("float");
        {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            };
            let mut writer = hound::WavWriter::create(&path, spec).unwrap();
            for sample in [0.0_f32, 0.25, -0.5, 0.1] {
                writer.write_sample(sample).unwrap();
            }
            writer.finalize().unwrap();
        }
        let imported = import_wav_ir(&path).unwrap();
        assert_eq!(imported.sample_rate, 48_000);
        assert_eq!(imported.samples.len(), 4);
        assert!((imported.peak - 0.5).abs() < 1e-7);
        assert_eq!(imported.duration_s, 4.0 / 48_000.0);
        std::fs::remove_file(&path).unwrap();

        let path = temp_path("int");
        {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 44_100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&path, spec).unwrap();
            writer.write_sample(i16::MAX / 2).unwrap();
            writer.write_sample(i16::MIN).unwrap();
            writer.finalize().unwrap();
        }
        let imported = import_wav_ir(&path).unwrap();
        assert!((imported.peak - 1.0).abs() < 1e-6);
        assert!((imported.samples[0] - 0.5).abs() < 1e-4);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn rejects_multichannel_wav() {
        let path = temp_path("stereo");
        {
            let spec = hound::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            };
            let mut writer = hound::WavWriter::create(&path, spec).unwrap();
            writer.write_sample(0.0_f32).unwrap();
            writer.write_sample(0.0_f32).unwrap();
            writer.finalize().unwrap();
        }
        assert!(matches!(import_wav_ir(&path), Err(ImportError::NotMono(2))));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn rejects_a_wav_longer_than_the_limit() {
        let path = temp_path("long");
        {
            // 61 s at 100 Hz keeps the file tiny.
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&path, spec).unwrap();
            for _ in 0..6_100 {
                writer.write_sample(0_i16).unwrap();
            }
            writer.finalize().unwrap();
        }
        assert!(matches!(
            import_wav_channels(&path),
            Err(ImportError::TooLong(limit)) if limit == MAX_WAV_SECONDS
        ));
        std::fs::remove_file(&path).unwrap();
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

        #[test]
        fn random_text_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
            let text = String::from_utf8_lossy(&bytes);
            let _ = parse_rew_text(&text);
        }

        #[test]
        fn mutated_rew_export_never_panics(text in mutated_text(REW)) {
            let _ = parse_rew_text(&text);
        }

        #[test]
        fn random_wav_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            exercise_wav_bytes(&bytes);
        }

        #[test]
        fn mutated_float_wav_never_panics(bytes in mutated_bytes(valid_float_wav())) {
            exercise_wav_bytes(&bytes);
        }

        #[test]
        fn mutated_int_stereo_wav_never_panics(bytes in mutated_bytes(valid_int_stereo_wav())) {
            exercise_wav_bytes(&bytes);
        }

        #[test]
        fn header_only_wav_never_panics(bytes in mutated_bytes(wav_header_only(hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        }))) {
            exercise_wav_bytes(&bytes);
        }

        #[test]
        fn generated_exports_parse(count in 2usize..50) {
            let mut text = String::from("* REW export\n");
            let mut hz = 20.0;
            for index in 0..count {
                text.push_str(&format!("{hz} {} {}\n", index as f64 * 0.1, index as f64));
                hz *= 1.1;
            }
            let export = parse_rew_text(&text).unwrap();
            prop_assert_eq!(export.points.len(), count);
        }
    }

    // Keep `Write` imported for older hound versions that need it for WavWriter.
    #[allow(dead_code)]
    fn _assert_write_is_used(mut writer: impl Write) {
        let _ = writer.flush();
    }
}
