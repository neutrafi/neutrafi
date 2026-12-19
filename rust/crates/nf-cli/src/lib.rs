//! Offline EQ and profile tools behind `neutrafi tools`.
//!
//! [`ToolsCommand`] is the clap subcommand the desktop CLI mounts, and
//! [`ToolsCommand::run`] executes it. It covers the EQ response curve, WAV
//! processing, Equalizer APO and JSON conversion, Profile validation, Target
//! sampling and headphone import, without the app or any audio device.

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use nf_apo::{export, parse};
use nf_eq::{response_frequencies, EqEngine, GlobalEq, MAX_CHANNELS};
use nf_headphone::import_file;
use nf_profile::{
    Correction, HeadphoneCorrection, HeadphoneCorrectionKind, LatencyMode, OutputBinding, Profile,
    ProfileEq, ProvenanceEntry, Safety, PROFILE_KIND, SCHEMA_VERSION,
};
use nf_target::{sample, TargetParams};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Subcommand)]
pub enum ToolsCommand {
    /// Print the combined EQ magnitude response.
    Response {
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long, default_value_t = 48_000)]
        sample_rate: u32,
        #[arg(long, default_value_t = 128)]
        points: usize,
        #[arg(long)]
        json: bool,
    },
    /// Apply the EQ to a WAV file and write a 32-bit float WAV.
    ProcessWav {
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Convert an Equalizer APO configuration to Neutrafi JSON.
    ApoToJson {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Convert Neutrafi JSON back to an Equalizer APO configuration.
    JsonToApo {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Write a 3 s, 1 kHz, -20 dBFS stereo test WAV.
    Demo {
        #[arg(long)]
        output: PathBuf,
    },
    /// Profile document tools.
    Profile {
        #[command(subcommand)]
        command: ProfileCommand,
    },
    /// Preference target tools.
    Target {
        #[command(subcommand)]
        command: TargetCommand,
    },
    /// Headphone-correction import.
    Headphone {
        #[command(subcommand)]
        command: HeadphoneCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProfileCommand {
    /// Validate a Profile JSON file and print a summary.
    Validate { file: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum TargetCommand {
    /// Sample the authored Preference target curve.
    Sample {
        /// Low-shelf gain at 105 Hz, -6..+12 dB.
        #[arg(long, default_value_t = 6.0, allow_hyphen_values = true)]
        bass: f64,
        /// Tilt at 20 kHz anchored at 1 kHz, -12..+6 dB.
        #[arg(long, default_value_t = -6.0, allow_hyphen_values = true)]
        tilt: f64,
        /// High-shelf gain at 10 kHz, -6..+6 dB.
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        treble: f64,
        /// Number of log-spaced samples from 20 Hz to 20 kHz.
        #[arg(long, default_value_t = 32)]
        points: usize,
        /// Emit JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum HeadphoneCommand {
    /// Import a ParametricEQ/GraphicEQ/CSV file into a new portable Profile.
    Import {
        /// User-supplied correction file.
        file: PathBuf,
        /// User-supplied model name, for example "My HD 600".
        #[arg(long)]
        name: String,
        /// Output Profile JSON path.
        #[arg(long)]
        out: PathBuf,
        /// Output platform binding (any, macos, windows, linux).
        #[arg(long, default_value = "any")]
        platform: String,
        /// Output device UID binding; "any" means not device-specific.
        #[arg(long, default_value = "any")]
        device_uid: String,
        /// Native sample rate for the profile.
        #[arg(long, default_value_t = 48_000)]
        sample_rate: u32,
        /// Comma-separated channel labels.
        #[arg(long, value_delimiter = ',', default_value = "L,R")]
        channel_map: Vec<String>,
    },
}

#[derive(Debug, Serialize)]
struct ResponsePoint {
    hz: f32,
    db: f32,
}

#[derive(Debug, Serialize)]
struct ResponseDocument {
    #[serde(rename = "sampleRate")]
    sample_rate: u32,
    points: Vec<ResponsePoint>,
}

#[derive(Debug, Serialize)]
struct TargetSamplePoint {
    hz: f32,
    db: f64,
}

#[derive(Debug, Serialize)]
struct TargetSampleDocument {
    #[serde(rename = "bassDb")]
    bass_db: f64,
    #[serde(rename = "tiltDbAt20k")]
    tilt_db_at_20k: f64,
    #[serde(rename = "trebleDb")]
    treble_db: f64,
    points: Vec<TargetSamplePoint>,
}

impl ToolsCommand {
    /// Run one offline tool subcommand.
    pub fn run(self) -> Result<()> {
        match self {
            ToolsCommand::Response {
                config,
                sample_rate,
                points,
                json,
            } => {
                let eq = load_config(config.as_deref())?;
                let engine = EqEngine::new(sample_rate, 2, eq)?;
                let frequencies = response_frequencies(20.0, 20_000.0, points.max(2));
                let values = engine.response_curve(&frequencies);
                if json {
                    let document = ResponseDocument {
                        sample_rate,
                        points: frequencies
                            .iter()
                            .copied()
                            .zip(values.iter().copied())
                            .map(|(hz, db)| ResponsePoint { hz, db })
                            .collect(),
                    };
                    println!("{}", serde_json::to_string_pretty(&document)?);
                } else {
                    println!("{:>10}  {:>8}", "Hz", "dB");
                    for (hz, db) in frequencies.iter().zip(values.iter()) {
                        println!("{hz:>10.1}  {db:>8.2}");
                    }
                }
            }
            ToolsCommand::ProcessWav {
                config,
                input,
                output,
            } => {
                let eq = load_config(config.as_deref())?;
                let report = process_wav_file(&input, &output, &eq)?;
                println!(
                    "{} frames, {} channels, {} Hz; peak {:.5} -> {:.5}",
                    report.frames,
                    report.channels,
                    report.sample_rate,
                    report.input_peak,
                    report.output_peak
                );
            }
            ToolsCommand::ApoToJson { input, output } => {
                let text = fs::read_to_string(&input)
                    .with_context(|| format!("reading {}", input.display()))?;
                let eq = parse(&text)?;
                let json = serde_json::to_string_pretty(&eq)?;
                fs::write(&output, json)
                    .with_context(|| format!("writing {}", output.display()))?;
                println!("wrote {}", output.display());
            }
            ToolsCommand::JsonToApo { input, output } => {
                let json = fs::read_to_string(&input)
                    .with_context(|| format!("reading {}", input.display()))?;
                let eq: GlobalEq = serde_json::from_str(&json)
                    .with_context(|| format!("parsing {}", input.display()))?;
                eq.validate()?;
                fs::write(&output, export(&eq))
                    .with_context(|| format!("writing {}", output.display()))?;
                println!("wrote {}", output.display());
            }
            ToolsCommand::Demo { output } => {
                demo_file(&output)?;
                println!("wrote {}", output.display());
            }
            ToolsCommand::Profile { command } => match command {
                ProfileCommand::Validate { file } => {
                    let profile = Profile::load(&file)
                        .with_context(|| format!("validating {}", file.display()))?;
                    print_profile_summary(&profile);
                }
            },
            ToolsCommand::Target { command } => match command {
                TargetCommand::Sample {
                    bass,
                    tilt,
                    treble,
                    points,
                    json,
                } => {
                    let params = TargetParams {
                        bass_db: bass,
                        tilt_db_at_20k: tilt,
                        treble_db: treble,
                    };
                    params.validate().context("invalid target parameters")?;
                    let frequencies = response_frequencies(20.0, 20_000.0, points.max(2));
                    let inputs: Vec<f64> = frequencies.iter().map(|hz| f64::from(*hz)).collect();
                    let values = sample(&params, &inputs);
                    if json {
                        let document = TargetSampleDocument {
                            bass_db: params.bass_db,
                            tilt_db_at_20k: params.tilt_db_at_20k,
                            treble_db: params.treble_db,
                            points: frequencies
                                .iter()
                                .copied()
                                .zip(values.iter().copied())
                                .map(|(hz, db)| TargetSamplePoint { hz, db })
                                .collect(),
                        };
                        println!("{}", serde_json::to_string_pretty(&document)?);
                    } else {
                        println!("{:>10}  {:>8}", "Hz", "dB");
                        for (hz, db) in frequencies.iter().zip(values.iter()) {
                            println!("{hz:>10.1}  {db:>8.2}");
                        }
                    }
                }
            },
            ToolsCommand::Headphone { command } => match command {
                HeadphoneCommand::Import {
                    file,
                    name,
                    out,
                    platform,
                    device_uid,
                    sample_rate,
                    channel_map,
                } => {
                    let correction = import_file(&file, &name)
                        .with_context(|| format!("importing {}", file.display()))?;
                    let profile = build_imported_profile(
                        name,
                        correction,
                        platform,
                        device_uid,
                        sample_rate,
                        channel_map,
                    )?;
                    profile
                        .save(&out)
                        .with_context(|| format!("writing {}", out.display()))?;
                    println!(
                        "wrote {} (profile {}, {} bands/points)",
                        out.display(),
                        profile.id,
                        match &profile.correction {
                            Correction::Headphone(correction) =>
                                correction.bands.len() + correction.points.len(),
                            _ => 0,
                        }
                    );
                }
            },
        }
        Ok(())
    }
}

fn load_config(path: Option<&Path>) -> Result<GlobalEq> {
    match path {
        None => Ok(GlobalEq::default()),
        Some(path) => {
            let text =
                fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            Ok(parse(&text)?)
        }
    }
}

#[derive(Debug)]
struct ProcessReport {
    frames: usize,
    channels: usize,
    sample_rate: u32,
    input_peak: f32,
    output_peak: f32,
}

fn process_wav_file(input: &Path, output: &Path, eq: &GlobalEq) -> Result<ProcessReport> {
    let mut reader =
        hound::WavReader::open(input).with_context(|| format!("opening {}", input.display()))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    if channels == 0 || channels > MAX_CHANNELS {
        bail!("unsupported channel count {channels}");
    }
    if !(8_000..=384_000).contains(&spec.sample_rate) {
        bail!("unsupported sample rate {}", spec.sample_rate);
    }

    let samples = read_samples(&mut reader, spec)?;
    let frames = samples.len() / channels;
    let input_peak = samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    let mut engine = EqEngine::new(spec.sample_rate, channels, eq.clone())?;
    let mut processed = samples;
    engine.process_interleaved(&mut processed)?;
    let output_peak = processed
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));

    let output_spec = hound::WavSpec {
        channels: channels as u16,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(output, output_spec)
        .with_context(|| format!("creating {}", output.display()))?;
    for sample in processed {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;

    Ok(ProcessReport {
        frames,
        channels,
        sample_rate: spec.sample_rate,
        input_peak,
        output_peak,
    })
}

fn read_samples(
    reader: &mut hound::WavReader<std::io::BufReader<std::fs::File>>,
    spec: hound::WavSpec,
) -> Result<Vec<f32>> {
    match spec.sample_format {
        hound::SampleFormat::Float => {
            if spec.bits_per_sample != 32 {
                bail!("float WAV must be 32-bit (got {})", spec.bits_per_sample);
            }
            Ok(reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?)
        }
        hound::SampleFormat::Int => match spec.bits_per_sample {
            16 => Ok(reader
                .samples::<i16>()
                .map(|sample| sample.map(|value| value as f32 / 32_768.0))
                .collect::<Result<Vec<_>, _>>()?),
            24 => Ok(reader
                .samples::<i32>()
                .map(|sample| sample.map(|value| value as f32 / 8_388_608.0))
                .collect::<Result<Vec<_>, _>>()?),
            32 => Ok(reader
                .samples::<i32>()
                .map(|sample| sample.map(|value| value as f32 / 2_147_483_648.0))
                .collect::<Result<Vec<_>, _>>()?),
            bits => bail!("unsupported integer WAV bit depth {bits}; use f32, i16, i24 or i32"),
        },
    }
}

fn demo_file(output: &Path) -> Result<()> {
    let sample_rate = 48_000;
    let seconds = 3;
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(output, spec)
        .with_context(|| format!("creating {}", output.display()))?;
    let amplitude = 10.0_f32.powf(-20.0 / 20.0);
    for frame in 0..(sample_rate * seconds) {
        let value = (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / sample_rate as f32)
            .sin()
            * amplitude;
        writer.write_sample(value)?;
        writer.write_sample(value)?;
    }
    writer.finalize()?;
    Ok(())
}

fn build_imported_profile(
    name: String,
    correction: HeadphoneCorrection,
    platform: String,
    device_uid: String,
    sample_rate: u32,
    channel_map: Vec<String>,
) -> Result<Profile> {
    let sha256 = correction.file_sha256.clone();
    let source = correction.source.clone();
    let headroom_db = correction.suggested_headroom_db();
    let id = format!("prf_{}", &sha256[..12]);
    let profile = Profile {
        schema_version: SCHEMA_VERSION,
        kind: PROFILE_KIND.to_string(),
        id,
        name: name.clone(),
        output: OutputBinding {
            platform,
            device_uid,
            sample_rate,
            channel_map,
        },
        correction: Correction::Headphone(correction),
        eq: ProfileEq::default(),
        safety: Safety {
            headroom_db,
            auto_gain: true,
            limiter_ceiling_dbfs: -0.3,
        },
        latency_mode: LatencyMode::ZeroLatency,
        provenance: vec![ProvenanceEntry {
            source: format!("{name} ({source})"),
            licence: "user-supplied; source terms apply".to_string(),
            retrieved_at: utc_now_iso8601(),
            sha256,
        }],
        extra: BTreeMap::new(),
    };
    profile
        .validate()
        .context("the imported profile does not validate")?;
    Ok(profile)
}

fn print_profile_summary(profile: &Profile) {
    println!(
        "valid profile `{}` ({}, schema v{})",
        profile.name, profile.id, profile.schema_version
    );
    println!(
        "  output: {} / {} @ {} Hz [{}]",
        profile.output.platform,
        profile.output.device_uid,
        profile.output.sample_rate,
        profile.output.channel_map.join(", ")
    );
    println!("  correction: {}", describe_correction(&profile.correction));
    let target = &profile.eq.target;
    let params = target.resolved_params();
    println!(
        "  target: {} (bass {:+.1} dB, tilt {:+.1} dB at 20 kHz, treble {:+.1} dB)",
        target.preset.label(),
        params.bass_db,
        params.tilt_db_at_20k,
        params.treble_db
    );
    println!(
        "  safety: headroom {:.1} dB, auto gain {}, ceiling {:.1} dBFS",
        profile.safety.headroom_db, profile.safety.auto_gain, profile.safety.limiter_ceiling_dbfs
    );
    println!(
        "  latency: {}",
        match profile.latency_mode {
            LatencyMode::ZeroLatency => "zero latency",
            LatencyMode::Balanced => "balanced",
            LatencyMode::LinearPhase => "linear phase",
        }
    );
    println!("  provenance: {} entries", profile.provenance.len());
}

fn describe_correction(correction: &Correction) -> String {
    match correction {
        Correction::None => "none".to_string(),
        Correction::Headphone(correction) => format!(
            "headphone {} `{}` from {} (preamp {:+.1} dB)",
            match correction.kind {
                HeadphoneCorrectionKind::Parametric => "parametric",
                HeadphoneCorrectionKind::Graphic => "graphic",
                HeadphoneCorrectionKind::Response => "response",
            },
            correction.model_name,
            correction.source,
            correction.preamp_db
        ),
        Correction::Room(room) => format!("room {} ({})", room.profile_id, room.path),
    }
}

fn utc_now_iso8601() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let day_seconds = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = day_seconds / 3_600;
    let minute = (day_seconds % 3_600) / 60;
    let second = day_seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm (public domain).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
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
            let value = (2.0 * std::f32::consts::PI * 1_000.0 * frame as f32 / sample_rate as f32)
                .sin()
                * 0.1;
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
        assert_eq!(
            profile.eq.target.preset,
            nf_target::TargetPreset::Preference
        );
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
}
