//! CamillaDSP YAML and impulse-response export of a room correction through
//! the public API: refusals for non-room profiles and bad rates, the filter
//! type for every kind, channel routing, disabled bands, title escaping,
//! delay lines and the stereo decision.

use nf_eq::{Channel, FilterKind, ParametricBand};
use nf_profile::export::{camilla_yaml, impulse_channels, ExportError};
use nf_profile::{ChannelDelayMs, Correction, Profile, RoomRef};

const EXAMPLE: &str = include_str!("../../../fixtures/profiles/example-profile.json");

fn band(kind: FilterKind, frequency_hz: f32, gain_db: f32, channel: Channel) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind,
        frequency_hz,
        gain_db,
        q: 0.7,
        channel,
    }
}

fn room_profile(bands: Vec<ParametricBand>, delays: (f32, f32)) -> Profile {
    let mut profile = Profile::from_json(EXAMPLE).expect("example profile");
    profile.correction = Correction::Room(RoomRef {
        channel_delay_ms: ChannelDelayMs {
            left: delays.0,
            right: delays.1,
        },
        profile_id: "rm_1".to_string(),
        path: "room/profile.json".to_string(),
        sha256: "a".repeat(64),
        bands,
        preamp_db: -3.0,
        target: None,
        saved_targets: Vec::new(),
    });
    profile
}

#[test]
fn only_room_corrections_export() {
    let mut profile = Profile::from_json(EXAMPLE).expect("example profile");
    profile.correction = Correction::None;
    let id = profile.id.clone();
    assert_eq!(
        camilla_yaml(&profile),
        Err(ExportError::NotRoom { id: id.clone() })
    );
    assert_eq!(
        impulse_channels(&profile, 48_000),
        Err(ExportError::NotRoom { id })
    );
}

#[test]
fn impulse_export_refuses_rates_outside_the_engine_range() {
    let profile = room_profile(
        vec![band(FilterKind::Peaking, 100.0, 1.0, Channel::Both)],
        (0.0, 0.0),
    );
    for rate in [7_999, 384_001] {
        assert_eq!(
            impulse_channels(&profile, rate),
            Err(ExportError::SampleRate { sample_rate: rate })
        );
    }
}

#[test]
fn every_filter_kind_has_its_camilla_name() {
    let kinds = [
        (FilterKind::Peaking, "Peaking", true),
        (FilterKind::LowShelf, "Lowshelf", true),
        (FilterKind::HighShelf, "Highshelf", true),
        (FilterKind::LowPass, "Lowpass", false),
        (FilterKind::HighPass, "Highpass", false),
        (FilterKind::Notch, "Notch", false),
        (FilterKind::BandPass, "Bandpass", false),
        (FilterKind::AllPass, "Allpass", false),
    ];
    for (kind, name, has_gain) in kinds {
        let profile = room_profile(vec![band(kind, 250.0, 2.0, Channel::Both)], (0.0, 0.0));
        let yaml = camilla_yaml(&profile).unwrap();
        assert!(yaml.contains(&format!("      type: {name}\n")), "{name}");
        // The preamp always has a gain line, so look only inside the band block.
        let band_block = yaml.split("  band_1:").nth(1).expect("band block");
        assert_eq!(
            band_block.contains("      gain: "),
            has_gain,
            "gain line for {name}"
        );
    }
}

#[test]
fn yaml_routes_each_band_to_the_channels_it_names() {
    let profile = room_profile(
        vec![
            band(FilterKind::Peaking, 100.0, 1.0, Channel::Both),
            band(FilterKind::HighPass, 80.0, 0.0, Channel::Left),
            band(FilterKind::Notch, 60.0, 0.0, Channel::Right),
        ],
        (0.0, 0.0),
    );
    let yaml = camilla_yaml(&profile).unwrap();
    assert!(yaml.contains(
        "  preamp:\n    type: Gain\n    parameters:\n      gain: -3.00\n      scale: dB\n"
    ));
    assert!(yaml.contains("  band_1:\n    type: Biquad"));
    assert!(yaml.contains("  band_3:\n    type: Biquad"));
    let (left, right) = yaml
        .split_once("    channels: [1]")
        .expect("right pipeline");
    let left_block = left.rsplit("channels: [0]").next().unwrap();
    assert!(left_block.contains("      - band_1\n") && left_block.contains("      - band_2\n"));
    assert!(!left_block.contains("      - band_3\n"));
    assert!(right.contains("      - band_1\n") && right.contains("      - band_3\n"));
    assert!(!right.contains("      - band_2\n"));
}

#[test]
fn disabled_bands_are_not_exported_or_counted() {
    let mut off = band(FilterKind::Peaking, 100.0, 9.0, Channel::Both);
    off.enabled = false;
    let profile = room_profile(
        vec![off, band(FilterKind::Peaking, 400.0, 1.0, Channel::Both)],
        (0.0, 0.0),
    );
    let yaml = camilla_yaml(&profile).unwrap();
    assert!(
        yaml.contains("  band_1:\n    type: Biquad"),
        "the first enabled band is band_1"
    );
    assert!(!yaml.contains("freq: 100.000"));
    assert!(yaml.contains("freq: 400.000"));
}

#[test]
fn titles_are_escaped_and_control_characters_become_spaces() {
    let mut profile = room_profile(Vec::new(), (0.0, 0.0));
    profile.name = "Desk \"A\"\\\nB".to_string();
    let yaml = camilla_yaml(&profile).unwrap();
    assert!(yaml.contains("title: \"Desk \\\"A\\\"\\\\ B\"\n"), "{yaml}");
}

#[test]
fn positive_channel_delays_get_delay_filters_and_negative_ones_do_not() {
    let profile = room_profile(Vec::new(), (0.5, -2.0));
    let yaml = camilla_yaml(&profile).unwrap();
    assert!(yaml.contains(
        "  delay_left:\n    type: Delay\n    parameters:\n      delay: 0.5000\n      unit: ms\n"
    ));
    assert!(!yaml.contains("delay_right"));
    assert!(yaml.contains("      - delay_left\n"));
}

#[test]
fn impulse_export_stays_mono_until_a_channel_or_delay_differs() {
    let both = room_profile(
        vec![band(FilterKind::Peaking, 1_000.0, 6.0, Channel::Both)],
        (0.0, 0.0),
    );
    let (channels, stereo) = impulse_channels(&both, 48_000).unwrap();
    assert!(!stereo);
    assert_eq!(channels.len(), 1);

    let left_only = room_profile(
        vec![band(FilterKind::Peaking, 1_000.0, 6.0, Channel::Left)],
        (0.0, 0.0),
    );
    let (channels, stereo) = impulse_channels(&left_only, 48_000).unwrap();
    assert!(stereo);
    assert_eq!(channels.len(), 2);
}

#[test]
fn a_right_channel_delay_is_whole_samples_and_negative_delays_clamp_to_zero() {
    // 1 ms at 48 kHz is 48 samples; the left side is clamped from -5 ms to 0.
    let profile = room_profile(Vec::new(), (-5.0, 1.0));
    let (channels, stereo) = impulse_channels(&profile, 48_000).unwrap();
    assert!(stereo, "unequal delays make the export stereo");
    assert_eq!(channels.len(), 2);
    let left_first = channels[0].iter().position(|value| value.abs() > 1e-9);
    let right_first = channels[1].iter().position(|value| value.abs() > 1e-9);
    assert_eq!(left_first, Some(0));
    assert_eq!(right_first, Some(48));
}
