use super::*;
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

    /// The control as the app builds it at launch.
    fn launch(&self) -> CorrectionControl {
        let mut control = CorrectionControl::default();
        control.restore(SoundStore::new(self.file()));
        control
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

fn saved_in(path: &Path) -> SavedSound {
    serde_json::from_str(&std::fs::read_to_string(path).expect("saved file")).expect("saved sound")
}

#[test]
fn a_restart_brings_back_the_eq_its_entry_and_the_switch() {
    let folder = Folder::new("restart");
    let mut control = folder.launch();
    assert!(control.is_enabled(), "a fresh install starts with it on");
    assert_eq!(control.eq(), &GlobalEq::default());
    control.set_eq(cut(-6.0));
    control.set_eq_entry(Some("eq_1".to_string()));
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
    let edited = Instant::now();
    for step in 1..=50_u8 {
        control.set_eq(cut(-f32::from(step) / 10.0));
    }
    if edited.elapsed() < WRITE_DELAY {
        assert!(!folder.file().exists(), "a drag must not write per step");
    }
    while !folder.file().exists() {
        assert!(edited.elapsed() < Duration::from_secs(20), "never written");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(saved_in(&folder.file()).eq, cut(-5.0));
}

#[test]
fn a_change_after_a_write_is_written_too() {
    let folder = Folder::new("later");
    let mut control = folder.launch();
    control.set_eq(cut(-1.0));
    control.flush_saved();
    control.set_eq(cut(-2.0));
    let edited = Instant::now();
    while saved_in(&folder.file()).eq != cut(-2.0) {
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
fn an_eq_the_engine_refuses_starts_flat_and_keeps_the_switch() {
    let folder = Folder::new("invalid");
    let sound = SavedSound {
        on: false,
        eq: cut(900.0),
        eq_entry: Some("eq_1".to_string()),
    };
    std::fs::write(folder.file(), serde_json::to_string(&sound).expect("text")).expect("write");
    let control = folder.launch();
    assert_eq!(control.eq(), &GlobalEq::default());
    assert_eq!(control.eq_entry(), None);
    assert!(!control.is_enabled());
}

#[test]
fn a_failed_write_is_tried_again_at_quit() {
    let folder = Folder::new("failed");
    let blocked = folder.0.join("data");
    std::fs::write(&blocked, "a file where the folder belongs").expect("write");
    let mut control = CorrectionControl::default();
    control.restore(SoundStore::new(blocked.join("sound.json")));
    control.set_eq(cut(-4.0));
    control.flush_saved();
    std::fs::remove_file(&blocked).expect("unblock");
    control.flush_saved();
    assert_eq!(saved_in(&blocked.join("sound.json")).eq, cut(-4.0));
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
    assert_eq!(saved_in(&folder.file()).eq, cut(-9.0));

    control.set_eq(cut(-8.0));
    assert_eq!(control.live_params().eq, cut(-8.0));
}
