use super::*;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nf-audio-linux-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir.join("nested").join("restore.json")
}

#[test]
fn round_trip_keeps_the_previous_sink() {
    let path = scratch("named");
    write(&path, Some("fake-speakers")).expect("write");
    assert_eq!(
        read(&path).expect("read"),
        Some(Some("fake-speakers".into()))
    );
    remove(&path).expect("remove");
    assert_eq!(read(&path).expect("read after remove"), None);
}

#[test]
fn unset_default_is_saved_and_read_back_as_none() {
    let path = scratch("unset");
    write(&path, None).expect("write");
    assert_eq!(read(&path).expect("read"), Some(None));
    remove(&path).expect("remove");
    remove(&path).expect("removing a missing file is fine");
}

#[test]
fn a_file_without_previous_is_an_error() {
    let path = scratch("broken");
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(&path, r#"{"other":1}"#).expect("write");
    assert!(read(&path).is_err());
}
