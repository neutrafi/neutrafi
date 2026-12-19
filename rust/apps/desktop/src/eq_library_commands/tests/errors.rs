use super::*;

fn command_error(error: LibraryError) -> (String, String) {
    let converted = CommandError::from(error);
    let value = serde_json::to_value(&converted).expect("serialize");
    (
        value["code"].as_str().expect("code").to_string(),
        value["message"].as_str().expect("message").to_string(),
    )
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nf-eq-errors-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_library_error_keeps_its_command_code_and_message() {
    let json_error = serde_json::from_str::<u32>("not a number").unwrap_err();
    let cases = [
        (
            LibraryError::InvalidId("../x".to_string()),
            "eq_library.invalid_id",
            "invalid EQ id `../x`",
        ),
        (
            LibraryError::NotFound("eq-1".to_string()),
            "eq_library.not_found",
            "EQ `eq-1` not found",
        ),
        (
            LibraryError::Invalid("band 2 is wrong".to_string()),
            "eq_library.invalid",
            "band 2 is wrong",
        ),
        (
            LibraryError::Io(io::Error::new(io::ErrorKind::NotFound, "gone")),
            "io",
            "I/O error: gone",
        ),
    ];
    for (error, code, message) in cases {
        assert_eq!(
            command_error(error),
            (code.to_string(), message.to_string())
        );
    }
    let (code, message) = command_error(LibraryError::Json(json_error));
    assert_eq!(code, "eq_library.corrupt");
    assert!(message.starts_with("EQ library document: "), "{message}");
}

#[test]
fn names_are_trimmed_and_limited_to_120_characters() {
    let long_name = "Ж".repeat(MAX_NAME_CHARS);
    let accepted = [
        ("  Night  ", "Night".to_string()),
        (long_name.as_str(), long_name.clone()),
    ];
    for (input, want) in accepted {
        assert_eq!(valid_name(input).expect(input), want);
    }
    for input in ["", "   ", "\t\n", &"x".repeat(MAX_NAME_CHARS + 1)] {
        let error = valid_name(input).expect_err("refused");
        assert!(
            matches!(&error, LibraryError::Invalid(message) if message == "name must be 1 to 120 characters"),
            "{input:?} gave {error:?}"
        );
    }
}

#[test]
fn new_ids_are_prefixed_by_the_time_and_never_repeat() {
    let first = new_id(1_234);
    let second = new_id(1_234);
    assert!(first.starts_with("eq-1234-"), "{first}");
    assert!(second.starts_with("eq-1234-"), "{second}");
    assert_ne!(first, second);
}

#[test]
fn ids_that_are_not_plain_names_never_reach_the_disk() {
    let temp = TempDir::new("ids");
    let store = EqLibraryStore::new(&temp.0);
    let bad = ["", "../escape", "has space", &"a".repeat(65)];
    for id in bad {
        assert!(
            matches!(store.get(id), Err(LibraryError::InvalidId(_))),
            "get {id:?}"
        );
        assert!(
            matches!(store.rename(id, "Name"), Err(LibraryError::InvalidId(_))),
            "rename {id:?}"
        );
        assert!(
            matches!(store.delete(id), Err(LibraryError::InvalidId(_))),
            "delete {id:?}"
        );
    }
    assert!(matches!(
        store.delete("eq-missing"),
        Err(LibraryError::NotFound(_))
    ));
}

#[test]
fn export_to_a_missing_folder_is_an_io_error_with_the_path_step() {
    let temp = TempDir::new("export");
    let path = temp.0.join("no-such-folder").join("out.csv");
    let error = tauri::async_runtime::block_on(eq_export_file(
        GlobalEq::default(),
        EqExportFormat::Csv,
        path.display().to_string(),
    ))
    .expect_err("refused");
    assert_eq!(error.code, "io");
    assert!(
        error.message.starts_with("could not write the file: "),
        "{}",
        error.message
    );
    assert!(!path.exists());
}
