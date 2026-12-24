use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir() -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // Tests run in parallel; a per-process counter keeps directories unique
    // even when two calls observe the same clock reading.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "neutrafi-tools-{}-{nonce}-{seq}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_sine(
    path: &Path,
    sample_rate: u32,
    channels: u16,
    bits: u16,
    format: hound::SampleFormat,
) {
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: bits,
        sample_format: format,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for frame in 0..sample_rate {
        let value =
            (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / sample_rate as f32).sin() * 0.1;
        for _ in 0..channels {
            match format {
                hound::SampleFormat::Float => writer.write_sample(value).unwrap(),
                hound::SampleFormat::Int => {
                    let scaled = (value * 32_768.0) as i16;
                    writer.write_sample(scaled).unwrap();
                }
            }
        }
    }
    writer.finalize().unwrap();
}

#[test]
fn flat_response_is_zero() {
    let eq = GlobalEq::default();
    let engine = EqEngine::new(48_000, 2, eq).unwrap();
    for db in engine.response_curve(&[20.0, 1_000.0, 20_000.0]) {
        assert!(db.abs() < 0.001);
    }
}

#[test]
fn graphic_boost_processes_wav() {
    let dir = temp_dir();
    let input = dir.join("in.wav");
    let output = dir.join("out.wav");
    write_sine(&input, 48_000, 2, 32, hound::SampleFormat::Float);
    let eq = parse("GraphicEQ: 100 0; 1000 6; 10000 0").unwrap();
    let report = process_wav_file(&input, &output, &eq).unwrap();
    assert_eq!(report.frames, 48_000);
    assert_eq!(report.channels, 2);
    assert!(report.output_peak > report.input_peak * 1.5, "{report:?}");
    let mut reader = hound::WavReader::open(&output).unwrap();
    assert_eq!(reader.spec().bits_per_sample, 32);
    assert_eq!(reader.spec().sample_format, hound::SampleFormat::Float);
    assert_eq!(reader.samples::<f32>().count(), 48_000 * 2);
    fs::remove_dir_all(dir).ok();
}

#[test]
fn i16_input_is_converted_and_processed() {
    let dir = temp_dir();
    let input = dir.join("in16.wav");
    let output = dir.join("out.wav");
    write_sine(&input, 44_100, 1, 16, hound::SampleFormat::Int);
    let eq = GlobalEq::default();
    let report = process_wav_file(&input, &output, &eq).unwrap();
    assert_eq!(report.frames, 44_100);
    assert_eq!(report.channels, 1);
    assert!(report.input_peak > 0.09 && report.input_peak < 0.11);
    fs::remove_dir_all(dir).ok();
}

#[test]
fn apo_json_round_trip() {
    let dir = temp_dir();
    let apo = dir.join("eq.txt");
    let json = dir.join("eq.json");
    let back = dir.join("back.txt");
    fs::write(
        &apo,
        "Preamp: -3 dB\nFilter: ON PK Fc 1000 Hz Gain 2 dB Q 1\n",
    )
    .unwrap();
    let eq = parse(&fs::read_to_string(&apo).unwrap()).unwrap();
    fs::write(&json, serde_json::to_string_pretty(&eq).unwrap()).unwrap();
    let loaded: GlobalEq = serde_json::from_str(&fs::read_to_string(&json).unwrap()).unwrap();
    fs::write(&back, export(&loaded)).unwrap();
    assert!(fs::read_to_string(&back).unwrap().contains("Filter: ON PK"));
    fs::remove_dir_all(dir).ok();
}

#[test]
fn demo_file_is_stereo_f32() {
    let dir = temp_dir();
    let path = dir.join("demo.wav");
    demo_file(&path).unwrap();
    let reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.spec().sample_rate, 48_000);
    assert_eq!(reader.spec().sample_format, hound::SampleFormat::Float);
    assert_eq!(reader.len(), 48_000 * 3 * 2);
    fs::remove_dir_all(dir).ok();
}

#[test]
fn imported_profile_is_valid_and_uses_the_file_hash() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/headphones/synthetic-parametric.txt");
    let correction = import_file(&path, "My HD 600").unwrap();
    let profile = build_imported_profile(
        "My HD 600".to_string(),
        correction,
        "any".to_string(),
        "any".to_string(),
        48_000,
        vec!["L".to_string(), "R".to_string()],
    )
    .unwrap();
    profile.validate().unwrap();
    // The app plays the Target of the output, so the import adds none.
    assert_eq!(profile.eq.target.preset, nf_target::TargetPreset::Flat);
    assert_eq!(profile.safety.headroom_db, 5.5);
    assert_eq!(profile.provenance.len(), 1);
    assert!(profile.provenance[0]
        .source
        .contains("synthetic-parametric.txt"));
    assert_eq!(
        profile.provenance[0].sha256,
        "97ead2eed70156bcbc0af9ba43a9edde4d935adc22138ee90dcf86b6994d73d1"
    );
}

#[test]
fn civil_dates_cover_epoch_and_leap_day() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(19_723), (2024, 1, 1));
    assert_eq!(civil_from_days(19_782), (2024, 2, 29));
}

#[test]
fn utc_timestamp_has_the_expected_shape() {
    let timestamp = utc_now_iso8601();
    assert_eq!(timestamp.len(), 20);
    assert!(timestamp.ends_with('Z'));
    assert_eq!(&timestamp[4..5], "-");
    assert_eq!(&timestamp[10..11], "T");
}

mod describe;
mod run;
mod wav;
