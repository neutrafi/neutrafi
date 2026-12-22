use super::control::PUBLISHED;
use super::*;
use nf_correction::CorrectionSource;
use nf_eq::{Channel, FilterKind, GlobalEq, ParametricBand};
use nf_profile::{
    Correction, LatencyMode, OutputBinding, Profile, ProfileEq, RoomRef, Safety, TargetRef,
    PROFILE_KIND, SCHEMA_VERSION,
};

pub(crate) fn room_profile(name: &str) -> Profile {
    Profile {
        schema_version: SCHEMA_VERSION,
        kind: PROFILE_KIND.to_string(),
        id: "room-test".to_string(),
        name: name.to_string(),
        output: OutputBinding::portable(48_000),
        correction: Correction::Room(RoomRef {
            channel_delay_ms: Default::default(),
            profile_id: "rm_test".to_string(),
            path: "room/rm_test/profile.json".to_string(),
            sha256: "a".repeat(64),
            bands: vec![
                ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 80.0,
                    gain_db: -5.0,
                    q: 3.0,
                    channel: Channel::Both,
                },
                ParametricBand {
                    enabled: true,
                    kind: FilterKind::Peaking,
                    frequency_hz: 200.0,
                    gain_db: 3.0,
                    q: 2.0,
                    channel: Channel::Both,
                },
            ],
            preamp_db: -3.0,
            target: None,
            saved_targets: Vec::new(),
        }),
        eq: ProfileEq {
            target: TargetRef::default(),
            user_eq: nf_eq::GlobalEq::default(),
        },
        safety: Safety::default(),
        latency_mode: LatencyMode::ZeroLatency,
        provenance: Vec::new(),
        extra: Default::default(),
    }
}

#[test]
pub(super) fn compare_offset_length_error_serializes_as_code_and_message() {
    let error = correction_compare_offset_db(vec![1.0], vec![], vec![]).unwrap_err();
    let value = serde_json::to_value(&error).expect("serialize");
    assert_eq!(
        value,
        serde_json::json!({
            "code": "correction.compare_offset",
            "message": "frequency and response lengths differ"
        })
    );
}

#[test]
pub(super) fn applying_a_room_profile_publishes_its_bands_and_keeps_user_eq_flat() {
    let profile = room_profile("Room");
    let mut control = CorrectionControl::default();
    control.apply_profile(&profile).expect("apply profile");
    let snapshot = control.snapshot();
    assert_eq!(snapshot.settings.source, CorrectionSource::Room);
    assert_eq!(snapshot.settings.bands.len(), 2);
    assert_eq!(snapshot.stage_count, 2);
    assert!(snapshot.settings.enabled);
    assert!(snapshot.headroom_db <= 0.0);
    assert!(snapshot.preamp_db <= 0.0);
    assert!(profile.eq.user_eq.parametric.bands.is_empty());
}

#[test]
pub(super) fn room_alignment_survives_session_setup_and_bypass() {
    let mut profile = room_profile("Room");
    let Correction::Room(room) = &mut profile.correction else {
        panic!("room")
    };
    room.channel_delay_ms.left = 1.0;
    let mut control = CorrectionControl::default();
    control.apply_profile(&profile).unwrap();
    control.set_enabled(false).unwrap();
    let mut runtime = control.prepare_session(48_000).unwrap();
    let mut left = [0.0; 100];
    let mut right = [0.0; 100];
    left[0] = 1.0;
    right[0] = 1.0;
    let latency = runtime.stage.bank().latency_samples();
    assert_eq!(latency, nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES);
    runtime.stage.process_stereo(&mut left, &mut right, true);
    assert_eq!(left[0], 0.0);
    assert_eq!(right[0], 0.0);
    assert!(left.iter().any(|sample| *sample > 0.0));
    assert!(right[latency] > 0.0);
}

#[test]
pub(super) fn reported_latency_follows_the_active_bank_delay() {
    let mut control = CorrectionControl::default();
    assert_eq!(control.latency_samples(), 0);
    let mut profile = room_profile("Room");
    control.apply_profile(&profile).expect("apply");
    assert_eq!(control.latency_samples(), 0);
    let runtime = control.prepare_session(48_000).expect("session");
    assert_eq!(runtime.stage.bank().latency_samples(), 0);
    control.clear_session();

    let Correction::Room(room) = &mut profile.correction else {
        panic!("room")
    };
    room.channel_delay_ms.left = 1.0;
    control.apply_profile(&profile).expect("apply");
    assert_eq!(
        control.latency_samples(),
        nf_correction::FRACTIONAL_DELAY_LATENCY_SAMPLES
    );
    // Off plays the input as it is, without the delay line.
    control.set_enabled(false).expect("off");
    assert_eq!(control.latency_samples(), 0);
    control.set_enabled(true).expect("on");
    control.set_channel_delay([0.0, 0.0]).expect("clear delay");
    assert_eq!(control.latency_samples(), 0);
}

#[test]
pub(super) fn only_the_switch_turns_the_sound_on_and_off() {
    let mut flat = room_profile("Flat");
    flat.correction = Correction::None;
    let room = room_profile("Room");
    let mut control = CorrectionControl::default();
    assert!(control.is_enabled(), "a fresh install starts with it on");

    let snapshot = control.apply_profile(&flat).expect("flat");
    assert!(snapshot.settings.enabled);
    assert!(
        snapshot.eq_heard,
        "the EQ plays on a profile without filters"
    );
    assert!(!control.corrects());
    assert!(control.apply_profile(&room).expect("room").settings.enabled);
    assert!(control.corrects());

    control.set_enabled(false).expect("off");
    for profile in [&flat, &room] {
        let snapshot = control.apply_profile(profile).expect("profile");
        assert!(!snapshot.settings.enabled);
    }
}

#[test]
pub(super) fn a_preview_plays_in_place_of_the_profile_and_leaves_it_alone() {
    let mut profile = night_room_profile(1.0);
    let Correction::Room(room) = &mut profile.correction else {
        panic!("room")
    };
    room.channel_delay_ms.left = 1.0;
    let mut control = CorrectionControl::default();
    control.set_night_volume(0.1);
    let active = control.apply_profile(&profile).expect("profile");
    let preview = CorrectionSettings {
        enabled: false,
        source: CorrectionSource::Room,
        bands: active.settings.bands[..1].to_vec(),
        preamp_db: -1.0,
    };

    // The new design plays without the old one's Night add-on and delay, and
    // it cannot change the switch.
    let playing = control.set_preview(Some(preview)).expect("preview");
    assert!(playing.settings.enabled);
    assert_eq!(playing.stage_count, 1);
    assert_eq!(playing.channel_delay_ms, [0.0; 2]);
    // Another profile chosen meanwhile waits for the preview to end.
    control.apply_profile(&profile).expect("profile");
    assert_eq!(control.snapshot().stage_count, 1);

    let back = control.set_preview(None).expect("back");
    assert_eq!(back.settings, active.settings);
    assert_eq!(back.stage_count, active.stage_count);
    assert_eq!(back.channel_delay_ms, [1.0, 0.0]);
}

#[test]
pub(super) fn a_refused_design_leaves_the_stage_as_it_was() {
    let mut control = CorrectionControl::default();
    let before = control.apply_profile(&room_profile("Room")).expect("room");
    assert!(control.set_channel_delay([1.0, 1.0]).is_err());
    let mut broken = before.settings.clone();
    broken.bands[0].gain_db = 40.0;
    assert!(control.set_preview(Some(broken)).is_err());
    let after = control.snapshot();
    assert_eq!(after.settings, before.settings);
    assert_eq!(after.channel_delay_ms, before.channel_delay_ms);
    assert_eq!(after.stage_count, before.stage_count);
}

#[test]
pub(super) fn bypass_keeps_the_correction_and_its_settings() {
    let mut control = CorrectionControl::default();
    control.apply_profile(&room_profile("Room")).expect("apply");
    let before = control.snapshot();
    assert!(!before.bypassed);
    let after = control.set_bypass(true);
    assert!(after.bypassed);
    assert_eq!(after.stage_count, before.stage_count);
    assert_eq!(after.settings, before.settings);
    assert_eq!(after.preamp_db, before.preamp_db);
    assert!(!control.set_bypass(false).bypassed);
}

#[test]
pub(super) fn preparing_a_session_publishes_the_actual_sample_rate() {
    let mut control = CorrectionControl::default();
    control.apply_profile(&room_profile("Room")).expect("apply");
    let mut runtime = control.prepare_session(44_100).expect("session");
    assert_eq!(runtime.stage.bank().sample_rate(), 44_100);
    assert_eq!(control.snapshot().sample_rate, 44_100);
    let published = *runtime.consumer.read();
    assert_eq!(published.sample_rate(), 44_100);
    // Bypass is shared with the audio thread.
    control.set_bypass(true);
    assert!(runtime.bypassed.load(Ordering::Relaxed));
    control.clear_session();
}

#[test]
pub(super) fn setting_correction_recompiles_and_validates() {
    let mut control = CorrectionControl::default();
    let settings = CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Headphone,
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 6.0,
            q: 1.0,
            channel: Channel::Both,
        }],
        preamp_db: 0.0,
    };
    let snapshot = control.set_settings(settings).expect("settings");
    assert_eq!(snapshot.settings.source, CorrectionSource::Headphone);
    assert!(snapshot.headroom_db < 0.0);

    // Headphone correction takes ±20 dB, so one step past it is refused.
    let invalid = CorrectionSettings {
        bands: vec![ParametricBand {
            gain_db: 20.5,
            ..snapshot.settings.bands[0].clone()
        }],
        ..snapshot.settings.clone()
    };
    assert!(control.set_settings(invalid).is_err());
    assert_eq!(
        control.snapshot().settings.source,
        CorrectionSource::Headphone
    );
}

/// The Windows effect plays the published settings, not the control's own state.
#[test]
pub(super) fn every_change_is_published_for_the_windows_effect() {
    let mut control = CorrectionControl::default();
    let published = |control: &CorrectionControl, change: &str| {
        assert_eq!(PUBLISHED.take(), Some(control.live_params()), "{change}");
    };
    let mut profile = room_profile("Quiet");
    profile.safety.limiter_ceiling_dbfs = -2.5;
    control.apply_profile(&profile).expect("apply");
    published(&control, "profile");
    control.set_bypass(true);
    published(&control, "bypass");
    control.set_compare(true);
    published(&control, "compare");
    control.set_enabled(false).expect("off");
    published(&control, "switch");
    control.play_on("another output");
    published(&control, "output");
}

#[test]
pub(super) fn profile_limiter_ceiling_reaches_the_session_runtime() {
    let mut control = CorrectionControl::default();
    assert_eq!(
        control.limiter_ceiling_dbfs(),
        nf_live::DEFAULT_LIMITER_CEILING_DBFS
    );
    let runtime = control.prepare_session(48_000).expect("session");
    assert_eq!(
        f32::from_bits(runtime.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
        nf_live::DEFAULT_LIMITER_CEILING_DBFS
    );
    control.clear_session();

    let mut profile = room_profile("Room");
    profile.safety.limiter_ceiling_dbfs = -2.5;
    control.apply_profile(&profile).expect("apply");
    assert_eq!(control.limiter_ceiling_dbfs(), -2.5);
    let runtime = control.prepare_session(48_000).expect("session");
    assert_eq!(
        f32::from_bits(runtime.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
        -2.5
    );

    profile.safety.limiter_ceiling_dbfs = -20.0;
    control.apply_profile(&profile).expect("apply");
    assert_eq!(control.limiter_ceiling_dbfs(), -12.0);
    assert_eq!(
        f32::from_bits(runtime.limiter_ceiling_dbfs.load(Ordering::Relaxed)),
        -12.0
    );
    profile.safety.limiter_ceiling_dbfs = f32::NAN;
    control.apply_profile(&profile).expect("apply");
    assert_eq!(
        control.limiter_ceiling_dbfs(),
        nf_live::DEFAULT_LIMITER_CEILING_DBFS
    );
    profile.safety.limiter_ceiling_dbfs = 2.0;
    control.apply_profile(&profile).expect("apply");
    assert_eq!(control.limiter_ceiling_dbfs(), 0.0);
    control.clear_session();
}

#[test]
pub(super) fn the_reported_headroom_is_what_the_heard_sound_gets() {
    let mut control = CorrectionControl::default();
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = vec![12.0; nf_eq::GRAPHIC_BAND_COUNT];
    control.set_eq(eq);
    let on = control
        .apply_profile(&room_profile("Room"))
        .expect("profile");
    let preamp = control.bank.preamp_db();
    assert!(preamp < 0.0);
    assert!(control.applied_headroom.active_db < -6.0);
    assert_eq!(on.headroom_db, preamp + control.applied_headroom.active_db);

    // Compare still plays the EQ, a bypass plays only the preamp, and
    // Correction off plays the input as it is.
    let compare = control.set_compare(true);
    assert_eq!(
        compare.headroom_db,
        preamp + control.applied_headroom.bypass_db
    );
    assert_eq!(control.set_bypass(true).headroom_db, preamp);
    assert_eq!(control.set_enabled(false).expect("off").headroom_db, 0.0);
}

#[test]
pub(super) fn without_auto_gain_the_headroom_is_the_designed_preamp() {
    // The design asks for more preamp than its filters need. The stage applies
    // all of it, so the meter must show all of it.
    let mut profile = room_profile("Room");
    profile.safety.auto_gain = false;
    let Correction::Room(room) = &mut profile.correction else {
        panic!("room")
    };
    room.preamp_db = -9.0;
    let mut control = CorrectionControl::default();
    let snapshot = control.apply_profile(&profile).expect("apply");
    assert_eq!(control.applied_headroom, ChainHeadroom::default());
    assert_eq!(snapshot.headroom_db, -9.0);
}

#[test]
pub(super) fn the_eq_is_heard_only_while_correction_is_on_and_not_bypassed() {
    let mut control = CorrectionControl::default();
    assert!(control.snapshot().eq_heard);
    assert!(control.set_compare(true).eq_heard);
    assert!(!control.set_bypass(true).eq_heard);
    assert!(control.set_bypass(false).eq_heard);
    assert!(!control.set_enabled(false).expect("off").eq_heard);
}

#[test]
pub(super) fn an_eq_counts_as_active_only_with_something_to_apply() {
    let mut control = CorrectionControl::default();
    control.set_eq(GlobalEq::default());
    assert!(!control.snapshot().eq_active, "flat");
    control.set_eq(GlobalEq {
        preamp_db: -3.0,
        ..GlobalEq::default()
    });
    assert!(control.snapshot().eq_active, "a preamp alone");
    let mut high_pass = GlobalEq::default();
    high_pass.parametric.bands = vec![ParametricBand {
        kind: FilterKind::HighPass,
        gain_db: 0.0,
        ..ParametricBand::default()
    }];
    control.set_eq(high_pass);
    assert!(control.snapshot().eq_active, "a filter without a gain");
    // Active, but silent.
    let off = control.set_enabled(false).expect("off");
    assert!(off.eq_active && !off.eq_heard);
}

#[test]
pub(super) fn session_start_publishes_the_headroom_for_the_audio_thread() {
    let mut control = CorrectionControl::default();
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = vec![12.0; nf_eq::GRAPHIC_BAND_COUNT];
    control.set_eq(eq);
    let runtime = control.prepare_session(48_000).expect("session");
    assert!(control.applied_headroom.active_db < -6.0);
    assert!(control.applied_headroom.bypass_db < -6.0);
    assert_eq!(runtime.headroom, control.applied_headroom);
    control.clear_session();
}

#[test]
pub(super) fn compare_offset_turns_down_the_louder_branch() {
    let mut control = CorrectionControl::default();
    let mut eq = GlobalEq::default();
    eq.graphic.bands_db = vec![12.0; nf_eq::GRAPHIC_BAND_COUNT];
    control.set_eq(eq);
    let base = control.applied_headroom;

    // Negative offset: the uncorrected branch is louder, so only its gain drops.
    control.set_compare_offset(Some(-3.0)).expect("offset");
    assert_eq!(control.applied_headroom.bypass_db, base.bypass_db - 3.0);
    assert_eq!(control.applied_headroom.active_db, base.active_db);

    // Positive offset: the corrected branch is louder, so only its gain drops.
    control.set_compare_offset(Some(2.0)).expect("offset");
    assert_eq!(control.applied_headroom.active_db, base.active_db - 2.0);
    assert_eq!(control.applied_headroom.bypass_db, base.bypass_db);

    // None clears the offset and restores both gains.
    let restored = control.set_compare_offset(None).expect("clear");
    assert_eq!(control.applied_headroom, base);
    assert_eq!(restored.compare_offset_db, 0.0);
}

#[test]
pub(super) fn compare_offset_rejects_out_of_range_and_non_finite() {
    let mut control = CorrectionControl::default();
    assert!(control.set_compare_offset(Some(13.0)).is_err());
    assert!(control.set_compare_offset(Some(f32::NAN)).is_err());
    assert_eq!(control.snapshot().compare_offset_db, 0.0);
}

#[test]
pub(super) fn snapshot_reports_the_compare_offset() {
    let mut control = CorrectionControl::default();
    assert_eq!(control.snapshot().compare_offset_db, 0.0);
    control.set_compare_offset(Some(-3.0)).expect("offset");
    assert_eq!(control.snapshot().compare_offset_db, -3.0);
}

#[test]
pub(super) fn compare_offset_db_is_the_pink_loudness_difference() {
    // Log grid 20 Hz-20 kHz. A flat -3 dB "after" plays 3 dB quieter than
    // a flat "before", so the gain to add to "before" is -3 dB.
    let frequencies_hz: Vec<f64> = (0..64)
        .map(|index| 20.0 * 1_000f64.powf(index as f64 / 63.0))
        .collect();
    let before_db = vec![0.0; frequencies_hz.len()];
    let after_db = vec![-3.0; frequencies_hz.len()];
    let offset = correction_compare_offset_db(frequencies_hz.clone(), before_db.clone(), after_db)
        .expect("offset");
    assert!((offset + 3.0).abs() < 0.05, "offset {offset}");
    assert!(
        correction_compare_offset_db(frequencies_hz, before_db, vec![-3.0; 2]).is_err(),
        "mismatched lengths must be rejected"
    );
}

pub(crate) fn night_room_profile(night_amount: f64) -> Profile {
    let mut profile = room_profile("Night");
    if let Correction::Room(room) = &mut profile.correction {
        room.target = Some(nf_target::room::RoomTarget {
            night_amount,
            ..nf_target::room::RoomTarget::default()
        });
    }
    profile
}

#[test]
pub(super) fn night_follows_the_listening_volume() {
    let mut control = CorrectionControl::default();
    control
        .apply_profile(&night_room_profile(1.0))
        .expect("apply");
    let loud_stages = control.bank.stage_count();
    let loud_bass = control.bank.filter_response_db(30.0);
    control.set_night_volume(0.1);
    assert_eq!(control.bank.stage_count(), loud_stages + 2);
    let quiet_bass = control.bank.filter_response_db(30.0);
    assert!(quiet_bass - loud_bass > 4.0, "{loud_bass} -> {quiet_bass}");
    control.set_night_volume(1.0);
    assert_eq!(control.bank.stage_count(), loud_stages);
}

#[test]
pub(super) fn night_off_ignores_the_volume() {
    let mut control = CorrectionControl::default();
    control
        .apply_profile(&night_room_profile(0.0))
        .expect("apply");
    let before = control.bank.build_id();
    control.set_night_volume(0.1);
    assert_eq!(control.bank.build_id(), before);
}

#[test]
pub(super) fn night_volume_reports_whether_the_bank_changed() {
    let mut control = CorrectionControl::default();
    assert!(!control.set_night_volume(0.1));
    control
        .apply_profile(&night_room_profile(1.0))
        .expect("apply");
    assert!(!control.set_night_volume(0.1));
    assert!(control.set_night_volume(1.0));
    assert!(!control.set_night_volume(1.0));

    let mut off = CorrectionControl::default();
    off.apply_profile(&night_room_profile(0.0)).expect("apply");
    assert!(!off.set_night_volume(0.1));
}

#[test]
pub(super) fn night_applies_at_the_current_volume_when_a_profile_loads() {
    let mut control = CorrectionControl::default();
    control.set_night_volume(0.1);
    control
        .apply_profile(&night_room_profile(1.0))
        .expect("apply");
    let with_night = control.bank.stage_count();
    control
        .apply_profile(&room_profile("Plain"))
        .expect("apply");
    assert_eq!(control.bank.stage_count() + 2, with_night);
}
