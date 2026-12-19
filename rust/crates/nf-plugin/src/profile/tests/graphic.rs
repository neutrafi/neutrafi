use super::*;

/// The plugin loads a profile from disk and compiles its correction through
/// `nf_correction`; the desktop compiles the same profile with
/// `CorrectionBank::from_profile`. Both routes must give the same magnitude
/// response within 0.01 dB from 20 Hz to 20 kHz at 44.1, 48 and 96 kHz.
#[test]
fn graphic_profile_plugin_and_desktop_responses_match() {
    let dir = TempDir::new();
    let selected = representative_graphic_profile("graphic-parity");
    write_profile(dir.path(), &selected);
    let loaded = load_profile_by_id(dir.path(), "graphic-parity").expect("plugin load");

    for sample_rate in [44_100_u32, 48_000, 96_000] {
        // The plugin's graphic correction is merged into its EQ graphic
        // stage, so the plugin response is the correction stage plus the
        // EQ stage. The target is flat here, so the EQ adds nothing.
        let plugin = CorrectionCoreBank::from_settings_with_merged_graphic(
            sample_rate,
            &loaded.correction,
            loaded.correction_graphic_db,
        )
        .expect("plugin bank")
        .with_channel_delay_ms(loaded.channel_delay_ms)
        .expect("plugin delay");
        let plugin_eq = EqBank::from_settings_with_correction(
            sample_rate,
            &loaded.eq,
            &plugin.merged_graphic_db(),
        )
        .expect("plugin EQ");
        let desktop =
            CorrectionCoreBank::from_profile(sample_rate, &selected).expect("desktop bank");

        let mut worst = 0.0_f32;
        let mut frequency = 20.0_f32;
        while frequency <= 20_000.0 {
            let plugin_db = plugin.response_db(frequency) + plugin_eq.response_db(frequency);
            let deviation = (plugin_db - desktop.response_db(frequency)).abs();
            worst = worst.max(deviation);
            frequency *= 1.005;
        }
        assert!(
            worst < 0.01,
            "{sample_rate} Hz: plugin and desktop differ by {worst:.5} dB"
        );
    }
}

#[test]
fn graphic_correction_is_sampled_at_the_graphic_centres() {
    let mut selected = profile("graphic", "Graphic");
    selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Test".to_string(),
        source: "user.txt".to_string(),
        file_sha256: "a".repeat(64),
        kind: HeadphoneCorrectionKind::Graphic,
        bands: Vec::new(),
        points: vec![
            nf_profile::ResponsePoint { hz: 20.0, db: -6.0 },
            nf_profile::ResponsePoint {
                hz: 20_000.0,
                db: -6.0,
            },
        ],
        preamp_db: 0.0,
    });
    // Remove the target contribution so this test only observes the
    // imported table.
    selected.eq.target = TargetRef::from_preset(TargetPreset::Flat);
    selected.eq.target.shape = Some(nf_target::TargetShape { ear_gain_db: 0.0 });

    let correction = CorrectionSettings::from_profile(&selected).expect("correction settings");
    assert_eq!(
        correction.source,
        nf_correction::CorrectionSource::Headphone
    );
    assert_eq!(correction.bands.len(), GRAPHIC_FREQUENCIES_HZ.len());
    for (band, frequency_hz) in correction.bands.iter().zip(GRAPHIC_FREQUENCIES_HZ.iter()) {
        let expected = if *frequency_hz >= 20.0 && *frequency_hz <= 20_000.0 {
            -6.0
        } else {
            0.0
        };
        assert!(
            (band.gain_db - expected).abs() < 1e-3,
            "band {frequency_hz} Hz: expected {expected}, got {}",
            band.gain_db
        );
    }
}

#[test]
fn room_correction_is_routed_to_the_correction_stage() {
    let mut selected = profile("room", "Room");
    selected.correction = Correction::Room(nf_profile::RoomRef {
        channel_delay_ms: nf_profile::ChannelDelayMs {
            left: 1.0,
            right: 0.0,
        },
        profile_id: "rm_1".to_string(),
        path: "room/profile.json".to_string(),
        sha256: "b".repeat(64),
        bands: vec![
            nf_eq::ParametricBand {
                channel: nf_eq::Channel::Left,
                ..parametric_band()
            },
            nf_eq::ParametricBand {
                channel: nf_eq::Channel::Right,
                ..parametric_band()
            },
        ],
        preamp_db: -3.0,
        target: None,
        saved_targets: Vec::new(),
    });
    let correction = CorrectionSettings::from_profile(&selected).expect("room correction");
    assert_eq!(correction.source, nf_correction::CorrectionSource::Room);
    assert_eq!(correction.bands.len(), 2);
    assert_eq!(correction.bands[0].channel, nf_eq::Channel::Left);
    assert_eq!(correction.bands[1].channel, nf_eq::Channel::Right);
    assert_eq!(correction.preamp_db, -3.0);
    let bank = CorrectionCoreBank::from_profile(48_000, &selected).expect("bank");
    assert_eq!(bank.stage_count(), 2);
    let latency = bank.latency_samples();
    assert_eq!(latency, nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES);
    let mut stage = nf_correction::CorrectionStage::with_bank(bank);
    let mut left = [0.0; 100];
    let mut right = [0.0; 100];
    left[0] = 1.0;
    right[0] = 1.0;
    stage.process_stereo(&mut left, &mut right, true);
    assert_eq!(left[0], 0.0);
    assert_eq!(right[0], 0.0);
    assert!(left.iter().any(|sample| *sample > 0.0));
    assert!(right[latency] > 0.0);
}

#[test]
fn headphone_profile_output_matches_the_presplit_plugin_within_a_tenth_of_a_db() {
    use crate::processor::{MonitorProcessor, MonitorSettings};

    let mut selected = profile("legacy-headphone", "Legacy headphone");
    selected.correction = Correction::Headphone(nf_profile::HeadphoneCorrection {
        model_name: "Legacy".to_string(),
        source: "user.txt".to_string(),
        file_sha256: "e".repeat(64),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![
            ParametricBand {
                frequency_hz: 100.0,
                gain_db: 4.0,
                q: 1.0,
                ..parametric_band()
            },
            ParametricBand {
                frequency_hz: 1_500.0,
                gain_db: -3.0,
                q: 1.2,
                ..parametric_band()
            },
            ParametricBand {
                frequency_hz: 8_000.0,
                gain_db: 2.0,
                q: 0.7,
                ..parametric_band()
            },
        ],
        points: Vec::new(),
        preamp_db: -4.0,
    });
    selected.eq.user_eq.preamp_db = -1.0;
    selected.eq.user_eq.graphic.bands_db[3] = 1.5;
    selected.safety.headroom_db = 2.0;

    let target = TargetSettings::default();
    let selected_target = target.resolved(Some(&selected.eq.target));
    let (eq, _) = compose_eq(&selected, selected_target.as_ref()).expect("composed EQ");
    let correction_settings =
        CorrectionSettings::from_profile(&selected).expect("correction settings");
    let old_eq = legacy_compose_profile_eq(&selected, selected_target.as_ref());

    let old_bank = EqBank::from_settings(48_000, &old_eq).expect("old bank");
    let new_correction =
        CorrectionCoreBank::from_settings(48_000, &correction_settings).expect("new correction");
    let new_eq = EqBank::from_settings(48_000, &eq).expect("new EQ");

    // Magnitude response at the editor graph frequencies must stay within
    // 0.1 dB of the pre-split chain.
    for frequency in crate::snapshot::graph_frequencies() {
        let old_db = old_bank.response_db(frequency);
        let new_db = new_correction.response_db(frequency) + new_eq.response_db(frequency);
        assert!(
            (old_db - new_db).abs() < 0.1,
            "{frequency} Hz: old {old_db} dB, new {new_db} dB"
        );
    }

    // And the actual output of both chains on the same signal must match
    // in level within 0.1 dB.
    let frames = 8_192;
    let mut signal_l = vec![0.0_f32; frames];
    let mut signal_r = vec![0.0_f32; frames];
    for frame in 0..frames {
        let t = frame as f32 / 48_000.0;
        signal_l[frame] = 0.08 * (2.0 * std::f32::consts::PI * 197.0 * t).sin()
            + 0.04 * (2.0 * std::f32::consts::PI * 3_100.0 * t).sin();
        signal_r[frame] = 0.07 * (2.0 * std::f32::consts::PI * 311.0 * t).sin()
            + 0.03 * (2.0 * std::f32::consts::PI * 7_300.0 * t).sin();
    }

    let mut old_l = signal_l.clone();
    let mut old_r = signal_r.clone();
    let mut old_processor = MonitorProcessor::new(48_000);
    old_processor.set_banks(BankSet::new(
        CorrectionCoreBank::flat(48_000),
        old_bank,
        true,
    ));
    old_processor.process_block(&mut old_l, &mut old_r, &MonitorSettings::default());

    let mut new_l = signal_l;
    let mut new_r = signal_r;
    let mut new_processor = MonitorProcessor::new(48_000);
    new_processor.set_banks(BankSet::new(new_correction, new_eq, false));
    new_processor.process_block(&mut new_l, &mut new_r, &MonitorSettings::default());

    let rms = |samples: &[f32]| {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    };
    // Skip the initial bank crossfade from the processor's flat start.
    let settled = 1_024..frames;
    let old_rms = rms(&old_l[settled.clone()]);
    let new_rms = rms(&new_l[settled.clone()]);
    let level_db = 20.0 * (new_rms / old_rms).log10();
    assert!(
        level_db.abs() < 0.1,
        "level difference {level_db} dB (old {old_rms}, new {new_rms})"
    );
    let difference_rms = rms(&old_l[settled.clone()]
        .iter()
        .zip(new_l[settled].iter())
        .map(|(old, new)| old - new)
        .collect::<Vec<_>>());
    assert!(
        difference_rms <= old_rms * 0.01,
        "sample difference {difference_rms} vs old RMS {old_rms}"
    );
}
