//! On-disk profile storage for the desktop shell.
//!
//! Profiles live as individual JSON documents under `<app data>/profiles/`:
//!
//! ```text
//! profiles/
//!   flat.json
//!   active.json        # { "id": "flat" }
//! ```
//!
//! The store is deliberately small and synchronous. Tauri commands run these
//! methods on a blocking worker so filesystem I/O never blocks the UI thread.
//! All documents are validated by [`nf_profile::Profile::load`] /
//! [`nf_profile::Profile::save`] before they reach the UI.

use crate::config::write_atomic;
use nf_profile::{
    Correction, LatencyMode, OutputBinding, Profile, ProfileEq, ProfileError, Safety, TargetRef,
    PROFILE_KIND, SCHEMA_VERSION,
};
use nf_target::TargetPreset;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// File name of the active-profile pointer inside the profiles directory.
pub const ACTIVE_FILE: &str = "active.json";
/// The profile without a correction. An output with none uses it.
pub const FLAT_ID: &str = "flat";
/// Largest file a profile import reads. Real documents are a few KiB.
const MAX_IMPORT_BYTES: u64 = 1024 * 1024;

/// Error returned by the storage layer.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("invalid profile id `{0}`")]
    InvalidId(String),
    #[error("Neutrafi keeps the profile id `{0}` for itself. Give the profile another id.")]
    ReservedId(String),
    #[error("profile `{0}` not found")]
    NotFound(String),
    #[error(transparent)]
    Profile(#[from] ProfileError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("active profile pointer: {0}")]
    Json(#[from] serde_json::Error),
    #[error("a profile with id `{0}` already exists")]
    Exists(String),
    #[error("Flat is what an output without a correction uses, so it cannot be deleted.")]
    InUse,
    /// A profile file that cannot be imported, with a message for the user.
    #[error("{0}")]
    Import(String),
}

/// Lightweight profile row used by the profile chip and list views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSummary {
    pub id: String,
    pub name: String,
    /// `room`, `headphone`, or `flat`.
    pub kind: String,
    pub meta: String,
}

/// A list plus the current active id. The active id is `None` when the pointer
/// is missing, unreadable, or points at a document that no longer exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileList {
    pub profiles: Vec<ProfileSummary>,
    pub active_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ActivePointer {
    id: String,
}

/// Unreadable files already logged, with the version logged: modified time,
/// length and error text.
type WarnedFiles = HashMap<PathBuf, (Option<SystemTime>, u64, String)>;

/// Profile documents rooted at one directory.
#[derive(Debug, Clone)]
pub struct ProfileStore {
    root: PathBuf,
    /// Shared by clones so each unreadable file is logged once across them.
    warned: Arc<Mutex<WarnedFiles>>,
}

impl ProfileStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            warned: Arc::default(),
        }
    }

    #[cfg(test)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Create the directory, the Flat profile and an active pointer where one
    /// is missing. Existing files are never overwritten.
    pub fn ensure_seeded(&self) -> Result<(), StoreError> {
        self.ensure_root()?;
        self.ensure_flat()?;
        if self.list()?.active_id.is_none() {
            self.set_active(FLAT_ID)?;
        }
        Ok(())
    }

    /// Every valid profile document, sorted by display name. Corrupt documents
    /// are skipped so one bad file cannot brick the UI. Each one is logged once
    /// per file version: again only when its modified time, length or error changes.
    pub fn list(&self) -> Result<ProfileList, StoreError> {
        self.ensure_root()?;
        let mut profiles = Vec::new();
        let mut unreadable = HashSet::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            if path.file_name().and_then(|value| value.to_str()) == Some(ACTIVE_FILE) {
                continue;
            }
            match Profile::load(&path) {
                Ok(profile) => profiles.push(summarize(&profile)),
                Err(error) => {
                    let (modified, len) = entry
                        .metadata()
                        .map(|meta| (meta.modified().ok(), meta.len()))
                        .unwrap_or((None, 0));
                    if self.should_warn(&path, modified, len, &error.to_string()) {
                        tracing::warn!("skipping unreadable profile {}: {error}", path.display());
                    }
                    unreadable.insert(path);
                }
            }
        }
        // Forget files that now load or have gone, so a new problem is logged again.
        if let Ok(mut warned) = self.warned.lock() {
            warned.retain(|path, _| unreadable.contains(path));
        }
        profiles.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        let active_id = self
            .active_id()?
            .filter(|id| profiles.iter().any(|profile| &profile.id == id));
        Ok(ProfileList {
            profiles,
            active_id,
        })
    }

    pub fn get(&self, id: &str) -> Result<Profile, StoreError> {
        let path = self.profile_path(id)?;
        if !path.exists() {
            return Err(StoreError::NotFound(id.to_string()));
        }
        Profile::load(path).map_err(StoreError::from)
    }

    /// Validate and persist a document, replacing a file with the same id.
    pub fn save(&self, profile: &Profile) -> Result<Profile, StoreError> {
        self.ensure_root()?;
        let path = self.profile_path(&profile.id)?;
        write_atomic(&path, &document_text(profile)?)?;
        Ok(profile.clone())
    }

    /// Save a new document. Fails with [`StoreError::Exists`] rather than
    /// replace a profile stored under the same file name.
    pub fn create(&self, profile: &Profile) -> Result<Profile, StoreError> {
        self.ensure_root()?;
        let path = self.profile_path(&profile.id)?;
        let text = document_text(profile)?;
        // The empty file only holds the name; the document then replaces it.
        match fs::File::create_new(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(StoreError::Exists(profile.id.clone()));
            }
            opened => drop(opened?),
        }
        if let Err(error) = write_atomic(&path, &text) {
            let _ = fs::remove_file(&path);
            return Err(error.into());
        }
        Ok(profile.clone())
    }

    /// Write a stored profile to a file outside the store.
    pub fn export(&self, id: &str, path: &Path) -> Result<(), StoreError> {
        self.get(id)?.save(path)?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        if id == FLAT_ID {
            return Err(StoreError::InUse);
        }
        let path = self.profile_path(id)?;
        if !path.exists() {
            return Err(StoreError::NotFound(id.to_string()));
        }
        fs::remove_file(path)?;
        Ok(())
    }

    /// Tell the plug-in, through `active.json`, which profile the output that
    /// plays uses: the one that holds its correction, or Flat with `None`.
    /// The outputs keep their corrections in `sound.json`; this is a copy.
    pub fn publish_active(&self, id: Option<&str>) -> Result<(), StoreError> {
        if id.is_none() {
            self.ensure_root()?;
            self.ensure_flat()?;
        }
        self.set_active(id.unwrap_or(FLAT_ID))
    }

    /// Raw pointer contents. A missing or malformed pointer counts as none.
    pub fn active_id(&self) -> Result<Option<String>, StoreError> {
        match fs::read_to_string(self.root.join(ACTIVE_FILE)) {
            Ok(text) => Ok(serde_json::from_str::<ActivePointer>(&text)
                .ok()
                .map(|pointer| pointer.id)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::Io(error)),
        }
    }

    fn set_active(&self, id: &str) -> Result<(), StoreError> {
        validate_id(id)?;
        if self.active_id().ok().flatten().as_deref() == Some(id) {
            return Ok(());
        }
        self.ensure_root()?;
        let text = serde_json::to_string_pretty(&ActivePointer { id: id.to_string() })?;
        write_atomic(&self.root.join(ACTIVE_FILE), &format!("{text}\n"))?;
        Ok(())
    }

    /// Flat stands for "no correction", so there is always one.
    fn ensure_flat(&self) -> Result<(), StoreError> {
        if !self.profile_path(FLAT_ID)?.exists() {
            self.save(&seed_profile(FLAT_ID, "Flat", TargetPreset::Flat))?;
        }
        Ok(())
    }

    /// True when an unreadable file's current version has not been logged yet.
    /// A poisoned lock logs every time rather than panic.
    fn should_warn(
        &self,
        path: &Path,
        modified: Option<SystemTime>,
        len: u64,
        error: &str,
    ) -> bool {
        let Ok(mut warned) = self.warned.lock() else {
            return true;
        };
        let version = (modified, len, error.to_string());
        if warned.get(path) == Some(&version) {
            return false;
        }
        warned.insert(path.to_path_buf(), version);
        true
    }

    fn ensure_root(&self) -> Result<(), StoreError> {
        fs::create_dir_all(&self.root)?;
        Ok(())
    }

    fn profile_path(&self, id: &str) -> Result<PathBuf, StoreError> {
        validate_id(id)?;
        Ok(self.root.join(format!("{id}.json")))
    }
}

/// Read and validate a profile file from outside the store, such as one
/// exported on another Mac. Writes nothing. Every failure is a
/// [`StoreError::Import`] with a message for the user.
pub fn read_import(path: &Path) -> Result<Profile, StoreError> {
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_IMPORT_BYTES + 1).read_to_string(&mut text))
        .map_err(|error| StoreError::Import(format!("Could not read the file: {error}.")))?;
    if text.len() as u64 > MAX_IMPORT_BYTES {
        return Err(StoreError::Import(
            "This file is too large to be a Neutrafi profile.".to_string(),
        ));
    }
    Profile::from_json(&text).map_err(|error| {
        StoreError::Import(match error {
            ProfileError::UnsupportedSchemaVersion { found, supported } => format!(
                "This profile was saved by a newer version of Neutrafi (profile format \
                 {found}; this version reads format {supported}). Update Neutrafi, then \
                 import it again."
            ),
            ProfileError::NoMigrationPath(found) => format!(
                "This profile uses format {found}, which this version of Neutrafi cannot read."
            ),
            other => format!("This file is not a valid Neutrafi profile: {other}."),
        })
    })
}

fn document_text(profile: &Profile) -> Result<String, ProfileError> {
    Ok(format!("{}\n", profile.to_json_pretty()?))
}

pub(crate) fn validate_id(id: &str) -> Result<(), StoreError> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        });
    if !valid {
        return Err(StoreError::InvalidId(id.to_string()));
    }
    // Its document would be `ACTIVE_FILE`. macOS and Windows ignore the case.
    if id.eq_ignore_ascii_case("active") {
        return Err(StoreError::ReservedId(id.to_string()));
    }
    Ok(())
}

fn summarize(profile: &Profile) -> ProfileSummary {
    let (kind, meta) = match &profile.correction {
        Correction::Headphone(_) => ("headphone", "Headphone · import only"),
        Correction::Room(_) => ("room", "Speaker & room"),
        Correction::None => ("flat", "No correction"),
    };
    ProfileSummary {
        id: profile.id.clone(),
        name: profile.name.clone(),
        kind: kind.to_string(),
        meta: meta.to_string(),
    }
}

fn seed_profile(id: &str, name: &str, preset: TargetPreset) -> Profile {
    Profile {
        schema_version: SCHEMA_VERSION,
        kind: PROFILE_KIND.to_string(),
        id: id.to_string(),
        name: name.to_string(),
        output: OutputBinding::portable(48_000),
        correction: Correction::None,
        eq: ProfileEq {
            target: TargetRef::with_params(preset, preset.params()),
        },
        safety: Safety::default(),
        latency_mode: LatencyMode::ZeroLatency,
        provenance: Vec::new(),
        extra: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            // Parallel tests can observe the same clock reading; the counter
            // keeps each directory unique.
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nf-desktop-profile-store-{}-{unique}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn temp_store() -> (TempDir, ProfileStore) {
        let temp = TempDir::new();
        let store = ProfileStore::new(temp.path.join("profiles"));
        (temp, store)
    }

    #[test]
    fn seeds_only_flat_active_and_keeps_existing_studio_room() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");

        let list = store.list().expect("list");
        let ids: Vec<&str> = list
            .profiles
            .iter()
            .map(|profile| profile.id.as_str())
            .collect();
        assert_eq!(ids, vec!["flat"]);
        assert_eq!(list.active_id.as_deref(), Some("flat"));
        assert!(store.root().join("flat.json").exists());
        assert!(!store.root().join("studio-room.json").exists());
        assert!(store.root().join(ACTIVE_FILE).exists());

        let flat = store.get("flat").expect("flat");
        assert_eq!(flat.eq.target.preset, TargetPreset::Flat);

        // Seeding twice is a no-op, not a duplicate.
        store.ensure_seeded().expect("seed again");
        assert_eq!(store.list().expect("list").profiles.len(), 1);

        // An existing install keeps an unchanged Studio room.
        let studio = seed_profile("studio-room", "Studio room", TargetPreset::Preference);
        store.save(&studio).expect("existing studio room");
        store.ensure_seeded().expect("reseed existing install");
        assert_eq!(
            store.get("studio-room").expect("studio kept").name,
            "Studio room"
        );
        assert_eq!(store.list().expect("list").profiles.len(), 2);
    }

    #[test]
    fn saves_gets_lists_and_deletes_a_profile() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");

        let mut profile = store.get("flat").expect("flat");
        profile.id = "my-room".to_string();
        profile.name = "My treated room".to_string();
        profile.eq.target =
            TargetRef::with_params(TargetPreset::GentleTilt, TargetPreset::GentleTilt.params());
        store.save(&profile).expect("save");

        let saved = store.get("my-room").expect("get saved");
        assert_eq!(saved.name, "My treated room");
        assert!(store
            .list()
            .expect("list")
            .profiles
            .iter()
            .any(|row| row.id == "my-room"));

        store.publish_active(Some("my-room")).expect("activate");
        assert_eq!(
            store.list().expect("list").active_id.as_deref(),
            Some("my-room")
        );
        assert_eq!(
            store.active_id().expect("pointer").as_deref(),
            Some("my-room")
        );

        store.delete("my-room").expect("delete");
        assert!(matches!(store.get("my-room"), Err(StoreError::NotFound(_))));
        assert_eq!(store.list().expect("list").active_id, None);
        store.publish_active(None).expect("no correction");
        assert_eq!(
            store.list().expect("list").active_id.as_deref(),
            Some("flat")
        );
    }

    #[test]
    fn rejects_ids_that_could_escape_the_profiles_directory() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");

        for id in ["", "..", "../escape", "a/b", "a\\b", "with space"] {
            assert!(
                matches!(store.get(id), Err(StoreError::InvalidId(_))),
                "expected `{id}` to be rejected"
            );
        }

        let mut profile = store.get("flat").expect("flat");
        profile.id = "../flat".to_string();
        assert!(matches!(
            store.save(&profile),
            Err(StoreError::InvalidId(_))
        ));
    }

    #[test]
    fn missing_or_corrupt_active_pointer_is_treated_as_none() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        assert_eq!(store.active_id().expect("pointer").as_deref(), Some("flat"));

        fs::write(store.root().join(ACTIVE_FILE), "not json").expect("write pointer");
        assert!(store.active_id().expect("corrupt pointer").is_none());

        fs::remove_file(store.root().join(ACTIVE_FILE)).expect("remove pointer");
        assert!(store.active_id().expect("missing pointer").is_none());
    }

    #[test]
    fn flat_cannot_be_deleted_and_comes_back_when_its_file_is_gone() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        assert!(matches!(store.delete("flat"), Err(StoreError::InUse)));

        fs::remove_file(store.root().join("flat.json")).expect("remove outside the app");
        store.publish_active(None).expect("no correction");
        assert_eq!(store.get("flat").expect("flat again").name, "Flat");
        assert_eq!(store.active_id().expect("pointer").as_deref(), Some("flat"));
    }

    #[test]
    fn export_and_import_round_trip_a_profile() {
        let (temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        let path = temp.path.join("Flat.json");
        store.export("flat", &path).expect("export");
        let imported = read_import(&path).expect("import");
        assert_eq!(imported, store.get("flat").expect("flat"));
        assert!(matches!(
            store.export("missing", &path),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn import_rejects_newer_unknown_and_invalid_documents() {
        let (temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        let path = temp.path.join("export.json");
        store.export("flat", &path).expect("export");
        let valid: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
        let message = |text: &[u8]| {
            fs::write(&path, text).expect("write");
            match read_import(&path) {
                Err(StoreError::Import(message)) => message,
                other => panic!("expected an import error, got {other:?}"),
            }
        };
        let with = |field: &str, value: serde_json::Value| {
            let mut document = valid.clone();
            document[field] = value;
            document.to_string().into_bytes()
        };

        assert!(message(&with("schemaVersion", json!(2))).contains("newer version of Neutrafi"));
        assert!(message(&with("schemaVersion", json!(0))).contains("format 0"));
        for invalid in [
            with("kind", json!("something.else")),
            with("name", json!(" ")),
            with("schemaVersion", json!("one")),
            b"not json".to_vec(),
        ] {
            assert!(message(&invalid).starts_with("This file is not a valid Neutrafi profile"));
        }
        let too_large = vec![b' '; MAX_IMPORT_BYTES as usize + 1];
        assert!(message(&too_large).contains("too large"));
        assert!(matches!(
            read_import(&temp.path.join("missing.json")),
            Err(StoreError::Import(message)) if message.starts_with("Could not read the file")
        ));
        // Nothing was written to the store.
        assert_eq!(store.list().expect("list").profiles.len(), 1);
    }

    #[test]
    fn unreadable_profile_is_warned_once_per_file_version() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        let path = store.root().join("bad.json");
        fs::write(&path, "not json").expect("write bad profile");

        store.list().expect("first scan");
        store.list().expect("second scan");
        let (modified, len, error) = store
            .warned
            .lock()
            .expect("lock")
            .get(&path)
            .cloned()
            .expect("first scan remembers the file");
        // The same version is not warned again.
        assert!(!store.should_warn(&path, modified, len, &error));

        // A changed length or error text is a new version and warns again.
        fs::write(&path, "still not json, and longer").expect("rewrite bad profile");
        let meta = fs::metadata(&path).expect("metadata");
        assert!(store.should_warn(&path, meta.modified().ok(), meta.len(), &error));
        assert!(store.should_warn(&path, modified, len, "another error"));

        // Once the file loads, it is forgotten; a later break is reported again.
        store
            .save(&seed_profile("bad", "Bad", TargetPreset::Flat))
            .expect("make the file valid");
        store.list().expect("scan valid file");
        assert!(!store.warned.lock().expect("lock").contains_key(&path));
        fs::write(&path, "not json").expect("break it again");
        store.list().expect("scan broken again");
        assert!(store.warned.lock().expect("lock").contains_key(&path));
    }

    #[test]
    fn a_save_replaces_the_file_in_one_step() {
        let (temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        let mut profile = store.get("flat").expect("flat");
        profile.name = "Renamed".to_string();
        // A second name for each stored file. Writing into the file changes
        // what it shows, and a crash in the middle would leave half of it.
        let files = ["flat.json", ACTIVE_FILE];
        let before = files.map(|name| {
            let kept = temp.path.join(name);
            fs::hard_link(store.root().join(name), &kept).expect("link");
            (fs::read_to_string(&kept).expect("read"), kept)
        });

        store.save(&profile).expect("save");
        profile.id = "second".to_string();
        store.create(&profile).expect("create");
        store.publish_active(Some("second")).expect("activate");

        for (text, kept) in before {
            assert_eq!(fs::read_to_string(&kept).expect("read"), text, "{kept:?}");
        }
        assert_eq!(store.get("flat").expect("saved").name, "Renamed");
        assert_eq!(
            store.active_id().expect("pointer").as_deref(),
            Some("second")
        );
        assert_eq!(fs::read_dir(store.root()).expect("list").count(), 3);
    }

    #[test]
    fn a_profile_cannot_have_the_id_of_the_active_pointer() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        let mut profile = store.get("flat").expect("flat");
        for id in ["active", "Active"] {
            profile.id = id.to_string();
            for refused in [store.create(&profile), store.save(&profile)] {
                assert!(
                    matches!(refused, Err(StoreError::ReservedId(_))),
                    "{refused:?}"
                );
            }
        }
        assert_eq!(store.active_id().expect("pointer").as_deref(), Some("flat"));
    }

    #[test]
    fn create_never_replaces_an_existing_profile() {
        let (_temp, store) = temp_store();
        store.ensure_seeded().expect("seed");
        let mut copy = store.get("flat").expect("flat");
        copy.name = "Imported".to_string();
        assert!(matches!(
            store.create(&copy),
            Err(StoreError::Exists(id)) if id == "flat"
        ));
        assert_eq!(store.get("flat").expect("kept").name, "Flat");

        copy.id = "flat-2".to_string();
        store.create(&copy).expect("create under a free id");
        assert_eq!(store.get("flat-2").expect("created").name, "Imported");

        copy.id = "../escape".to_string();
        assert!(matches!(store.create(&copy), Err(StoreError::InvalidId(_))));
    }
}
