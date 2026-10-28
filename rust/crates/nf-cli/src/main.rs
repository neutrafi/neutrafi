use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use nf_apo::{export, parse};
use nf_eq::{response_frequencies, EqEngine, GlobalEq, MAX_CHANNELS};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Parser)]
#[command(name = "nf-eq", about = "Neutrafi global equalizer")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Response {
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
        Command::ProcessWav {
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
        Command::ApoToJson { input, output } => {
            let text = fs::read_to_string(&input)
                .with_context(|| format!("reading {}", input.display()))?;
            let eq = parse(&text)?;
            let json = serde_json::to_string_pretty(&eq)?;
            fs::write(&output, json).with_context(|| format!("writing {}", output.display()))?;
            println!("wrote {}", output.display());
        }
        Command::JsonToApo { input, output } => {
            let json = fs::read_to_string(&input)
                .with_context(|| format!("reading {}", input.display()))?;
            let eq: GlobalEq = serde_json::from_str(&json)
                .with_context(|| format!("parsing {}", input.display()))?;
            eq.validate()?;
            fs::write(&output, export(&eq))
                .with_context(|| format!("writing {}", output.display()))?;
            println!("wrote {}", output.display());
        }
        Command::Demo { output } => {
            demo_file(&output)?;
            println!("wrote {}", output.display());
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("nf-eq-cli-{}-{nonce}", std::process::id()));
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
}
