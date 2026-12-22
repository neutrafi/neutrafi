//! The EQ tab's EQ library, EQ file import preview and export.
//!
//! Saved ("My EQ") and imported EQs live as one JSON document each under
//! `<app data>/eq-library/<id>.json`, written atomically (temporary file, then
//! rename). Imports keep their source format, original file name and the
//! SHA-256 of the imported text. Nothing here touches the live audio path:
//! the editor loads an entry with `eq_load`.

use crate::{config::write_atomic, offload, CommandError};
use nf_eq::GlobalEq;
use nf_headphone::eq_file::{self, EqExportFormat, EqFileFormat, EqImport};
use nf_target::curve_file::CustomCurve;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;

/// Largest EQ file the import sheet reads. Real EQ files are a few kilobytes.
const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqLibraryKind {
    My,
    Imported,
}

/// One saved or imported EQ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqLibraryEntry {
    pub id: String,
    pub name: String,
    pub kind: EqLibraryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_format: Option<EqFileFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub eq: GlobalEq,
}

/// What the UI sends to save: a new entry (no `id`) or a replacement.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqLibraryDraft {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub kind: EqLibraryKind,
    #[serde(default)]
    pub source_format: Option<EqFileFormat>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    pub eq: GlobalEq,
}

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("invalid EQ id `{0}`")]
    InvalidId(String),
    #[error("EQ `{0}` not found")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("EQ library document: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<LibraryError> for CommandError {
    fn from(error: LibraryError) -> Self {
        let code = match &error {
            LibraryError::InvalidId(_) => "eq_library.invalid_id",
            LibraryError::NotFound(_) => "eq_library.not_found",
            LibraryError::Invalid(_) => "eq_library.invalid",
            LibraryError::Io(_) => "io",
            LibraryError::Json(_) => "eq_library.corrupt",
        };
        CommandError::new(code, error.to_string())
    }
}

/// EQ library documents rooted at one directory.
#[derive(Debug, Clone)]
pub struct EqLibraryStore {
    root: PathBuf,
}

impl EqLibraryStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Every readable entry, sorted by name. A corrupt document is skipped
    /// (and reported to stderr) so one bad file cannot hide the rest.
    pub fn list(&self) -> Result<Vec<EqLibraryEntry>, LibraryError> {
        fs::create_dir_all(&self.root)?;
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.root)? {
            let path = item?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            match read_entry(&path) {
                Ok(entry) => entries.push(entry),
                Err(error) => tracing::warn!("skipping unreadable EQ {}: {error}", path.display()),
            }
        }
        entries.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(entries)
    }

    pub fn get(&self, id: &str) -> Result<EqLibraryEntry, LibraryError> {
        let path = self.path(id)?;
        if !path.exists() {
            return Err(LibraryError::NotFound(id.to_string()));
        }
        read_entry(&path)
    }

    /// Validate and write a draft. A draft with an `id` replaces that entry and
    /// keeps its creation time; without one a new entry is created.
    pub fn save(&self, draft: EqLibraryDraft) -> Result<EqLibraryEntry, LibraryError> {
        let name = valid_name(&draft.name)?;
        draft
            .eq
            .validate()
            .map_err(|error| LibraryError::Invalid(error.to_string()))?;
        if let Some(sha) = &draft.sha256 {
            if sha.len() != 64
                || !sha
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            {
                return Err(LibraryError::Invalid(
                    "sha256 must be 64 lowercase hex characters".to_string(),
                ));
            }
        }
        // Keep only the file name; a full path never reaches the library.
        let file_name = draft.file_name.as_deref().and_then(|name| {
            Path::new(name)
                .file_name()
                .and_then(|base| base.to_str())
                .map(str::to_string)
        });
        let now = now_ms();
        let (id, created_at_ms) = match draft.id {
            Some(id) => {
                let created = match self.get(&id) {
                    Ok(existing) => existing.created_at_ms,
                    Err(LibraryError::NotFound(_)) => now,
                    Err(error) => return Err(error),
                };
                (id, created)
            }
            None => (new_id(now), now),
        };
        let entry = EqLibraryEntry {
            id,
            name,
            kind: draft.kind,
            source_format: draft.source_format,
            file_name,
            sha256: draft.sha256,
            created_at_ms,
            updated_at_ms: now,
            eq: draft.eq,
        };
        self.write(&entry)?;
        Ok(entry)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<EqLibraryEntry, LibraryError> {
        let mut entry = self.get(id)?;
        entry.name = valid_name(name)?;
        entry.updated_at_ms = now_ms();
        self.write(&entry)?;
        Ok(entry)
    }

    pub fn delete(&self, id: &str) -> Result<(), LibraryError> {
        let path = self.path(id)?;
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(LibraryError::NotFound(id.to_string()))
            }
            Err(error) => Err(error.into()),
        }
    }

    fn write(&self, entry: &EqLibraryEntry) -> Result<(), LibraryError> {
        fs::create_dir_all(&self.root)?;
        let path = self.path(&entry.id)?;
        let text = serde_json::to_string_pretty(entry)?;
        write_atomic(&path, &format!("{text}\n"))?;
        Ok(())
    }

    fn path(&self, id: &str) -> Result<PathBuf, LibraryError> {
        let valid = !id.is_empty()
            && id.len() <= 64
            && id.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            });
        if !valid {
            return Err(LibraryError::InvalidId(id.to_string()));
        }
        Ok(self.root.join(format!("{id}.json")))
    }
}

fn read_entry(path: &Path) -> Result<EqLibraryEntry, LibraryError> {
    let entry: EqLibraryEntry = serde_json::from_str(&fs::read_to_string(path)?)?;
    entry
        .eq
        .validate()
        .map_err(|error| LibraryError::Invalid(error.to_string()))?;
    Ok(entry)
}

fn valid_name(name: &str) -> Result<String, LibraryError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(LibraryError::Invalid(format!(
            "name must be 1 to {MAX_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_string())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn new_id(now: u64) -> String {
    // Two saves in the same millisecond still get distinct ids.
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!("eq-{now}-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

#[tauri::command]
pub async fn eq_library_list(
    store: State<'_, EqLibraryStore>,
) -> Result<Vec<EqLibraryEntry>, CommandError> {
    let store = store.inner().clone();
    offload(move || store.list()).await
}

#[tauri::command]
pub async fn eq_library_save(
    entry: EqLibraryDraft,
    store: State<'_, EqLibraryStore>,
) -> Result<EqLibraryEntry, CommandError> {
    let store = store.inner().clone();
    offload(move || store.save(entry)).await
}

#[tauri::command]
pub async fn eq_library_rename(
    id: String,
    name: String,
    store: State<'_, EqLibraryStore>,
) -> Result<EqLibraryEntry, CommandError> {
    let store = store.inner().clone();
    offload(move || store.rename(&id, &name)).await
}

#[tauri::command]
pub async fn eq_library_delete(
    id: String,
    store: State<'_, EqLibraryStore>,
) -> Result<(), CommandError> {
    let store = store.inner().clone();
    offload(move || store.delete(&id)).await
}

/// Detect and parse an EQ file for the import sheet. Changes nothing.
#[tauri::command]
pub async fn eq_import_preview(
    text: String,
    file_name: Option<String>,
) -> Result<EqImport, CommandError> {
    if text.len() > MAX_IMPORT_BYTES {
        return Err(CommandError::new(
            "eq.import.too_large",
            "this file is too large to be an EQ file (over 2 MB)",
        ));
    }
    let source = file_name.unwrap_or_else(|| "Pasted text".to_string());
    offload(move || eq_file::import_eq_text(&text, &source)).await
}

#[tauri::command]
pub fn eq_export(eq: GlobalEq, format: EqExportFormat) -> Result<String, CommandError> {
    eq_file::export_eq(&eq, format)
        .map_err(|error| CommandError::new("eq.export", error.to_string()))
}

/// Write an export to the path the user picked in the native Save panel.
#[tauri::command]
pub async fn eq_export_file(
    eq: GlobalEq,
    format: EqExportFormat,
    path: String,
) -> Result<(), CommandError> {
    write_export(path, eq_export(eq, format)?).await
}

/// Write a custom target as a REW house curve to the path the user picked.
#[tauri::command]
pub async fn target_export_file(curve: CustomCurve, path: String) -> Result<(), CommandError> {
    curve
        .validate()
        .map_err(|error| CommandError::new("target.export", error.to_string()))?;
    write_export(path, curve.to_rew_text()).await
}

async fn write_export(path: String, text: String) -> Result<(), CommandError> {
    offload(move || {
        fs::write(&path, text)
            .map_err(|error| CommandError::new("io", format!("could not write the file: {error}")))
    })
    .await
}

#[cfg(test)]
#[path = "eq_library_commands/tests/errors.rs"]
mod errors;

#[cfg(test)]
mod tests {
    use super::*;
    use nf_eq::{Channel, FilterKind, ParametricBand};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "nf-eq-library-{}-{}-{}",
                std::process::id(),
                now_ms(),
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

    fn eq_with_peak(gain: f32) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.parametric.bands.push(ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: gain,
            q: 1.0,
            channel: Channel::Both,
        });
        eq
    }

    fn draft(name: &str, kind: EqLibraryKind) -> EqLibraryDraft {
        EqLibraryDraft {
            id: None,
            name: name.to_string(),
            kind,
            source_format: None,
            file_name: None,
            sha256: None,
            eq: eq_with_peak(2.0),
        }
    }

    #[test]
    fn saves_lists_renames_and_deletes_entries() {
        let temp = TempDir::new();
        let store = EqLibraryStore::new(temp.0.join("eq-library"));
        assert!(store.list().expect("empty").is_empty());

        let mine = store
            .save(draft("Vocal clarity", EqLibraryKind::My))
            .expect("save");
        let imported = store
            .save(EqLibraryDraft {
                source_format: Some(EqFileFormat::Rew),
                file_name: Some("/Users/someone/Desktop/Room fix.txt".to_string()),
                sha256: Some("a".repeat(64)),
                ..draft("Room fix", EqLibraryKind::Imported)
            })
            .expect("save imported");
        assert_eq!(imported.file_name.as_deref(), Some("Room fix.txt"));
        assert!(!temp
            .0
            .join("eq-library")
            .join(format!("{}.json.tmp", mine.id))
            .exists());

        let names: Vec<String> = store
            .list()
            .expect("list")
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, vec!["Room fix", "Vocal clarity"]);

        let renamed = store.rename(&mine.id, "  Late night ").expect("rename");
        assert_eq!(renamed.name, "Late night");
        assert_eq!(renamed.created_at_ms, mine.created_at_ms);

        let updated = store
            .save(EqLibraryDraft {
                id: Some(mine.id.clone()),
                eq: eq_with_peak(-4.0),
                ..draft("Late night", EqLibraryKind::My)
            })
            .expect("update");
        assert_eq!(updated.created_at_ms, mine.created_at_ms);
        assert_eq!(store.get(&mine.id).expect("get").eq, eq_with_peak(-4.0));

        store.delete(&mine.id).expect("delete");
        assert!(matches!(
            store.get(&mine.id),
            Err(LibraryError::NotFound(_))
        ));
        assert!(matches!(
            store.delete(&mine.id),
            Err(LibraryError::NotFound(_))
        ));
        assert_eq!(store.list().expect("list").len(), 1);
    }

    #[test]
    fn rejects_bad_ids_names_hashes_and_eqs() {
        let temp = TempDir::new();
        let store = EqLibraryStore::new(temp.0.clone());
        for id in ["", "..", "../escape", "a/b", "with space"] {
            assert!(
                matches!(store.get(id), Err(LibraryError::InvalidId(_))),
                "{id}"
            );
        }
        assert!(store.save(draft("   ", EqLibraryKind::My)).is_err());
        assert!(store
            .save(EqLibraryDraft {
                sha256: Some("not-a-hash".to_string()),
                ..draft("x", EqLibraryKind::Imported)
            })
            .is_err());
        assert!(store
            .save(EqLibraryDraft {
                eq: eq_with_peak(40.0),
                ..draft("x", EqLibraryKind::My)
            })
            .is_err());
        assert!(store.list().expect("list").is_empty());
    }

    #[test]
    fn corrupt_documents_are_skipped_not_fatal() {
        let temp = TempDir::new();
        let store = EqLibraryStore::new(temp.0.clone());
        store.save(draft("Good", EqLibraryKind::My)).expect("save");
        fs::write(temp.0.join("broken.json"), "{ not json").expect("write");
        let entries = store.list().expect("list");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Good");
    }

    #[test]
    fn export_command_writes_the_requested_format() {
        let temp = TempDir::new();
        let path = temp.0.join("out.csv");
        let text = eq_export(eq_with_peak(3.0), EqExportFormat::Csv).expect("csv");
        assert!(text.starts_with("frequency,gain\n"));
        tauri::async_runtime::block_on(eq_export_file(
            eq_with_peak(3.0),
            EqExportFormat::Csv,
            path.display().to_string(),
        ))
        .expect("write");
        assert_eq!(fs::read_to_string(path).expect("read"), text);
    }

    #[test]
    fn a_target_export_writes_a_house_curve_that_imports_again() {
        use nf_target::curve_file::{parse_curve_text, CurvePoint};
        let temp = TempDir::new();
        let path = temp.0.join("room.txt");
        let curve = CustomCurve::new(vec![
            CurvePoint { hz: 20.0, db: 6.0 },
            CurvePoint {
                hz: 1_000.0,
                db: 0.0,
            },
        ])
        .expect("curve");
        tauri::async_runtime::block_on(target_export_file(
            curve.clone(),
            path.display().to_string(),
        ))
        .expect("write");
        let text = fs::read_to_string(path).expect("read");
        assert_eq!(parse_curve_text(&text).expect("import"), curve);
    }

    #[test]
    fn import_preview_refuses_oversized_text() {
        let error = tauri::async_runtime::block_on(eq_import_preview(
            "#".repeat(MAX_IMPORT_BYTES + 1),
            None,
        ))
        .unwrap_err();
        assert_eq!(error.code, "eq.import.too_large");
    }
}
