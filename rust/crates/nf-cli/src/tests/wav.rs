//! WAV input decoding and the processing report.

use super::*;

#[test]
fn process_wav_decodes_int24_and_int32_inputs() {
    let dir = temp_dir();
    for (bits, sample_format) in [
        (24, hound::SampleFormat::Int),
        (32, hound::SampleFormat::Int),
    ] {
        let input = dir.join(format!("in{bits}.wav"));
        let output = dir.join(format!("out{bits}.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: bits,
            sample_format,
        };
        let mut writer = hound::WavWriter::create(&input, spec).unwrap();
        let full_scale = (1_i64 << (bits - 1)) as f32;
        for frame in 0..100 {
            let value = if frame % 2 == 0 { 0.5 } else { -0.25 };
            writer.write_sample((value * full_scale) as i32).unwrap();
        }
        writer.finalize().unwrap();
        let report = process_wav_file(&input, &output, &GlobalEq::default()).unwrap();
        assert_eq!(report.frames, 100, "{bits}-bit");
        assert!(
            (report.input_peak - 0.5).abs() < 1e-4,
            "{bits}-bit {report:?}"
        );
        assert!(
            (report.output_peak - 0.5).abs() < 1e-4,
            "{bits}-bit {report:?}"
        );
    }
    fs::remove_dir_all(dir).ok();
}

#[test]
fn process_wav_rejects_unsupported_rates_and_depths() {
    let dir = temp_dir();
    let output = dir.join("out.wav");

    let low_rate = dir.join("low.wav");
    write_sine(&low_rate, 7_999, 1, 32, hound::SampleFormat::Float);
    let err = process_wav_file(&low_rate, &output, &GlobalEq::default()).unwrap_err();
    assert!(
        err.to_string().contains("unsupported sample rate 7999"),
        "{err}"
    );

    let float16 = dir.join("float16.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&float16, spec).unwrap();
    writer.write_sample(1000_i16).unwrap();
    writer.finalize().unwrap();
    let mut reader = hound::WavReader::open(&float16).unwrap();
    let mut header_spec = reader.spec();
    header_spec.sample_format = hound::SampleFormat::Float;
    let err = read_samples(&mut reader, header_spec).unwrap_err();
    assert!(
        err.to_string()
            .contains("float WAV must be 32-bit (got 16)"),
        "{err}"
    );

    let mut reader = hound::WavReader::open(&float16).unwrap();
    let mut eight = reader.spec();
    eight.bits_per_sample = 8;
    let err = read_samples(&mut reader, eight).unwrap_err();
    assert!(
        err.to_string()
            .contains("unsupported integer WAV bit depth 8"),
        "{err}"
    );
    fs::remove_dir_all(dir).ok();
}

#[test]
fn process_wav_reports_channel_limits() {
    let dir = temp_dir();
    let input = dir.join("many.wav");
    let spec = hound::WavSpec {
        channels: (MAX_CHANNELS + 1) as u16,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&input, spec).unwrap();
    for _ in 0..=MAX_CHANNELS {
        writer.write_sample(0.0_f32).unwrap();
    }
    writer.finalize().unwrap();
    let err = process_wav_file(&input, &dir.join("o.wav"), &GlobalEq::default()).unwrap_err();
    assert!(
        err.to_string()
            .contains(&format!("unsupported channel count {}", MAX_CHANNELS + 1)),
        "{err}"
    );
    fs::remove_dir_all(dir).ok();
}

#[test]
fn process_wav_reports_missing_file_context() {
    let dir = temp_dir();
    let err = process_wav_file(
        &dir.join("absent.wav"),
        &dir.join("o.wav"),
        &GlobalEq::default(),
    )
    .unwrap_err();
    assert!(format!("{err:#}").starts_with("opening "), "{err:#}");
    fs::remove_dir_all(dir).ok();
}
