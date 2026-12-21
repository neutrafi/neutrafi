use super::*;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nf-audio-linux-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir.join("nested").join("restore.json")
}

fn saved(previous: Option<&str>, pins: Vec<Pin>) -> Saved {
    Saved {
        previous: previous.map(str::to_owned),
        pins,
    }
}

#[test]
fn round_trip_keeps_the_previous_sink() {
    let path = scratch("named");
    write(&path, &saved(Some("fake-speakers"), Vec::new())).expect("write");
    assert_eq!(
        read(&path).expect("read"),
        Some(saved(Some("fake-speakers"), Vec::new()))
    );
    remove(&path).expect("remove");
    assert_eq!(read(&path).expect("read after remove"), None);
}

#[test]
fn unset_default_is_saved_and_read_back_as_none() {
    let path = scratch("unset");
    write(&path, &saved(None, Vec::new())).expect("write");
    assert_eq!(read(&path).expect("read"), Some(saved(None, Vec::new())));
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

#[test]
fn pins_round_trip_with_and_without_a_previous_target() {
    let path = scratch("pins");
    let pins = vec![
        Pin {
            node: 46,
            name: "neutrafi-test-pinned".into(),
            previous: Some(("Spa:Id".into(), "19".into())),
        },
        Pin {
            node: 47,
            name: "neutrafi-test-unpinned".into(),
            previous: None,
        },
    ];
    write(&path, &saved(Some("fake-headphones"), pins.clone())).expect("write");
    assert_eq!(
        read(&path).expect("read"),
        Some(saved(Some("fake-headphones"), pins))
    );
    remove(&path).expect("remove");
}

#[test]
fn the_old_file_format_without_pins_still_reads() {
    let path = scratch("old");
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(&path, r#"{"previous":"fake-headphones"}"#).expect("write");
    assert_eq!(
        read(&path).expect("read"),
        Some(saved(Some("fake-headphones"), Vec::new()))
    );
}

#[test]
fn malformed_or_truncated_files_are_refused_with_a_reason() {
    let path = scratch("brokenjson");
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(&path, "{not json").expect("write");
    let error = read(&path).unwrap_err();
    assert!(error.to_string().contains("restore file:"), "{error}");

    fs::write(&path, r#"{"previous":"fake","pins":[{"name":"x"}]}"#).expect("write");
    let error = read(&path).unwrap_err();
    assert!(error.to_string().contains("no node"), "{error}");
    remove(&path).expect("remove");
}

#[test]
fn a_pin_target_must_carry_both_a_type_and_a_value() {
    let path = scratch("badtarget");
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(
        &path,
        r#"{"previous":"fake","pins":[{"node":1,"name":"app","previous":{"value":"7"}}]}"#,
    )
    .expect("write");
    let error = read(&path).unwrap_err();
    assert!(error.to_string().contains("no type"), "{error}");

    fs::write(
        &path,
        r#"{"previous":"fake","pins":[{"node":1,"name":"app","previous":{"type":"Spa:Id"}}]}"#,
    )
    .expect("write");
    let error = read(&path).unwrap_err();
    assert!(error.to_string().contains("no value"), "{error}");
    remove(&path).expect("remove");
}

#[test]
fn io_failures_while_reading_removing_or_writing_are_reported() {
    let dir = scratch("iodir");
    fs::create_dir_all(&dir).expect("dir");
    let error = read(&dir).unwrap_err();
    assert!(error.to_string().contains("restore file:"), "{error}");
    let error = remove(&dir).unwrap_err();
    assert!(error.to_string().contains("restore file:"), "{error}");

    let blocker = dir.join("blocker");
    fs::write(&blocker, b"file").expect("blocker");
    let under_file = blocker.join("restore.json");
    let error = write(&under_file, &saved(None, Vec::new())).unwrap_err();
    assert!(error.to_string().contains("restore file:"), "{error}");

    let taken = dir.join("taken");
    fs::create_dir_all(&taken).expect("target dir");
    let error = write(&taken, &saved(None, Vec::new())).unwrap_err();
    assert!(error.to_string().contains("restore file:"), "{error}");
    let temp = dir.join("taken.tmp");
    let _ = fs::remove_file(temp);
    let _ = fs::remove_file(blocker);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_previous_sink_and_pin_name_use_base_names() {
    let path = scratch("base");
    let pins = vec![Pin {
        node: 46,
        name: "app-stream.4".into(),
        previous: Some(("Spa:Id".into(), "19".into())),
    }];
    write(&path, &saved(Some("fake-speakers.12"), pins)).expect("write");
    assert_eq!(
        read(&path).expect("read"),
        Some(saved(
            Some("fake-speakers"),
            vec![Pin {
                node: 46,
                name: "app-stream".into(),
                previous: Some(("Spa:Id".into(), "19".into())),
            }]
        ))
    );
    let text = fs::read_to_string(&path).expect("text");
    assert!(!text.contains(".12"), "{text}");
    assert!(!text.contains("app-stream.4"), "{text}");
    remove(&path).expect("remove");
}
