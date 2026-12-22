//! The compiled correction bank through the public API: sample-rate and gain
//! limits at compile time, which bands become stages, the automatic headroom
//! and preamp, per-channel responses, channel alignment and the profile
//! mapping that feeds it.

use nf_correction::{
    night_bands, CorrectionBank, CorrectionError, CorrectionSettings, CorrectionSource,
    FRACTIONAL_DELAY_LATENCY_SAMPLES, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE,
};
use nf_eq::{Channel, FilterKind, ParametricBand, GRAPHIC_BAND_COUNT, GRAPHIC_FREQUENCIES_HZ};
use nf_profile::{
    ChannelDelayMs, Correction, HeadphoneCorrection, HeadphoneCorrectionKind, Profile, RoomRef,
};

const RATE: u32 = 48_000;
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn band(kind: FilterKind, frequency_hz: f32, gain_db: f32, q: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind,
        frequency_hz,
        gain_db,
        q,
        channel: Channel::Both,
    }
}

fn peaking(frequency_hz: f32, gain_db: f32) -> ParametricBand {
    band(FilterKind::Peaking, frequency_hz, gain_db, 1.0)
}

fn settings(bands: Vec<ParametricBand>) -> CorrectionSettings {
    CorrectionSettings {
        bands,
        ..CorrectionSettings::default()
    }
}

fn bank(bands: Vec<ParametricBand>) -> CorrectionBank {
    CorrectionBank::from_settings(RATE, &settings(bands)).expect("bank")
}

fn fixture() -> Profile {
    Profile::from_json(include_str!(
        "../../../fixtures/profiles/example-profile.json"
    ))
    .expect("fixture profile")
}

fn room_profile(delay_ms: ChannelDelayMs) -> Profile {
    let mut profile = fixture();
    profile.correction = Correction::Room(RoomRef {
        channel_delay_ms: delay_ms,
        profile_id: "room-1".to_string(),
        path: "rooms/room-1.json".to_string(),
        sha256: SHA.to_string(),
        bands: vec![peaking(80.0, -3.0)],
        preamp_db: -3.0,
        target: None,
        saved_targets: Vec::new(),
    });
    profile
}

fn delay(left: f32, right: f32) -> ChannelDelayMs {
    ChannelDelayMs { left, right }
}

#[test]
fn sample_rate_limits_are_inclusive() {
    for rate in [MIN_SAMPLE_RATE, MAX_SAMPLE_RATE] {
        assert!(CorrectionBank::from_settings(rate, &CorrectionSettings::default()).is_ok());
    }
    for rate in [0, MIN_SAMPLE_RATE - 1, MAX_SAMPLE_RATE + 1] {
        assert_eq!(
            CorrectionBank::from_settings(rate, &CorrectionSettings::default()).err(),
            Some(CorrectionError::InvalidSampleRate(rate))
        );
    }
}

#[test]
fn invalid_settings_are_rejected_at_compile_time() {
    let result = CorrectionBank::from_settings(RATE, &settings(vec![peaking(1_000.0, 9.0)]));
    assert!(matches!(
        result,
        Err(CorrectionError::InvalidGain { index: 0, .. })
    ));
}

#[test]
fn disabled_and_zero_gain_bands_do_not_become_stages() {
    let mut disabled = peaking(500.0, 3.0);
    disabled.enabled = false;
    let bands = vec![
        disabled,
        peaking(1_000.0, 0.0),
        peaking(2_000.0, 0.00001),
        peaking(4_000.0, 2.0),
        band(FilterKind::LowPass, 12_000.0, 0.0, 0.7),
    ];
    let compiled = bank(bands);
    // Two gain bands are skipped (disabled, and exactly 0 dB); the 0.00001 dB
    // gain is still below the 0.0001 dB threshold and is skipped too.
    assert_eq!(compiled.stage_count(), 2);
}

#[test]
fn night_shelves_are_appended_after_the_designed_bands() {
    let night = night_bands(1.0, -40.0);
    assert!(night.is_some(), "full night strength gives shelves");
    let compiled = CorrectionBank::from_settings_with_night(
        RATE,
        &settings(vec![peaking(1_000.0, 2.0)]),
        night,
    )
    .expect("bank");
    assert_eq!(compiled.stage_count(), 3);

    let without = CorrectionBank::from_settings_with_night(
        RATE,
        &settings(vec![peaking(1_000.0, 2.0)]),
        None,
    )
    .expect("bank");
    assert_eq!(without.stage_count(), 1);
}

#[test]
fn zero_gain_night_shelves_are_skipped() {
    let silent_night = [peaking(150.0, 0.0), peaking(8_000.0, 0.0)];
    let compiled = CorrectionBank::from_settings_with_night(
        RATE,
        &CorrectionSettings::default(),
        Some(silent_night),
    )
    .expect("bank");
    assert_eq!(compiled.stage_count(), 0);
}

#[test]
fn merged_graphic_gains_are_kept_for_the_caller_and_checked() {
    let mut graphic = [0.0_f32; GRAPHIC_BAND_COUNT];
    graphic[5] = 2.0;
    let merged = CorrectionBank::from_settings_with_merged_graphic(
        RATE,
        &CorrectionSettings::default(),
        graphic,
    )
    .expect("bank");
    assert_eq!(merged.merged_graphic_db(), graphic);
    // The graphic gains are not run in this cascade; the caller sums them.
    assert_eq!(merged.stage_count(), 0);
    assert_eq!(
        bank(Vec::new()).merged_graphic_db(),
        [0.0; GRAPHIC_BAND_COUNT]
    );

    for bad in [6.5_f32, -12.5, f32::NAN] {
        let mut graphic = [0.0_f32; GRAPHIC_BAND_COUNT];
        graphic[2] = bad;
        let result = CorrectionBank::from_settings_with_merged_graphic(
            RATE,
            &CorrectionSettings::default(),
            graphic,
        );
        assert!(
            matches!(result, Err(CorrectionError::InvalidGain { index: 2, .. })),
            "graphic {bad}"
        );
    }
}

#[test]
fn a_graphic_boost_counts_toward_the_summed_headroom() {
    let mut graphic = [0.0_f32; GRAPHIC_BAND_COUNT];
    graphic[GRAPHIC_BAND_COUNT - 1] = 6.0;
    let merged = CorrectionBank::from_settings_with_merged_graphic(
        RATE,
        &CorrectionSettings::default(),
        graphic,
    )
    .expect("bank");
    assert!(merged.headroom_db() < -5.0, "{}", merged.headroom_db());
    assert!(
        (merged.peak_frequency_hz() - GRAPHIC_FREQUENCIES_HZ[GRAPHIC_BAND_COUNT - 1]).abs() < 1.0
    );
}

#[test]
fn headroom_cancels_the_summed_boost_and_the_preamp_never_adds_gain() {
    let boosted = bank(vec![peaking(1_000.0, 6.0), peaking(1_000.0, 6.0)]);
    let peak = boosted.peak_gain_db();
    assert!(peak > 11.0, "coincident boosts sum: {peak}");
    assert!((boosted.headroom_db() + peak).abs() < 1e-4);
    assert!((boosted.preamp_db() - boosted.headroom_db()).abs() < 1e-4);
    assert!((boosted.preamp_linear() - 10f32.powf(boosted.preamp_db() / 20.0)).abs() < 1e-5);

    let cut_only = bank(vec![peaking(1_000.0, -6.0)]);
    assert_eq!(cut_only.headroom_db(), 0.0);
    assert_eq!(cut_only.preamp_db(), 0.0);
    assert_eq!(cut_only.preamp_linear(), 1.0);
}

#[test]
fn a_more_conservative_design_preamp_is_kept() {
    let mut document = settings(vec![peaking(1_000.0, 3.0)]);
    document.preamp_db = -10.0;
    let compiled = CorrectionBank::from_settings(RATE, &document).expect("bank");
    assert_eq!(compiled.preamp_db(), -10.0);
}

#[test]
fn response_accessors_combine_the_cascade_and_the_preamp() {
    let compiled = bank(vec![peaking(1_000.0, 4.0)]);
    let filter = compiled.filter_response_db(1_000.0);
    assert!((filter - 4.0).abs() < 0.05, "filter {filter}");
    assert!((compiled.response_db(1_000.0) - (filter + compiled.preamp_db())).abs() < 1e-5);
    assert_eq!(compiled.bypass_response_db(), compiled.preamp_db());
    assert!((compiled.peak_gain_db() - 4.0).abs() < 0.05);
}

#[test]
fn a_disabled_document_keeps_its_stages_but_reports_not_enabled() {
    let mut document = settings(vec![peaking(1_000.0, 2.0)]);
    document.enabled = false;
    let compiled = CorrectionBank::from_settings(RATE, &document).expect("bank");
    assert!(!compiled.enabled());
    assert_eq!(compiled.stage_count(), 1);
    assert_eq!(compiled.source(), CorrectionSource::None);
}

#[test]
fn flat_bank_is_unity_and_stageless() {
    let flat = CorrectionBank::flat(RATE);
    assert!(flat.enabled());
    assert_eq!(flat.stage_count(), 0);
    assert_eq!(flat.sample_rate(), RATE);
    assert_eq!(flat.preamp_db(), 0.0);
    assert_eq!(flat.headroom_db(), 0.0);
    assert_eq!(flat.latency_samples(), 0);
    assert_eq!(flat.response_db(997.0), 0.0);
}

#[test]
fn a_single_channel_band_only_reaches_its_own_channel() {
    let mut left_only = peaking(1_000.0, 6.0);
    left_only.channel = Channel::Left;
    let compiled = bank(vec![left_only]);
    assert!(compiled.channel_filter_response_db(0, 1_000.0) > 5.0);
    assert_eq!(compiled.channel_filter_response_db(1, 1_000.0), 0.0);
}

#[test]
fn left_and_right_boosts_need_the_headroom_of_the_louder_side_only() {
    let side = |channel, gain_db| ParametricBand {
        channel,
        ..peaking(1_000.0, gain_db)
    };
    // No side plays more than +4 dB, whatever the other side does.
    for (left, right) in [(3.0, 4.0), (4.0, -4.0), (-4.0, 4.0)] {
        let compiled = bank(vec![side(Channel::Left, left), side(Channel::Right, right)]);
        assert!(
            (compiled.preamp_db() + 4.0).abs() < 0.01,
            "left {left} dB, right {right} dB: turned down by {} dB",
            compiled.preamp_db()
        );
    }
}

#[test]
fn each_build_gets_a_new_id_and_clones_keep_theirs() {
    let first = bank(vec![peaking(1_000.0, 1.0)]);
    let second = bank(vec![peaking(1_000.0, 1.0)]);
    assert_ne!(first.build_id(), second.build_id());
    assert_eq!(first.build_id(), first.build_id());
}

#[test]
fn a_source_is_carried_from_the_settings() {
    let mut document = settings(Vec::new());
    document.source = CorrectionSource::Headphone;
    let compiled = CorrectionBank::from_settings(RATE, &document).expect("bank");
    assert_eq!(compiled.source(), CorrectionSource::Headphone);
}

#[test]
fn a_band_below_the_stage_threshold_still_reports_its_frequency() {
    // A 0.00001 dB band is not compiled, so the peak falls back to the
    // designed band's centre and its tiny gain.
    let compiled = bank(vec![peaking(1_000.0, 0.00001)]);
    assert_eq!(compiled.stage_count(), 0);
    assert!((compiled.peak_frequency_hz() - 1_000.0).abs() < 1e-3);
    assert!(compiled.peak_gain_db() > 0.0 && compiled.peak_gain_db() < 0.001);
}

#[test]
fn channel_delay_limits_and_latency() {
    let plain = bank(Vec::new());
    assert_eq!(plain.latency_samples(), 0);

    let left = plain.with_channel_delay_ms([1.0, 0.0]).expect("left");
    assert_eq!(left.latency_samples(), FRACTIONAL_DELAY_LATENCY_SAMPLES);
    let right = plain.with_channel_delay_ms([0.0, 2.0]).expect("right");
    assert_eq!(right.latency_samples(), FRACTIONAL_DELAY_LATENCY_SAMPLES);
    let zero = plain.with_channel_delay_ms([0.0, 0.0]).expect("zero");
    assert_eq!(zero.latency_samples(), 0);

    for invalid in [
        [1.0_f32, 1.0],
        [-0.5, 0.0],
        [0.0, 20.5],
        [f32::NAN, 0.0],
        [f32::INFINITY, 0.0],
    ] {
        assert_eq!(
            plain.with_channel_delay_ms(invalid).err(),
            Some("invalid channel delay"),
            "{invalid:?}"
        );
    }
}

#[test]
fn a_delay_change_gives_the_bank_a_new_build_id() {
    let plain = bank(Vec::new());
    let delayed = plain.with_channel_delay_ms([0.01, 0.0]).expect("delay");
    assert_ne!(delayed.build_id(), plain.build_id());
}

#[test]
fn a_fractional_delay_is_accepted_and_keeps_the_bulk_latency() {
    // 0.01 ms at 48 kHz is 0.48 samples: a fractional tap set, not a whole one.
    let compiled = bank(Vec::new())
        .with_channel_delay_ms([0.01, 0.0])
        .expect("fractional");
    assert_eq!(compiled.latency_samples(), FRACTIONAL_DELAY_LATENCY_SAMPLES);
}

#[test]
fn profile_room_delay_reaches_the_bank() {
    let compiled =
        CorrectionBank::from_profile(RATE, &room_profile(delay(0.0, 1.5))).expect("bank");
    assert_eq!(compiled.source(), CorrectionSource::Room);
    assert_eq!(compiled.latency_samples(), FRACTIONAL_DELAY_LATENCY_SAMPLES);
    assert_eq!(compiled.stage_count(), 1);
}

#[test]
fn profile_room_with_no_delay_has_no_latency() {
    let compiled =
        CorrectionBank::from_profile(RATE, &room_profile(delay(0.0, 0.0))).expect("bank");
    assert_eq!(compiled.latency_samples(), 0);
}

#[test]
fn profile_room_with_two_delays_or_an_out_of_range_delay_is_a_profile_error() {
    for bad in [delay(1.0, 1.0), delay(25.0, 0.0), delay(-1.0, 0.0)] {
        let error = CorrectionBank::from_profile(RATE, &room_profile(bad)).err();
        assert!(
            matches!(error, Some(CorrectionError::Profile(_))),
            "{bad:?}: {error:?}"
        );
    }
}

#[test]
fn profile_headphone_and_none_have_no_channel_delay() {
    let mut profile = fixture();
    profile.correction = Correction::Headphone(HeadphoneCorrection {
        model_name: "Model".to_string(),
        source: "model.txt".to_string(),
        file_sha256: SHA.to_string(),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![peaking(200.0, -2.0)],
        points: Vec::new(),
        preamp_db: -2.0,
    });
    let headphone = CorrectionBank::from_profile(RATE, &profile).expect("headphone");
    assert_eq!(headphone.source(), CorrectionSource::Headphone);
    assert_eq!(headphone.latency_samples(), 0);

    profile.correction = Correction::None;
    let none = CorrectionBank::from_profile(RATE, &profile).expect("none");
    assert!(!none.enabled());
    assert_eq!(none.stage_count(), 0);
}
