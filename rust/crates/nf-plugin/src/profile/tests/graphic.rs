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
            &GlobalEq::default(),
            loaded.target.as_ref(),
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
    let bank = CorrectionCoreBank::from_settings(48_000, &correction).expect("bank");
    for frequency_hz in GRAPHIC_FREQUENCIES_HZ {
        let played = bank.response_db(frequency_hz);
        assert!(
            (played + 6.0).abs() < 0.05,
            "{frequency_hz} Hz: the file says -6 dB, got {played}"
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
