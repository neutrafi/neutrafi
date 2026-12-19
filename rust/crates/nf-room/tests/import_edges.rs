//! WAV and REW import through the public API: sample scaling per format,
//! channel and length limits, and line-numbered REW text errors. Files are
//! written under a fresh temporary directory per test.

use nf_room::import::{
    import_rew_file, import_wav_channels, import_wav_ir, parse_rew_text, ImportError,
    MAX_WAV_SECONDS,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A fresh, empty directory for one test's files.
fn fresh_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nf-room-import-edges-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_i16(path: &Path, channels: u16, rate: u32, samples: &[i16]) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("writer");
    for sample in samples {
        writer.write_sample(*sample).expect("sample");
    }
    writer.finalize().expect("finalize");
}

fn assert_close(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (a, b) in got.iter().zip(want) {
        assert!((a - b).abs() < 1e-12, "{got:?} vs {want:?}");
    }
}

#[test]
fn sixteen_bit_pcm_is_scaled_by_two_to_the_fifteenth() {
    let dir = fresh_dir();
    let path = dir.join("room.wav");
    write_i16(&path, 1, 48_000, &[0, 16_384, -16_384, 32_767]);
    let ir = import_wav_ir(&path).expect("mono import");
    assert_eq!(ir.sample_rate, 48_000);
    assert_eq!(ir.source, "room.wav");
    assert_close(&ir.samples, &[0.0, 0.5, -0.5, 32_767.0 / 32_768.0]);
    assert!((ir.peak - 32_767.0 / 32_768.0).abs() < 1e-12);
    assert!((ir.duration_s - 4.0 / 48_000.0).abs() < 1e-12);
}

#[test]
fn thirty_two_bit_float_is_used_as_is_and_twenty_four_bit_scales_by_2_23() {
    let dir = fresh_dir();
    let float_path = dir.join("float.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&float_path, spec).unwrap();
    writer.write_sample(0.25_f32).unwrap();
    writer.write_sample(-1.0_f32).unwrap();
    writer.finalize().unwrap();
    assert_close(&import_wav_ir(&float_path).unwrap().samples, &[0.25, -1.0]);

    let int_path = dir.join("int24.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&int_path, spec).unwrap();
    writer.write_sample(1_i32 << 22).unwrap();
    writer.write_sample(-(1_i32 << 23)).unwrap();
    writer.finalize().unwrap();
    assert_close(&import_wav_ir(&int_path).unwrap().samples, &[0.5, -1.0]);
}

#[test]
fn stereo_files_are_refused_by_the_mono_reader_but_split_by_the_channel_reader() {
    let dir = fresh_dir();
    let path = dir.join("stereo.wav");
    write_i16(&path, 2, 48_000, &[16_384, 0, 0, -16_384]);
    assert!(matches!(import_wav_ir(&path), Err(ImportError::NotMono(2))));
    let split = import_wav_channels(&path).expect("stereo import");
    assert_eq!(split.channels.len(), 2);
    assert_close(&split.channels[0], &[0.5, 0.0]);
    assert_close(&split.channels[1], &[0.0, -0.5]);
}

#[test]
fn more_than_two_channels_are_refused() {
    let dir = fresh_dir();
    let path = dir.join("surround.wav");
    write_i16(&path, 3, 48_000, &[0, 0, 0]);
    assert!(matches!(
        import_wav_channels(&path),
        Err(ImportError::TooManyChannels(3))
    ));
}

#[test]
fn empty_and_non_finite_files_are_refused() {
    let dir = fresh_dir();
    let empty = dir.join("empty.wav");
    write_i16(&empty, 1, 48_000, &[]);
    assert!(matches!(import_wav_ir(&empty), Err(ImportError::EmptyWav)));

    let nan = dir.join("nan.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&nan, spec).unwrap();
    writer.write_sample(0.1_f32).unwrap();
    writer.write_sample(f32::NAN).unwrap();
    writer.finalize().unwrap();
    assert!(matches!(
        import_wav_ir(&nan),
        Err(ImportError::NonFiniteWav)
    ));
}

#[test]
fn a_stereo_data_chunk_that_is_not_whole_frames_is_a_decode_error() {
    // hound refuses to write half a frame, so the header and three samples
    // are written by hand.
    let dir = fresh_dir();
    let path = dir.join("odd.wav");
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36_u32 + 6).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&2_u16.to_le_bytes()); // stereo
    bytes.extend_from_slice(&48_000_u32.to_le_bytes());
    bytes.extend_from_slice(&192_000_u32.to_le_bytes());
    bytes.extend_from_slice(&4_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&6_u32.to_le_bytes());
    for sample in [1_i16, 2, 3] {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(&path, bytes).unwrap();
    // The WAV reader rejects a data chunk that is not whole frames before
    // the import sees it.
    assert!(matches!(
        import_wav_channels(&path),
        Err(ImportError::Wav(_))
    ));
}

#[test]
fn files_longer_than_the_limit_are_refused_before_reading_samples() {
    let dir = fresh_dir();
    let path = dir.join("long.wav");
    let seconds = MAX_WAV_SECONDS as usize + 1;
    write_i16(&path, 1, 8_000, &vec![0; 8_000 * seconds]);
    assert!(matches!(
        import_wav_ir(&path),
        Err(ImportError::TooLong(limit)) if limit == MAX_WAV_SECONDS
    ));
}

#[test]
fn a_missing_wav_file_reports_the_reader_error() {
    let dir = fresh_dir();
    let error = import_wav_ir(dir.join("absent.wav")).unwrap_err();
    assert!(matches!(error, ImportError::Wav(_)), "{error:?}");
}

#[test]
fn rew_text_reads_columns_and_ignores_header_lines() {
    let text = "Frequency Response\n# comment\n20 -1 10\n50 -2 -20\n";
    let export = parse_rew_text(text).expect("rew text");
    let hz: Vec<f64> = export.frequencies();
    assert_eq!(hz, vec![20.0, 50.0]);
    assert_eq!(export.magnitudes_db(), vec![-1.0, -2.0]);
    assert!(export.phase_present);
    assert_eq!(export.points[1].phase_deg, Some(-20.0));
}

#[test]
fn rew_text_without_phase_accepts_commas_and_reports_no_phase() {
    let export = parse_rew_text("20, -1\n50, -2\n").expect("comma text");
    assert!(!export.phase_present);
    assert!(export.points.iter().all(|point| point.phase_deg.is_none()));
}

#[test]
fn rew_text_errors_name_the_offending_line() {
    let bad_value = parse_rew_text("20 -1\n50 not-a-number\n").unwrap_err();
    assert!(
        matches!(bad_value, ImportError::Line { line: 2, .. }),
        "{bad_value:?}"
    );
    let not_increasing = parse_rew_text("20 -1\n20 -2\n").unwrap_err();
    assert!(
        matches!(not_increasing, ImportError::Line { line: 2, .. }),
        "{not_increasing:?}"
    );
    let one_point = parse_rew_text("20 -1\n").unwrap_err();
    assert!(
        matches!(one_point, ImportError::TooFewPoints(1)),
        "{one_point:?}"
    );
}

#[test]
fn rew_files_with_proprietary_extensions_are_refused_in_any_case() {
    for name in ["measurement.mdat", "measurement.REQ"] {
        let error = import_rew_file(Path::new(name)).unwrap_err();
        match error {
            ImportError::UnsupportedFormat(message) => {
                assert!(message.contains("proprietary"), "{message}");
            }
            other => panic!("{name}: unexpected {other:?}"),
        }
    }
}

#[test]
fn rew_text_files_are_read_from_disk() {
    let dir = fresh_dir();
    let path = dir.join("response.txt");
    std::fs::write(&path, "20 -1\n50 -2\n").unwrap();
    let export = import_rew_file(&path).expect("text export");
    assert_eq!(export.points.len(), 2);
}
