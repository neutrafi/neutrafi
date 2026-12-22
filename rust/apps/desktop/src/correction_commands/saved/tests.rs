use super::*;
use crate::correction_commands::tests::room_profile;
use nf_eq::ParametricBand;
use std::path::Path;
use std::time::Instant;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("nf-sound-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("test folder");
        Self(path)
    }

    fn file(&self) -> PathBuf {
        self.0.join("sound.json")
    }

    fn profiles(&self) -> ProfileStore {
        ProfileStore::new(self.0.join("profiles"))
    }

    /// The control as the app builds it at launch, with "desk" as the output
    /// that plays.
    fn launch(&self) -> CorrectionControl {
        self.launch_on(Some("desk"), OldSound::default())
    }

    fn launch_on(&self, output: Option<&str>, old: OldSound) -> CorrectionControl {
        let mut control = CorrectionControl::default();
        let store = SoundStore::new(self.file());
        control.restore(store, self.profiles(), output, || old);
        control
    }

    /// Store a profile with a room correction.
    fn room(&self, id: &str) {
        let mut profile = room_profile(id);
        profile.id = id.to_string();
        self.profiles().save(&profile).expect("save profile");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cut(gain_db: f32) -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.bands = vec![ParametricBand {
        frequency_hz: 1_000.0,
        gain_db,
        ..ParametricBand::default()
    }];
    eq
}

/// The EQ the file holds for the output that plays in these tests.
fn saved_in(path: &Path) -> GlobalEq {
    let (saved, per_output) = SoundStore::new(path.to_path_buf()).load();
    assert!(per_output);
    saved.outputs["desk"].eq.clone()
}

#[test]
fn a_restart_brings_back_the_eq_its_entry_and_the_switch() {
    let folder = Folder::new("restart");
    let mut control = folder.launch();
    assert!(control.is_enabled(), "a fresh install starts with it on");
    assert_eq!(control.eq(), &GlobalEq::default());
    control.set_eq(cut(-6.0));
    control.set_eq_entry_of("desk", Some("eq_1".to_string()));
    // Edited after it was saved to the library.
    control.set_eq(cut(-9.0));
    control.switch(false).expect("off");
    // The app quits before the write was due.
    control.flush_saved();

    let mut control = folder.launch();
    assert_eq!(control.eq(), &cut(-9.0));
    assert_eq!(control.eq_entry(), Some("eq_1"));
    assert!(!control.is_enabled());

    control.switch(true).expect("on");
    let runtime = control.prepare_session(48_000).expect("session");
    let heard = runtime.eq.response_db(1_000.0);
    assert!((heard + 9.0).abs() < 0.01, "the engine plays {heard} dB");
}

#[test]
fn a_change_reaches_the_disk_without_a_quit() {
    let folder = Folder::new("crash");
    let mut control = folder.launch();
    let first = std::fs::read(folder.file()).expect("written at launch");
    let written = || std::fs::read(folder.file()).is_ok_and(|now| now != first);
    let edited = Instant::now();
    for step in 1..=50_u8 {
        control.set_eq(cut(-f32::from(step) / 10.0));
    }
    if edited.elapsed() < WRITE_DELAY {
        assert!(!written(), "a drag must not write per step");
    }
    while !written() {
        assert!(edited.elapsed() < Duration::from_secs(20), "never written");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(saved_in(&folder.file()), cut(-5.0));
}

#[test]
fn a_change_after_a_write_is_written_too() {
    let folder = Folder::new("later");
    let mut control = folder.launch();
    control.set_eq(cut(-1.0));
    control.flush_saved();
    control.set_eq(cut(-2.0));
    let edited = Instant::now();
    while saved_in(&folder.file()) != cut(-2.0) {
        assert!(edited.elapsed() < Duration::from_secs(20), "never written");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_damaged_file_starts_flat_and_is_replaced_by_the_next_change() {
    let folder = Folder::new("damaged");
    for text in ["", "{\"on\": false, \"eq\": {", "[]", "\u{0}\u{0}"] {
        std::fs::write(folder.file(), text).expect("write");
        let mut control = folder.launch();
        assert_eq!(control.eq(), &GlobalEq::default(), "from {text:?}");
        assert!(control.is_enabled(), "from {text:?}");
        control.set_eq(cut(-3.0));
        control.flush_saved();
        assert_eq!(folder.launch().eq(), &cut(-3.0));
    }
}

#[test]
fn a_damaged_entry_loses_only_what_is_damaged() {
    let folder = Folder::new("entries");
    folder.room("den");
    let eq = serde_json::to_value(cut(-3.0)).expect("eq");
    let refused = serde_json::to_value(cut(900.0)).expect("eq");
    let text = serde_json::json!({
        "on": false,
        "outputs": {
            "desk": { "name": "Desk", "correction": "den", "eq": refused, "eqEntry": "eq_1" },
            "tv": 7,
            "buds": { "name": 5, "target": { "preset": "nope" }, "eq": eq, "eqEntry": "eq_2" },
        }
    });
    std::fs::write(folder.file(), text.to_string()).expect("write");

    let control = folder.launch();
    assert!(!control.is_enabled(), "the switch is kept");
    let desk = control.sound_of("desk");
    assert_eq!(desk.eq, GlobalEq::default(), "an EQ the engine refuses");
    assert_eq!(desk.eq_entry, None, "the entry goes with its EQ");
    assert_eq!(desk.correction.as_deref(), Some("den"));
    assert_eq!(control.sound_of("tv"), OutputSound::default());
    let buds = control.sound_of("buds");
    assert_eq!(buds.eq, cut(-3.0));
    assert_eq!(buds.eq_entry.as_deref(), Some("eq_2"));
    assert_eq!(buds.target, OutputSound::default().target);
}

#[test]
fn an_older_file_gives_its_eq_and_profile_to_the_output_that_plays() {
    let folder = Folder::new("older");
    folder.profiles().ensure_seeded().expect("seed");
    folder.room("den");
    folder.room("booth");
    folder
        .profiles()
        .publish_active(Some("den"))
        .expect("active profile of the old version");
    let old_file = serde_json::json!({ "on": false, "eq": cut(-6.0), "eqEntry": "eq_1" });
    std::fs::write(folder.file(), old_file.to_string()).expect("write");
    let bound = [
        ("desk", "booth"),
        ("tv", "booth"),
        ("buds", "flat"),
        ("usb", "gone"),
    ];
    let old = OldSound {
        corrections: bound
            .map(|(output, id)| (output.to_string(), id.to_string()))
            .into(),
    };

    let control = folder.launch_on(Some("desk"), old);
    assert!(!control.is_enabled());
    let desk = control.sound_of("desk");
    assert_eq!(
        desk.correction.as_deref(),
        Some("den"),
        "what was heard wins"
    );
    assert_eq!((desk.eq, desk.eq_entry), (cut(-6.0), Some("eq_1".into())));
    assert_eq!(control.sound_of("tv").correction.as_deref(), Some("booth"));
    assert_eq!(control.sound_of("tv").eq, GlobalEq::default());
    for none in ["buds", "usb"] {
        assert_eq!(control.sound_of(none).correction, None, "{none}");
    }

    // It is one format from here on: the old places are not read again.
    let again = folder.launch_on(Some("tv"), OldSound::default());
    assert_eq!(again.sound_of("desk").eq, cut(-6.0));
    assert_eq!(again.sound_of("tv").correction.as_deref(), Some("booth"));
}

#[test]
fn a_sound_set_without_any_output_goes_to_the_first_that_plays() {
    let folder = Folder::new("no-output");
    let mut control = folder.launch_on(None, OldSound::default());
    assert_eq!(control.output(), None);
    control.set_eq(cut(-4.0));
    control.flush_saved();

    let mut control = folder.launch_on(None, OldSound::default());
    assert_eq!(control.eq(), &cut(-4.0), "kept over a restart");
    assert!(control.play_on("desk"));
    assert_eq!(control.eq(), &cut(-4.0));
    assert!(control.play_on("tv"));
    assert_eq!(control.eq(), &GlobalEq::default(), "only the first one");
}

#[test]
fn a_hundred_outputs_come_back() {
    let folder = Folder::new("hundred");
    let mut control = folder.launch();
    for number in 1..=100_u8 {
        control.set_eq_of(&format!("output-{number}"), cut(-f32::from(number) / 10.0));
    }
    control.flush_saved();
    let control = folder.launch();
    assert_eq!(control.sounds().len(), 101, "and the one that plays");
    for number in 1..=100_u8 {
        let sound = control.sound_of(&format!("output-{number}"));
        assert_eq!(sound.eq, cut(-f32::from(number) / 10.0));
    }
}

#[test]
fn a_failed_write_is_tried_again_at_quit() {
    let folder = Folder::new("failed");
    let blocked = folder.0.join("data");
    std::fs::write(&blocked, "a file where the folder belongs").expect("write");
    let mut control = CorrectionControl::default();
    let store = SoundStore::new(blocked.join("sound.json"));
    control.restore(store, folder.profiles(), Some("desk"), OldSound::default);
    control.set_eq(cut(-4.0));
    control.flush_saved();
    std::fs::remove_file(&blocked).expect("unblock");
    control.flush_saved();
    assert_eq!(saved_in(&blocked.join("sound.json")), cut(-4.0));
}

#[test]
fn an_audition_is_heard_but_never_saved_and_an_edit_ends_it() {
    let folder = Folder::new("audition");
    let mut control = folder.launch();
    control.set_eq(cut(-9.0));
    control.set_audition(Some(cut(-2.0)));
    assert_eq!(control.eq(), &cut(-9.0), "the editor keeps its EQ");
    assert_eq!(control.live_params().eq, cut(-2.0));
    // Any save while it plays keeps the user's EQ.
    control.switch(false).expect("off");
    control.flush_saved();
    assert_eq!(saved_in(&folder.file()), cut(-9.0));

    control.set_eq(cut(-8.0));
    assert_eq!(control.live_params().eq, cut(-8.0));
}
