//! No test touches the network: `MemoryFetch` answers from a map and counts calls.
use super::{fetch_eq, search, Cache, Source};
use crate::CommandError;
use nf_headphone::eq_file::EqFileFormat;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

const TEST_SOURCE: Source = Source {
    id: "test",
    name: "Test source",
    homepage: "https://example.test",
    index_url: "https://example.test/index.json",
    licence_note: "test only",
};
const TEST_SOURCES: &[Source] = &[TEST_SOURCE];
const INDEX: &str = r#"[
  {"name": "Sennheiser HD 650", "url": "https://example.test/hd650.txt"},
  {"name": "Sennheiser HD 650 Pro", "url": "https://example.test/hd650pro.txt"},
  {"name": "Sénnheiser HD 600", "url": "https://example.test/hd600.txt"},
  {"name": "Hifiman Sundara", "url": "https://example.test/sundara.txt"}
]"#;
const PARAMETRIC: &str = "Preamp: -6.2 dB\nFilter 1: ON PK Fc 63 Hz Gain -4.5 dB Q 3.2\n";

#[derive(Default)]
struct MemoryFetch {
    files: HashMap<String, String>,
    calls: Cell<usize>,
    offline: Cell<bool>,
    seen: RefCell<Vec<String>>,
}

impl MemoryFetch {
    fn with_files() -> Self {
        let mut fetch = Self::default();
        fetch
            .files
            .insert(TEST_SOURCE.index_url.to_string(), INDEX.to_string());
        fetch.files.insert(
            "https://example.test/hd650.txt".to_string(),
            PARAMETRIC.to_string(),
        );
        fetch
    }
}

impl super::service::Fetch for MemoryFetch {
    fn text(&self, url: &str) -> Result<String, String> {
        self.calls.set(self.calls.get() + 1);
        self.seen.borrow_mut().push(url.to_string());
        if self.offline.get() {
            return Err("no route to host".to_string());
        }
        self.files
            .get(url)
            .cloned()
            .ok_or_else(|| "404 Not Found".to_string())
    }
}

fn scratch_cache() -> Cache {
    scratch_cache_at().0
}

fn scratch_cache_at() -> (Cache, PathBuf) {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let root: PathBuf = std::env::temp_dir().join(format!(
        "nf-desktop-eq-online-{}-{nanos}-{seq}",
        std::process::id()
    ));
    (Cache::new(root.clone()), root)
}

fn code(error: CommandError) -> String {
    serde_json::to_value(&error).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn sources_not_on_the_allowlist_are_refused_before_any_fetch() {
    let fetch = MemoryFetch::with_files();
    let cache = scratch_cache();
    let other = "someone-else";
    let found = search(TEST_SOURCES, true, &fetch, &cache, other, "hd 650");
    assert_eq!(code(found.unwrap_err()), "eq.online.not_allowed");
    let fetched = fetch_eq(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        other,
        "https://example.test/hd650.txt",
        "HD 650",
    );
    assert_eq!(code(fetched.unwrap_err()), "eq.online.not_allowed");
    // The shipped allowlist is empty, so every id is refused.
    let empty = search(super::ALLOWED_SOURCES, true, &fetch, &cache, "test", "hd");
    assert_eq!(code(empty.unwrap_err()), "eq.online.not_allowed");
    assert_eq!(fetch.calls.get(), 0);
}

#[test]
fn search_is_refused_while_the_switch_is_off() {
    let fetch = MemoryFetch::with_files();
    let error = search(TEST_SOURCES, false, &fetch, &scratch_cache(), "test", "hd").unwrap_err();
    assert_eq!(code(error), "eq.online.off");
    assert_eq!(fetch.calls.get(), 0);
}

#[test]
fn search_ranks_whole_name_matches_first_and_ignores_case_and_accents() {
    let fetch = MemoryFetch::with_files();
    let hits = search(
        TEST_SOURCES,
        true,
        &fetch,
        &scratch_cache(),
        "test",
        "HD 650",
    )
    .unwrap();
    let names: Vec<&str> = hits.iter().map(|hit| hit.name.as_str()).collect();
    assert_eq!(names, ["Sennheiser HD 650", "Sennheiser HD 650 Pro"]);
    // Accents fold both ways: the plain query finds the accented name.
    let accented = search(
        TEST_SOURCES,
        true,
        &fetch,
        &scratch_cache(),
        "test",
        "SENNHEISER hd 600",
    )
    .unwrap();
    assert_eq!(
        accented
            .iter()
            .map(|hit| hit.name.as_str())
            .collect::<Vec<_>>(),
        ["Sénnheiser HD 600"]
    );
    assert!(
        search(TEST_SOURCES, true, &fetch, &scratch_cache(), "test", "   ")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_fresh_saved_index_is_used_without_asking_the_source() {
    let fetch = MemoryFetch::with_files();
    let cache = scratch_cache();
    search(TEST_SOURCES, true, &fetch, &cache, "test", "hd").unwrap();
    search(TEST_SOURCES, true, &fetch, &cache, "test", "sundara").unwrap();
    assert_eq!(
        fetch.calls.get(),
        1,
        "the second search reads the saved index"
    );
}

#[test]
fn an_old_copy_is_refetched_but_used_when_offline() {
    let fetch = MemoryFetch::with_files();
    let (cache, root) = scratch_cache_at();
    search(TEST_SOURCES, true, &fetch, &cache, "test", "hd").unwrap();
    // Age the saved index past the limit.
    let old = SystemTime::now() - Duration::from_secs(8 * 24 * 60 * 60);
    let path = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();

    fetch.offline.set(true);
    let hits = search(TEST_SOURCES, true, &fetch, &cache, "test", "sundara").unwrap();
    assert_eq!(hits.len(), 1, "the old copy answers while offline");
    assert_eq!(
        fetch.calls.get(),
        2,
        "the source was asked once, and it failed"
    );
}

#[test]
fn offline_with_no_saved_copy_says_so() {
    let fetch = MemoryFetch::with_files();
    fetch.offline.set(true);
    let error = search(TEST_SOURCES, true, &fetch, &scratch_cache(), "test", "hd").unwrap_err();
    assert_eq!(code(error), "eq.online.offline");
}

#[test]
fn fetched_file_goes_through_the_existing_autoeq_parser() {
    let fetch = MemoryFetch::with_files();
    let cache = scratch_cache();
    let fetched = fetch_eq(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        "test",
        "https://example.test/hd650.txt",
        "Sennheiser HD 650",
    )
    .unwrap();
    assert_eq!(fetched.text, PARAMETRIC);
    assert_eq!(fetched.preview.format, EqFileFormat::AutoEq);
    assert_eq!(fetched.preview.filter_count, 1);
    let direct =
        nf_headphone::eq_file::import_eq_text(PARAMETRIC, "Sennheiser HD 650.txt").unwrap();
    assert_eq!(fetched.preview.sha256, direct.sha256);
}

#[test]
fn a_file_from_another_site_is_refused() {
    let fetch = MemoryFetch::with_files();
    let error = fetch_eq(
        TEST_SOURCES,
        true,
        &fetch,
        &scratch_cache(),
        "test",
        "https://elsewhere.test/hd650.txt",
        "HD 650",
    )
    .unwrap_err();
    assert_eq!(code(error), "eq.online.bad_url");
    assert_eq!(fetch.calls.get(), 0);
}
