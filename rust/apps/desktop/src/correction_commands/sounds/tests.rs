use super::*;
use crate::correction_commands::tests::{night_room_profile, room_profile};
use crate::correction_commands::SoundStore;
use crate::profile_store::ProfileStore;
use nf_eq::EqEngine;
use nf_profile::{HeadphoneCorrection, HeadphoneCorrectionKind};
use std::path::PathBuf;

const SPEAKERS: &str = "usb-speakers";
const HEADPHONES: &str = "bt-headphones";

/// A control as the app has it, with two room profiles, "den" and "booth".
struct Rig {
    folder: PathBuf,
    profiles: ProfileStore,
    control: CorrectionControl,
}

impl Rig {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nf-sounds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let profiles = ProfileStore::new(folder.join("profiles"));
        profiles.ensure_seeded().expect("seed");
        for id in ["den", "booth"] {
            profiles.save(&room(id)).expect("save profile");
        }
        let mut control = CorrectionControl::default();
        control.restore(
            SoundStore::new(folder.join("sound.json")),
            profiles.clone(),
            Some(SPEAKERS),
        );
        Self {
            folder,
            profiles,
            control,
        }
    }

    fn published(&self) -> Option<String> {
        self.profiles.active_id().expect("pointer")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// "booth" has one filter less than "den", so the two sound different.
fn room(id: &str) -> Profile {
    let mut profile = room_profile(id);
    profile.id = id.to_string();
    if let Correction::Room(room) = &mut profile.correction {
        if id == "booth" {
            room.bands.pop();
        }
    }
    profile
}

fn eq(gain_db: f32) -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.bands = vec![ParametricBand {
        frequency_hz: 1_000.0,
        gain_db,
        ..ParametricBand::default()
    }];
    eq
}

fn at_1_khz(eq: &GlobalEq) -> f32 {
    EqEngine::new(48_000, 2, eq.clone())
        .expect("engine")
        .response_db(1_000.0)
}

#[test]
fn each_output_plays_its_own_correction_and_eq() {
    let mut rig = Rig::new("own");
    let control = &mut rig.control;
    control.set_correction(SPEAKERS, &room("den")).expect("den");
    control.set_eq_of(SPEAKERS, eq(-6.0));
    control
        .set_correction(HEADPHONES, &room("booth"))
        .expect("booth");
    control.set_eq_of(HEADPHONES, eq(3.0));
    assert_eq!(control.live_params().correction.bands.len(), 2);
    assert_eq!(control.live_params().eq, eq(-6.0));

    assert!(control.play_on(HEADPHONES));
    assert_eq!(control.output(), Some(HEADPHONES));
    assert_eq!(control.live_params().correction.bands.len(), 1);
    assert_eq!(control.live_params().eq, eq(3.0));
    assert!(!control.play_on(HEADPHONES), "it plays already");

    assert!(control.play_on(SPEAKERS));
    assert_eq!(control.live_params().correction.bands.len(), 2);
    assert_eq!(control.live_params().eq, eq(-6.0));
}

#[test]
fn a_new_output_starts_flat_and_two_with_one_name_stay_apart() {
    let mut rig = Rig::new("new");
    let control = &mut rig.control;
    control.set_correction(SPEAKERS, &room("den")).expect("den");
    control.set_eq(eq(-6.0));

    // The same model twice: one name, two uids.
    control.play_on("dac-1");
    assert_eq!(control.live_params().correction.bands.len(), 0);
    assert_eq!(control.eq(), &GlobalEq::default());
    control.set_eq(eq(2.0));
    control.play_on("dac-2");
    let named = [("dac-1", "USB DAC"), ("dac-2", "USB DAC")];
    control.name_outputs(named.into_iter());
    assert_eq!(control.sound_of("dac-2").eq, GlobalEq::default());
    assert_eq!(control.sound_of("dac-1").eq, eq(2.0));
    assert_eq!(control.sound_of("dac-1").name, "USB DAC");
    assert_eq!(control.sound_of("dac-2").name, "USB DAC");
}

#[test]
fn an_edit_to_another_output_is_saved_and_not_heard() {
    let mut rig = Rig::new("viewed");
    let control = &mut rig.control;
    let mut runtime = control.prepare_session(48_000).expect("session");
    let before = runtime.eq_consumer.read().seq;

    control.set_eq_of(HEADPHONES, eq(-9.0));
    control.set_eq_entry_of(HEADPHONES, Some("eq_1".to_string()));
    let target = TargetRef::from_preset(TargetPreset::GentleTilt);
    control.set_target_of(HEADPHONES, target.clone());
    control
        .set_correction(HEADPHONES, &room("den"))
        .expect("den");

    let now = runtime.eq_consumer.read().seq;
    assert_eq!(now, before, "nothing reaches the chain");
    assert_eq!(control.eq(), &GlobalEq::default());
    assert_eq!(control.snapshot().stage_count, 0);
    let saved = control.sound_of(HEADPHONES);
    assert_eq!((saved.eq, saved.target), (eq(-9.0), target));
    assert_eq!(saved.eq_entry.as_deref(), Some("eq_1"));
    assert_eq!(saved.correction.as_deref(), Some("den"));
}

#[test]
fn an_edit_that_arrives_after_an_unplug_lands_on_the_output_it_was_made_for() {
    let mut rig = Rig::new("drag");
    let control = &mut rig.control;
    control.set_eq_of(SPEAKERS, eq(-1.0));
    // The speakers are unplugged in the middle of a drag.
    control.play_on(HEADPHONES);
    control.set_eq_of(SPEAKERS, eq(-2.0));
    assert_eq!(control.eq(), &GlobalEq::default());
    assert_eq!(control.sound_of(SPEAKERS).eq, eq(-2.0));
}

#[test]
fn an_output_change_ends_what_belongs_to_the_old_output() {
    let mut rig = Rig::new("ends");
    let control = &mut rig.control;
    control
        .set_preview(Some(
            CorrectionSettings::from_profile(&room("den")).expect("settings"),
        ))
        .expect("preview");
    control.set_audition(Some(eq(-3.0)));
    control.set_compare_offset(Some(2.0)).expect("offset");
    control.set_compare(true);

    control.play_on(HEADPHONES);
    let snapshot = control.snapshot();
    assert_eq!(snapshot.stage_count, 0, "no preview");
    assert_eq!(control.live_params().eq, GlobalEq::default(), "no A/B");
    assert_eq!(snapshot.compare_offset_db, 0.0);
    assert!(!snapshot.bypassed, "no comparison");

    // Bypass is held with a key, so it lasts until the key is released.
    control.set_bypass(true);
    control.play_on(SPEAKERS);
    assert!(control.snapshot().bypassed);
}

#[test]
fn an_output_change_with_the_main_switch_off_stays_silent_about_it() {
    let mut rig = Rig::new("off");
    let control = &mut rig.control;
    control
        .set_correction(HEADPHONES, &room("den"))
        .expect("den");
    control.set_eq_of(HEADPHONES, eq(-6.0));
    control.set_enabled(false).expect("off");
    control.play_on(HEADPHONES);
    let snapshot = control.snapshot();
    assert!(!snapshot.settings.enabled);
    assert!(!snapshot.eq_heard);
    assert_eq!(snapshot.headroom_db, 0.0);
    // On again: the sound of the output that plays now.
    let snapshot = control.set_enabled(true).expect("on");
    assert_eq!(snapshot.stage_count, 2);
    assert!((at_1_khz(control.eq()) + 6.0).abs() < 0.01);
}

#[test]
fn the_chain_is_told_when_the_sound_is_another_outputs() {
    let mut rig = Rig::new("told");
    let control = &mut rig.control;
    let runtime = control.prepare_session(48_000).expect("session");
    let told = || runtime.new_output.swap(false, Ordering::AcqRel);
    control.set_eq(eq(-1.0));
    assert!(!told(), "an edit fades");
    control.play_on(HEADPHONES);
    assert!(told());
    control.play_on(HEADPHONES);
    assert!(!told());
}

#[test]
fn a_group_has_its_own_sound_beside_its_members() {
    let mut rig = Rig::new("group");
    let control = &mut rig.control;
    control.set_eq_of(SPEAKERS, eq(-6.0));
    control.play_on("group-both");
    assert_eq!(control.eq(), &GlobalEq::default());
    control.set_eq(eq(4.0));
    control.play_on(SPEAKERS);
    assert_eq!(control.eq(), &eq(-6.0));
    assert_eq!(control.sound_of("group-both").eq, eq(4.0));

    // A deleted group leaves nothing for a new one with the same id.
    control.forget_output("group-both");
    assert_eq!(control.sound_of("group-both"), OutputSound::default());
}

#[test]
fn a_forgotten_output_plays_like_a_new_one() {
    let mut rig = Rig::new("forget");
    let control = &mut rig.control;
    for output in [SPEAKERS, HEADPHONES] {
        control.set_correction(output, &room("den")).expect("den");
        control.set_target_of(output, TargetRef::from_preset(TargetPreset::BassForward));
        control.set_eq_of(output, eq(-6.0));
        control.set_eq_entry_of(output, Some("eq_1".to_string()));
    }
    control.name_outputs([(SPEAKERS, "Speakers"), (HEADPHONES, "Headphones")].into_iter());
    control.set_audition(Some(eq(3.0)));

    // One that is not connected leaves the list, and nothing else changes.
    control.forget_output(HEADPHONES);
    assert!(!control.sounds().contains_key(HEADPHONES));
    assert_eq!(control.sound_of(SPEAKERS).eq, eq(-6.0));

    // The one that plays goes flat at once and keeps its name.
    control.set_enabled(true).expect("on");
    control.forget_output(SPEAKERS);
    assert_eq!(
        control.sounds()[SPEAKERS],
        OutputSound {
            name: "Speakers".to_string(),
            ..OutputSound::default()
        }
    );
    let played = control.live_params();
    assert!(played.correction.enabled, "the main switch stays on");
    assert_eq!(played.correction.source, CorrectionSource::None);
    assert_eq!(played.eq, GlobalEq::default());
    let flat = TargetRef::from_preset(TargetPreset::Flat);
    assert_eq!(played.target, flat.filters().to_vec());
    assert_eq!(control.snapshot().headroom_db, 0.0);
    assert_eq!(control.live_params_of(HEADPHONES).eq, GlobalEq::default());
    assert_ne!(rig.published().as_deref(), Some("den"));
}

#[test]
fn copying_takes_the_target_and_the_eq_but_not_the_correction() {
    let mut rig = Rig::new("copy");
    let control = &mut rig.control;
    let target = TargetRef::from_preset(TargetPreset::BassForward);
    control.set_correction(SPEAKERS, &room("den")).expect("den");
    control.set_eq_of(SPEAKERS, eq(-6.0));
    control.set_eq_entry_of(SPEAKERS, Some("eq_1".to_string()));
    control.set_target_of(SPEAKERS, target.clone());
    control.name_outputs([(SPEAKERS, "Speakers")].into_iter());

    control.copy_sound(SPEAKERS, HEADPHONES);
    assert_eq!(
        control.sound_of(HEADPHONES),
        OutputSound {
            target,
            eq: eq(-6.0),
            eq_entry: Some("eq_1".to_string()),
            ..OutputSound::default()
        }
    );
}

#[test]
fn deleting_a_profile_names_the_outputs_that_lose_their_correction() {
    let mut rig = Rig::new("delete");
    let control = &mut rig.control;
    control.set_correction(SPEAKERS, &room("den")).expect("den");
    control
        .set_correction(HEADPHONES, &room("den"))
        .expect("den");
    control.set_correction("tv", &room("booth")).expect("booth");
    control.name_outputs([(SPEAKERS, "Speakers")].into_iter());

    let mut names = control.forget_profile("den");
    names.sort();
    assert_eq!(names, ["Speakers", HEADPHONES]);
    assert_eq!(control.snapshot().stage_count, 0, "it plays no more");
    assert_eq!(control.sound_of(HEADPHONES).correction, None);
    assert_eq!(control.sound_of("tv").correction.as_deref(), Some("booth"));
    assert!(control.forget_profile("den").is_empty());
}

#[test]
fn the_notice_about_a_deleted_profile_reads_well() {
    let names = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
    let notice = crate::correction_commands::commands::deleted_notice;
    assert_eq!(
        notice("Den", &names(&["Speakers"])),
        "Den was deleted. Speakers has no correction now."
    );
    assert_eq!(
        notice("Den", &names(&["Speakers", "TV", "Buds"])),
        "Den was deleted. Speakers, TV and Buds have no correction now."
    );
}

#[test]
fn the_plugin_is_told_the_correction_that_plays() {
    let mut rig = Rig::new("plugin");
    assert_eq!(rig.published().as_deref(), Some("flat"));
    rig.control
        .set_correction(SPEAKERS, &room("den"))
        .expect("den");
    assert_eq!(rig.published().as_deref(), Some("den"));
    rig.control
        .set_correction(HEADPHONES, &room("booth"))
        .expect("booth");
    assert_eq!(rig.published().as_deref(), Some("den"), "not heard yet");
    rig.control.play_on(HEADPHONES);
    assert_eq!(rig.published().as_deref(), Some("booth"));
    // Flat stands for no correction.
    let flat = rig.profiles.get("flat").expect("flat");
    rig.control.set_correction(HEADPHONES, &flat).expect("flat");
    assert_eq!(rig.control.sound_of(HEADPHONES).correction, None);
    assert_eq!(rig.published().as_deref(), Some("flat"));
}

#[test]
fn the_plugin_is_told_the_target_of_the_output_that_plays() {
    let bass = |bass_db| {
        let params = nf_target::TargetParams {
            bass_db,
            ..TargetPreset::Preference.params()
        };
        TargetRef::with_params(TargetPreset::Preference, params)
    };
    let mut rig = Rig::new("plugin-target");
    let file = rig.profiles.root().join("active.json");
    let told = || {
        let text = std::fs::read_to_string(&file).expect("pointer");
        let pointer: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        serde_json::from_value::<TargetRef>(pointer["target"].clone()).expect("a target")
    };
    assert_eq!(told(), TargetRef::from_preset(TargetPreset::Flat));

    rig.control.set_target_of(SPEAKERS, bass(3.0));
    assert_eq!(told(), bass(3.0));
    rig.control.set_target_of(HEADPHONES, bass(9.0));
    assert_eq!(told(), bass(3.0), "not heard yet");
    rig.control.play_on(HEADPHONES);
    assert_eq!(told(), bass(9.0));
    assert_eq!(rig.published().as_deref(), Some("flat"));

    // The same target again is no change, so the file stays as it is.
    let written = || {
        let file = std::fs::metadata(&file).expect("pointer");
        file.modified().expect("time")
    };
    let before = written();
    std::thread::sleep(std::time::Duration::from_millis(20));
    rig.control.set_target_of(HEADPHONES, bass(9.0));
    assert_eq!(written(), before);

    rig.control.forget_output(HEADPHONES);
    assert_eq!(told(), TargetRef::from_preset(TargetPreset::Flat));
}

#[test]
fn a_correction_that_cannot_be_read_is_left_out_and_says_why() {
    let mut rig = Rig::new("unreadable");
    rig.control
        .set_correction(HEADPHONES, &room("den"))
        .expect("den");
    rig.control.set_eq_of(HEADPHONES, eq(-6.0));
    let file = rig.profiles.root().join("den.json");
    let good = std::fs::read(&file).expect("read");
    std::fs::write(&file, "half a prof").expect("damage");

    rig.control.play_on(HEADPHONES);
    let snapshot = rig.control.snapshot();
    assert_eq!(snapshot.stage_count, 0);
    assert!(snapshot.correction_error.is_some());
    assert_eq!(snapshot.status(true, false, false), "On · EQ only");
    assert_eq!(rig.control.eq(), &eq(-6.0), "the EQ still plays");
    assert_eq!(rig.published().as_deref(), Some("flat"));
    let sound = rig.control.sound_of(HEADPHONES);
    assert_eq!(sound.correction.as_deref(), Some("den"), "it is not lost");

    std::fs::write(&file, good).expect("repair");
    rig.control.play_on(SPEAKERS);
    rig.control.play_on(HEADPHONES);
    let snapshot = rig.control.snapshot();
    assert_eq!((snapshot.stage_count, snapshot.correction_error), (2, None));
}

#[test]
fn a_changed_profile_is_heard_only_where_it_plays() {
    let mut rig = Rig::new("changed");
    let control = &mut rig.control;
    control
        .set_correction(HEADPHONES, &room("den"))
        .expect("den");
    let mut changed = room("booth");
    changed.id = "den".to_string();
    assert!(!control.profile_changed(&changed).expect("waits"));
    assert_eq!(control.snapshot().stage_count, 0);

    rig.profiles.save(&changed).expect("save");
    rig.control.play_on(HEADPHONES);
    assert_eq!(rig.control.snapshot().stage_count, 1);
    assert!(rig.control.profile_changed(&room("den")).expect("plays"));
    assert_eq!(rig.control.snapshot().stage_count, 2);
}

#[test]
fn the_status_names_what_is_in_the_sound() {
    let mut rig = Rig::new("status");
    rig.profiles.save(&headphones()).expect("save");
    let control = &mut rig.control;
    let status = |control: &CorrectionControl| control.snapshot().status(true, false, false);
    assert_eq!(status(control), "On · Nothing to change");
    control.set_target_of(SPEAKERS, TargetRef::from_preset(TargetPreset::Preference));
    assert_eq!(status(control), "On · Target only");
    control.set_compare(true);
    assert_eq!(status(control), "Bypassed · Target only");
    control.set_eq_of(SPEAKERS, eq(-6.0));
    assert_eq!(status(control), "Bypassed · EQ and Target");
    control.set_compare(false);
    assert_eq!(status(control), "On · EQ and Target");
    control.set_target_of(SPEAKERS, TargetRef::from_preset(TargetPreset::Flat));
    assert_eq!(status(control), "On · EQ only");
    control.set_correction(SPEAKERS, &room("den")).expect("den");
    let name = room("den").name;
    assert_eq!(status(control), format!("On · {name}"));

    // A comparison leaves the EQ on, a bypass does not.
    control.set_compare(true);
    assert_eq!(status(control), "Bypassed · EQ only");
    control.set_bypass(true);
    assert_eq!(status(control), "Bypassed · Original sound");
    control.set_bypass(false);

    // Another output names its own correction, and a design is not the profile.
    control
        .set_correction(HEADPHONES, &headphones())
        .expect("on");
    let other = control.snapshot_of(HEADPHONES).plays;
    assert_eq!(other, headphones().name);
    let design = control.snapshot().settings;
    let preview = control.set_preview(Some(design)).expect("preview");
    assert_eq!(preview.status(true, false, false), "On · Room correction");
    control.set_preview(None).expect("profile");

    let mut renamed = room("den");
    renamed.name = "Attic".to_string();
    assert!(control.profile_changed(&renamed).expect("plays"));
    assert_eq!(status(control), "On · Attic");

    let on = control.snapshot();
    assert_eq!(on.status(false, false, false), "Not running");
    assert_eq!(on.status(true, true, false), "Stopped");
    let off = control.set_enabled(false).expect("off");
    assert_eq!(off.status(true, false, false), "Off · Original sound");
    assert_eq!(off.status(false, false, true), "Direct to device");
}

#[test]
fn any_output_can_be_resolved_for_a_chain_of_its_own() {
    let mut rig = Rig::new("resolved");
    let mut night = night_room_profile(1.0);
    night.id = "night".to_string();
    rig.profiles.save(&night).expect("save");
    let control = &mut rig.control;
    control.set_eq_of(SPEAKERS, eq(-6.0));
    control.set_correction(HEADPHONES, &night).expect("night");
    control.set_eq_of(HEADPHONES, eq(2.0));
    control.set_bypass(true);

    // As it waits, and as it plays: the same but for what the listener does.
    let waiting = control.live_params_of(HEADPHONES);
    assert_eq!(waiting.eq, eq(2.0));
    assert!(!waiting.bypassed, "the bypass is on the speakers");
    assert!(control.live_params_of(SPEAKERS).bypassed);
    control.set_bypass(false);
    control.play_on(HEADPHONES);
    assert_eq!(waiting, control.live_params_of(HEADPHONES));
    assert_eq!(control.live_params_of(HEADPHONES), control.live_params());

    control.set_enabled(false).expect("off");
    assert!(!control.live_params_of(SPEAKERS).correction.enabled);
    let mut unused = CorrectionControl::default().live_params();
    unused.correction.enabled = false;
    unused.process = false;
    assert_eq!(control.live_params_of("never used"), unused);
}

#[test]
fn a_view_of_a_waiting_output_shows_what_it_would_play() {
    let mut rig = Rig::new("view");
    let den = rig.profiles.get("den").expect("den");
    rig.control
        .set_correction(HEADPHONES, &den)
        .expect("correction");
    rig.control.set_eq_of(HEADPHONES, eq(9.0));
    rig.control.set_enabled(true).expect("switch");

    let viewed = rig.control.snapshot_of(HEADPHONES);
    assert_eq!(viewed.output.as_deref(), Some(HEADPHONES));
    assert_eq!(rig.control.snapshot().stage_count, 0, "speakers play flat");
    assert_eq!(rig.published(), Some("flat".to_string()), "nothing moved");

    assert!(rig.control.play_on(HEADPHONES));
    let played = rig.control.snapshot();
    assert_eq!(viewed.settings, played.settings);
    assert_eq!(viewed.stage_count, played.stage_count);
    assert_eq!(viewed.eq_active, played.eq_active);
    assert_eq!(viewed.headroom_db, played.headroom_db);
    assert!(viewed.headroom_db < -8.0, "{}", viewed.headroom_db);
}

/// A headphone correction with one 4 dB cut at 50 Hz.
fn headphones() -> Profile {
    let mut profile = room("hd600");
    profile.correction = Correction::Headphone(HeadphoneCorrection {
        model_name: "HD 600".to_string(),
        source: "hd600.txt".to_string(),
        file_sha256: "a".repeat(64),
        kind: HeadphoneCorrectionKind::Parametric,
        bands: vec![ParametricBand {
            frequency_hz: 50.0,
            gain_db: -4.0,
            ..ParametricBand::default()
        }],
        points: Vec::new(),
        preamp_db: 0.0,
    });
    profile
}

#[test]
fn the_target_is_heard_on_every_profile_and_never_twice() {
    let mut rig = Rig::new("target");
    let control = &mut rig.control;
    let mut runtime = control.prepare_session(48_000).expect("session");
    let mut bass = || {
        let packet = runtime.eq_consumer.read();
        let engine = packet.engine.as_ref().expect("a published engine");
        engine.response_db(30.0) - engine.response_db(1_000.0)
    };
    assert!(!control.snapshot().target_active, "a new output is flat");

    let target = TargetRef::from_preset(TargetPreset::Preference);
    control.set_target_of(SPEAKERS, target.clone());
    assert!(control.snapshot().target_active);
    assert!((bass() - 6.0).abs() < 0.7, "without a correction");
    assert!(!control.snapshot().eq_active, "the EQ itself is flat");

    control
        .set_correction(SPEAKERS, &headphones())
        .expect("headphones");
    assert!(control.snapshot().target_active);
    assert!((bass() - 6.0).abs() < 0.7, "with a headphone correction");

    // A room correction was designed to a target already.
    control.set_correction(SPEAKERS, &room("den")).expect("den");
    assert!(!control.snapshot().target_active);
    assert!(bass().abs() < 0.01, "with a room correction");
    assert_eq!(control.sound_of(SPEAKERS).target, target, "still stored");

    // So is a room design the Listen step plays before it is saved.
    let flat = Profile {
        correction: Correction::None,
        ..room("flat")
    };
    control.set_correction(SPEAKERS, &flat).expect("none");
    let design = CorrectionSettings::from_profile(&room("den")).expect("design");
    control.set_preview(Some(design)).expect("preview");
    assert!(bass().abs() < 0.01, "during a room preview");
    control.set_preview(None).expect("no preview");
    assert!((bass() - 6.0).abs() < 0.7, "after the preview");

    // A chain of its own gets the same rule.
    control.play_on(HEADPHONES);
    assert_eq!(control.live_params_of(SPEAKERS).target, target.filters());
    control.set_correction(SPEAKERS, &room("den")).expect("den");
    assert!(control.live_params_of(SPEAKERS).target.is_empty());
}

#[test]
fn the_suggested_preamp_covers_the_real_peak_of_every_layer() {
    let mut rig = Rig::new("preamp");
    rig.profiles.save(&headphones()).expect("save profile");
    let control = &mut rig.control;
    let boost = |gain_db: f32, count: usize| {
        let mut boosted = GlobalEq {
            preamp_db: -1.0,
            ..GlobalEq::default()
        };
        boosted.parametric.bands = vec![
            ParametricBand {
                frequency_hz: 50.0,
                gain_db,
                ..ParametricBand::default()
            };
            count
        ];
        boosted
    };
    assert_eq!(control.suggested_preamp_db(SPEAKERS), 0.0);
    control.set_eq_of(SPEAKERS, boost(6.0, 1));
    assert_eq!(control.suggested_preamp_db(SPEAKERS), -6.0);
    // Two bands on one frequency add up.
    control.set_eq_of(SPEAKERS, boost(6.0, 2));
    assert_eq!(control.suggested_preamp_db(SPEAKERS), -12.0);

    // The target adds its bass, and the correction takes some out.
    control.set_eq_of(SPEAKERS, boost(6.0, 1));
    control.set_target_of(SPEAKERS, TargetRef::from_preset(TargetPreset::Preference));
    let with_target = control.suggested_preamp_db(SPEAKERS);
    assert!((-12.0..-10.5).contains(&with_target), "{with_target}");
    control
        .set_correction(SPEAKERS, &headphones())
        .expect("headphones");
    let corrected = control.suggested_preamp_db(SPEAKERS);
    assert!((-9.0..-6.5).contains(&corrected), "{corrected}");

    // Neither the switch nor an A/B changes what the saved sound needs, and a
    // preamp that follows the advice leaves the automatic headroom nothing.
    control.set_audition(Some(boost(12.0, 1)));
    control.set_enabled(false).expect("off");
    assert_eq!(control.suggested_preamp_db(SPEAKERS), corrected);
    control.set_enabled(true).expect("on");
    let mut followed = boost(6.0, 1);
    followed.preamp_db = corrected;
    control.set_eq_of(SPEAKERS, followed);
    assert_eq!(control.suggested_preamp_db(SPEAKERS), corrected);
    let headroom = control.snapshot().headroom_db;
    assert!((-0.02..=0.0).contains(&headroom), "{headroom}");

    // The same advice for an output that only waits.
    control.play_on(HEADPHONES);
    assert_eq!(control.suggested_preamp_db(SPEAKERS), corrected);
}
