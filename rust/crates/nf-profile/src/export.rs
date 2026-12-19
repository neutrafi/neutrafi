//! Export of a saved room correction as CamillaDSP YAML and as impulse-response
//! samples. Pure: the caller gets text or samples back and writes the file.

use crate::{Correction, Profile, RoomRef};
use nf_eq::{BiquadCoeffs, FilterKind};

/// Why a profile cannot be exported in a room-correction format.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("profile `{id}` has no room correction")]
    NotRoom { id: String },
    #[error("sample rate {sample_rate} Hz is outside 8000 to 384000 Hz")]
    SampleRate { sample_rate: u32 },
}

fn room_ref(profile: &Profile) -> Result<&RoomRef, ExportError> {
    match &profile.correction {
        Correction::Room(room) => Ok(room),
        _ => Err(ExportError::NotRoom {
            id: profile.id.clone(),
        }),
    }
}

fn camilla_filter_type(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Peaking => "Peaking",
        FilterKind::LowShelf => "Lowshelf",
        FilterKind::HighShelf => "Highshelf",
        FilterKind::LowPass => "Lowpass",
        FilterKind::HighPass => "Highpass",
        FilterKind::Notch => "Notch",
        FilterKind::BandPass => "Bandpass",
        FilterKind::AllPass => "Allpass",
    }
}

/// CamillaDSP 4.1 YAML filter and two-channel pipeline text for a profile.
pub fn camilla_yaml(profile: &Profile) -> Result<String, ExportError> {
    let room = room_ref(profile)?;
    let title = profile
        .name
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(|c: char| c.is_control(), " ");
    let mut text = String::new();
    text.push_str("---\n");
    text.push_str(&format!("title: \"{title}\"\n"));
    text.push_str("description: \"Neutrafi correction; CamillaDSP 4.1 format\"\n");
    text.push_str("filters:\n");
    text.push_str("  preamp:\n    type: Gain\n    parameters:\n");
    text.push_str(&format!(
        "      gain: {:.2}\n      scale: dB\n",
        f64::from(room.preamp_db)
    ));
    let mut names: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    let mut count = 0usize;
    for band in &room.bands {
        if !band.enabled {
            continue;
        }
        count += 1;
        let name = format!("band_{count}");
        text.push_str(&format!("  {name}:\n    type: Biquad\n    parameters:\n"));
        text.push_str(&format!(
            "      type: {}\n      freq: {:.3}\n",
            camilla_filter_type(band.kind),
            f64::from(band.frequency_hz)
        ));
        if band.kind.uses_gain() {
            text.push_str(&format!("      gain: {:.3}\n", f64::from(band.gain_db)));
        }
        text.push_str(&format!("      q: {:.3}\n", f64::from(band.q)));
        match band.channel {
            nf_eq::Channel::Both => {
                names[0].push(name.clone());
                names[1].push(name);
            }
            nf_eq::Channel::Left => names[0].push(name),
            nf_eq::Channel::Right => names[1].push(name),
        }
    }
    let delays = [room.channel_delay_ms.left, room.channel_delay_ms.right];
    for (channel, (label, ms)) in ["left", "right"].into_iter().zip(delays).enumerate() {
        if ms > 0.0 {
            let name = format!("delay_{label}");
            text.push_str(&format!(
                "  {name}:\n    type: Delay\n    parameters:\n      delay: {:.4}\n      unit: ms\n      subsample: true\n",
                f64::from(ms)
            ));
            names[channel].push(name);
        }
    }
    text.push_str("\npipeline:\n");
    for (channel, channel_names) in names.iter().enumerate() {
        text.push_str("  - type: Filter\n");
        text.push_str(&format!("    channels: [{channel}]\n"));
        text.push_str("    names:\n");
        text.push_str("      - preamp\n");
        for name in channel_names {
            text.push_str(&format!("      - {name}\n"));
        }
    }
    Ok(text)
}

/// Per-channel impulse response of the saved filters at `sample_rate`, and
/// whether the output needs two channels.
pub fn impulse_channels(
    profile: &Profile,
    sample_rate: u32,
) -> Result<(Vec<Vec<f64>>, bool), ExportError> {
    if !(8_000..=384_000).contains(&sample_rate) {
        return Err(ExportError::SampleRate { sample_rate });
    }
    let room = room_ref(profile)?;
    let mut plans: [Vec<BiquadCoeffs>; 2] = [Vec::new(), Vec::new()];
    let mut stereo = false;
    for band in &room.bands {
        if !band.enabled {
            continue;
        }
        let coefficients = BiquadCoeffs::new(
            band.kind,
            sample_rate as f32,
            band.frequency_hz,
            band.gain_db,
            band.q,
        );
        match band.channel {
            nf_eq::Channel::Both => {
                plans[0].push(coefficients);
                plans[1].push(coefficients);
            }
            nf_eq::Channel::Left => {
                stereo = true;
                plans[0].push(coefficients);
            }
            nf_eq::Channel::Right => {
                stereo = true;
                plans[1].push(coefficients);
            }
        }
    }
    // shortcut: whole-sample arrival delay (within half a sample); use a
    // fractional delay if exports must match the engine's exact delay.
    let delays = [room.channel_delay_ms.left, room.channel_delay_ms.right]
        .map(|ms| (f64::from(ms.max(0.0)) * f64::from(sample_rate) / 1_000.0).round() as usize);
    let stereo = stereo || delays[0] != delays[1];
    let used_channels = if stereo { 2 } else { 1 };
    // Four seconds lets a low, narrow band ring out; the silent tail is trimmed below.
    let length = sample_rate as usize * 4 + delays[0].max(delays[1]);
    let gain = 10.0_f64.powf(f64::from(room.preamp_db) / 20.0);
    let mut channels = Vec::with_capacity(used_channels);
    for (plan, delay) in plans.into_iter().zip(delays).take(used_channels) {
        let mut states = vec![(0.0_f64, 0.0_f64); plan.len()];
        let mut samples = vec![0.0_f64; length];
        for (index, output) in samples.iter_mut().enumerate() {
            let mut value = if index == delay { 1.0 } else { 0.0 };
            for (coefficients, (z1, z2)) in plan.iter().zip(states.iter_mut()) {
                let next = coefficients.b0 * value + *z1;
                *z1 = coefficients.b1 * value - coefficients.a1 * next + *z2;
                *z2 = coefficients.b2 * value - coefficients.a2 * next;
                value = next;
            }
            *output = value * gain;
        }
        channels.push(samples);
    }
    // Keep everything above -180 dBFS, and at least 1024 samples.
    let end = channels
        .iter()
        .filter_map(|samples| samples.iter().rposition(|sample| sample.abs() > 1e-9))
        .max()
        .unwrap_or(0);
    for samples in &mut channels {
        samples.truncate((end + 1).max(1024));
    }
    Ok((channels, stereo))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LatencyMode, OutputBinding, ProfileEq, Safety, TargetRef};
    use nf_eq::ParametricBand;
    use nf_target::TargetPreset;

    fn known_profile(bands: Vec<ParametricBand>, preamp_db: f32) -> Profile {
        Profile {
            schema_version: crate::SCHEMA_VERSION,
            kind: crate::PROFILE_KIND.to_string(),
            id: "known-filter".to_string(),
            name: "Known filter".to_string(),
            output: OutputBinding::portable(48_000),
            correction: Correction::Room(RoomRef {
                channel_delay_ms: Default::default(),
                profile_id: "known-filter".to_string(),
                path: "room/known-filter/profile.json".to_string(),
                sha256: "a".repeat(64),
                bands,
                preamp_db,
                target: None,
                saved_targets: Vec::new(),
            }),
            eq: ProfileEq {
                target: TargetRef::from_preset(TargetPreset::Flat),
                user_eq: nf_eq::GlobalEq::default(),
            },
            safety: Safety::default(),
            latency_mode: LatencyMode::ZeroLatency,
            provenance: Vec::new(),
            extra: Default::default(),
        }
    }

    #[test]
    fn camilla_dsp_text_for_a_known_profile_matches_the_4_1_format() {
        let profile = known_profile(
            vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 320.0,
                gain_db: -6.0,
                q: 2.0,
                channel: nf_eq::Channel::Both,
            }],
            -1.5,
        );
        let text = camilla_yaml(&profile).expect("yaml");
        let expected = r#"---
title: "Known filter"
description: "Neutrafi correction; CamillaDSP 4.1 format"
filters:
  preamp:
    type: Gain
    parameters:
      gain: -1.50
      scale: dB
  band_1:
    type: Biquad
    parameters:
      type: Peaking
      freq: 320.000
      gain: -6.000
      q: 2.000

pipeline:
  - type: Filter
    channels: [0]
    names:
      - preamp
      - band_1
  - type: Filter
    channels: [1]
    names:
      - preamp
      - band_1
"#;
        assert_eq!(text, expected);
    }

    #[test]
    fn exports_keep_the_arrival_delay_and_ring_out() {
        let mut profile = known_profile(
            vec![ParametricBand {
                enabled: true,
                kind: FilterKind::Peaking,
                frequency_hz: 30.0,
                gain_db: -8.0,
                q: 8.0,
                channel: nf_eq::Channel::Both,
            }],
            0.0,
        );
        profile.name = "Desk \"A\"\\B".to_string();
        if let Correction::Room(room) = &mut profile.correction {
            room.channel_delay_ms.right = 0.5;
        }

        let text = camilla_yaml(&profile).expect("yaml");
        assert!(text.contains("title: \"Desk \\\"A\\\"\\\\B\"\n"), "{text}");
        assert!(text.contains(
            "  delay_right:\n    type: Delay\n    parameters:\n      delay: 0.5000\n      unit: ms\n      subsample: true\n"
        ));
        assert!(text.ends_with(
            "    channels: [1]\n    names:\n      - preamp\n      - band_1\n      - delay_right\n"
        ));
        assert!(!text.contains("delay_left"));

        let (channels, stereo) = impulse_channels(&profile, 48_000).expect("impulse");
        assert!(stereo);
        let first = |samples: &[f64]| samples.iter().position(|sample| sample.abs() > 1e-12);
        assert_eq!(first(&channels[0]), Some(0));
        assert_eq!(first(&channels[1]), Some(24));
        // The tail is kept until it falls below -180 dB, past the old half second.
        assert!(channels[0].len() > 24_000, "{}", channels[0].len());
        assert!(channels[0].len() < 4 * 48_000);
        assert_eq!(channels[0].len(), channels[1].len());
    }

    #[test]
    fn a_profile_without_room_correction_is_refused() {
        let mut profile = known_profile(Vec::new(), 0.0);
        profile.correction = Correction::None;
        assert_eq!(
            camilla_yaml(&profile),
            Err(ExportError::NotRoom {
                id: "known-filter".to_string()
            })
        );
        assert_eq!(
            impulse_channels(&profile, 48_000).map(|_| ()),
            Err(ExportError::NotRoom {
                id: "known-filter".to_string()
            })
        );
    }

    #[test]
    fn impulse_export_refuses_a_sample_rate_outside_the_range() {
        let profile = known_profile(Vec::new(), 0.0);
        assert_eq!(
            impulse_channels(&profile, 7_999).map(|_| ()),
            Err(ExportError::SampleRate { sample_rate: 7_999 })
        );
    }
}
