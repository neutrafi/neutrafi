//! Paired-device store: persistence, token lookup, revoke, labels and hashing.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "nf-remote-server-store-{label}-{}-{now}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn added_device_round_trips_through_reopen_without_the_raw_token() {
    let dir = temp_dir("reopen");
    let store = DeviceStore::open(&dir).unwrap();
    let row = store.add("  Studio Phone  ", "raw-token-value").unwrap();
    assert_eq!(row.label, "Studio Phone");
    assert_eq!(row.last_seen_at, None);

    let reopened = DeviceStore::open(&dir).unwrap();
    assert_eq!(reopened.list().unwrap(), vec![row.clone()]);
    let text = fs::read_to_string(dir.join(STORE_FILE)).unwrap();
    assert!(!text.contains("raw-token-value"), "only the hash is stored");
    assert!(text.contains(&sha256_hex(b"raw-token-value")));
    fs::remove_dir_all(dir).ok();
}

#[test]
fn labels_are_trimmed_defaulted_and_capped_at_64_chars() {
    let dir = temp_dir("labels");
    let store = DeviceStore::open(&dir).unwrap();
    let long = "x".repeat(100);
    let cases = [
        ("", "Phone"),
        ("   \t ", "Phone"),
        ("  Kitchen  ", "Kitchen"),
        (long.as_str(), &"x".repeat(64)),
    ];
    for (input, want) in cases {
        let row = store.add(input, "tok").unwrap();
        assert_eq!(row.label, want, "input {input:?}");
    }
    fs::remove_dir_all(dir).ok();
}

#[test]
fn find_by_token_matches_only_the_exact_token() {
    let dir = temp_dir("find");
    let store = DeviceStore::open(&dir).unwrap();
    let row = store.add("Phone", "good-token").unwrap();
    assert_eq!(store.find_by_token("good-token").unwrap(), Some(row));
    for wrong in ["", "good-token ", "Good-token", "good"] {
        assert_eq!(store.find_by_token(wrong).unwrap(), None, "{wrong:?}");
    }
    fs::remove_dir_all(dir).ok();
}

#[test]
fn revoke_removes_the_device_and_its_token_immediately() {
    let dir = temp_dir("revoke");
    let store = DeviceStore::open(&dir).unwrap();
    let row = store.add("Phone", "tok").unwrap();
    assert!(store.contains(&row.id).unwrap());
    assert!(store.revoke(&row.id).unwrap(), "first revoke removes a row");
    assert!(
        !store.revoke(&row.id).unwrap(),
        "second revoke finds nothing"
    );
    assert!(!store.contains(&row.id).unwrap());
    assert_eq!(store.find_by_token("tok").unwrap(), None);
    let reopened = DeviceStore::open(&dir).unwrap();
    assert!(reopened.list().unwrap().is_empty(), "revoke is persisted");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn failed_writes_leave_the_paired_devices_unchanged() {
    let dir = temp_dir("write-fails");
    let store = DeviceStore::open(&dir).unwrap();
    let kept = store.add("Kept", "kept-token").unwrap();
    fs::remove_dir_all(&dir).unwrap();

    assert!(store.add("Lost", "lost-token").is_err());
    assert_eq!(
        store.find_by_token("lost-token").unwrap(),
        None,
        "a phone whose pairing failed cannot sign in"
    );
    assert!(store.revoke(&kept.id).is_err());
    assert!(
        store.contains(&kept.id).unwrap(),
        "a failed revoke keeps the phone, as the next launch will"
    );
    assert_eq!(store.list().unwrap(), vec![kept]);
}

#[test]
fn touch_sets_last_seen_for_known_devices_and_ignores_unknown_ids() {
    let dir = temp_dir("touch");
    let store = DeviceStore::open(&dir).unwrap();
    let row = store.add("Phone", "tok").unwrap();
    store.touch("no-such-device").unwrap();
    assert_eq!(store.list().unwrap()[0].last_seen_at, None);
    store.touch(&row.id).unwrap();
    let seen = store.list().unwrap()[0].last_seen_at.clone();
    assert!(seen.is_some_and(|value| value.ends_with('Z')));
    fs::remove_dir_all(dir).ok();
}

#[test]
fn a_damaged_file_is_kept_aside_and_the_store_starts_empty() {
    let dir = temp_dir("corrupt");
    fs::write(dir.join(STORE_FILE), "{ not json").unwrap();
    let store = DeviceStore::open(&dir).expect("Remote can still start");
    assert!(store.list().unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(dir.join("paired-devices.json.bad")).unwrap(),
        "{ not json"
    );
    fs::remove_dir_all(dir).ok();
}

#[test]
fn open_rejects_an_unreadable_store_path() {
    let as_directory = temp_dir("as-dir");
    fs::create_dir_all(as_directory.join(STORE_FILE)).unwrap();
    assert!(matches!(
        DeviceStore::open(&as_directory),
        Err(StoreError::Io(_))
    ));
    fs::remove_dir_all(as_directory).ok();
}

#[test]
fn open_treats_a_missing_file_as_an_empty_store() {
    let dir = temp_dir("empty");
    let store = DeviceStore::open(&dir).unwrap();
    assert!(store.list().unwrap().is_empty());
    fs::remove_dir_all(dir).ok();
}

#[test]
fn constant_time_eq_requires_equal_length_and_bytes() {
    let cases: &[(&[u8], &[u8], bool)] = &[
        (b"", b"", true),
        (b"abc", b"abc", true),
        (b"abc", b"abd", false),
        (b"abc", b"ab", false),
        (b"", b"a", false),
    ];
    for (left, right, want) in cases {
        assert_eq!(
            constant_time_eq(left, right),
            *want,
            "{left:?} vs {right:?}"
        );
    }
}

#[test]
fn sha256_and_hex_match_known_vectors() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(hex_lower(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
    assert_eq!(hex_lower(&[]), "");
}

#[test]
fn format_unix_ms_renders_rfc3339_and_falls_back_when_out_of_range() {
    assert_eq!(format_unix_ms(0), "1970-01-01T00:00:00Z");
    assert_eq!(format_unix_ms(1_700_000_000_999), "2023-11-14T22:13:20Z");
    assert_eq!(format_unix_ms(u64::MAX), "1970-01-01T00:00:00Z");
}
