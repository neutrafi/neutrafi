//! In-memory machine for tests. It never touches the real registry, services or
//! ProgramData. `fail_on` makes the nth call of one operation fail, so rollback
//! can be tested at every step.

use crate::error::{EffectError, Result};
use crate::host::{Audio, DeviceState, Files, FolderKind, Output, Registry};
use crate::value::RegValue;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// SDDL a key gets when the fake creates it.
pub const DEFAULT_SDDL: &str = "O:BAG:SYD:PAI(A;CI;KA;;;BA)(A;CI;KR;;;BU)";

/// SDDL of an output's own key, as Windows 11 has it: administrators set values there, but
/// create no key.
pub const OUTPUT_SDDL: &str = "O:SYG:SYD:AI(A;CIID;CCDCSWRPRC;;;BA)(A;CIID;KA;;;SY)";

/// Every key with its values (sorted by name) and SDDL.
pub type Snapshot = BTreeMap<String, (Vec<RegValue>, String)>;

/// How an access entry for BUILTIN\Users ends in SDDL.
const USERS_ACE: &str = ";;;BU)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeKey {
    /// Values by lower-case name, as the registry compares names without regard to case.
    values: BTreeMap<String, RegValue>,
    sddl: String,
}

#[derive(Debug, Default)]
pub struct FakeHost {
    /// False models a caller without administrator rights: it reads only what
    /// the folder access leaves open to Users.
    pub elevated: bool,
    pub outputs: Vec<Output>,
    keys: BTreeMap<String, FakeKey>,
    files: BTreeMap<PathBuf, String>,
    dirs: BTreeSet<PathBuf>,
    /// SDDL set with `protect_folder`.
    pub folder_access: BTreeMap<PathBuf, String>,
    /// Folders that are not `Trusted`: what another local user put at a path.
    pub planted: BTreeMap<PathBuf, FolderKind>,
    pub services_running: bool,
    /// Service calls in order: `stop` and `start`.
    pub service_events: Vec<&'static str>,
    /// Every key when the services last started: what the audio engine loaded.
    pub loaded: Option<Snapshot>,
    /// What a driver puts in a key at the moment it is created.
    pub on_create_key: Option<RegValue>,
    /// Ownership takes per key, lower case.
    pub ownership_takes: BTreeMap<String, u32>,
    fail_on: Option<(String, usize)>,
    fail_from: Option<(String, usize)>,
    calls: BTreeMap<String, usize>,
}

impl FakeHost {
    /// An elevated machine with running audio services and no outputs.
    pub fn new() -> Self {
        Self {
            elevated: true,
            services_running: true,
            ..Self::default()
        }
    }

    /// Adds an output with an FxProperties key holding `values`. `None` makes the key absent.
    pub fn add_output(
        &mut self,
        id: &str,
        name: &str,
        state: DeviceState,
        values: Option<Vec<RegValue>>,
    ) {
        self.outputs.push(Output {
            id: id.to_string(),
            name: name.to_string(),
            state,
        });
        let key = fx_key_of(id);
        if let Some((output, _)) = key.rsplit_once('\\') {
            self.put_key(output, Vec::new(), OUTPUT_SDDL);
        }
        if let Some(values) = values {
            self.put_key(&key, values, DEFAULT_SDDL);
        }
    }

    /// Adds a key with the given values and SDDL, as the machine already has it.
    pub fn put_key(&mut self, key: &str, values: Vec<RegValue>, sddl: &str) {
        let values = values
            .into_iter()
            .map(|value| (value.name.to_ascii_lowercase(), value))
            .collect();
        self.keys.insert(
            key.to_ascii_lowercase(),
            FakeKey {
                values,
                sddl: sddl.to_string(),
            },
        );
    }

    /// Equal snapshots mean equal machines.
    pub fn snapshot(&self) -> Snapshot {
        self.keys
            .iter()
            .map(|(key, data)| (key.clone(), (sorted(&data.values), data.sddl.clone())))
            .collect()
    }

    /// Starts call counting again, so `fail_on` counts from now on.
    pub fn reset_call_counts(&mut self) {
        self.calls.clear();
    }

    /// Makes the nth call of `op` fail with an injected error. `op` is the method name.
    pub fn fail_on(&mut self, op: &str, nth: usize) {
        self.fail_on = Some((op.to_string(), nth));
    }

    /// Makes every call of `op` from the nth on fail, including undo calls.
    pub fn fail_from(&mut self, op: &str, nth: usize) {
        self.fail_from = Some((op.to_string(), nth));
    }

    pub fn file_text(&self, path: &Path) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    pub fn put_file(&mut self, path: &Path, text: &str) {
        self.files.insert(path.to_path_buf(), text.to_string());
    }

    pub fn add_dir(&mut self, path: &Path) {
        self.dirs.insert(path.to_path_buf());
    }

    pub fn has_dir(&self, path: &Path) -> bool {
        self.dirs.contains(path)
    }

    fn check(&mut self, op: &str) -> Result<()> {
        let count = self.calls.entry(op.to_string()).or_insert(0);
        *count += 1;
        let count = *count;
        let hit = |rule: &Option<(String, usize)>, from: bool| {
            rule.as_ref().is_some_and(|(failing, nth)| {
                failing == op && if from { count >= *nth } else { count == *nth }
            })
        };
        if hit(&self.fail_on, false) || hit(&self.fail_from, true) {
            return Err(EffectError::File {
                op: "injected",
                path: PathBuf::from(op),
                message: format!("call {count} of {op} was set to fail"),
            });
        }
        Ok(())
    }

    /// Refuses a file that the access of its folder keeps from a caller
    /// without administrator rights. An elevated caller reads everything.
    fn check_read_access(&self, path: &Path, op: &'static str) -> Result<()> {
        if self.elevated || self.users_may_read(path) {
            return Ok(());
        }
        Err(EffectError::File {
            op,
            path: path.to_path_buf(),
            message: "Access is denied. (os error 5)".to_string(),
        })
    }

    /// The nearest folder with its own access decides: none of them inherits.
    fn users_may_read(&self, path: &Path) -> bool {
        path.ancestors()
            .skip(1)
            .find_map(|folder| self.folder_access.get(folder))
            .is_none_or(|sddl| sddl.contains(USERS_ACE))
    }

    /// Refuses a change that the access list of a key does not give administrators. Only full
    /// control, `KA`, counts here. A key that does not exist refuses nothing.
    fn check_key_access(&self, key: &str, op: &'static str) -> Result<()> {
        let sddl = self
            .keys
            .get(&key.to_ascii_lowercase())
            .map(|key| &key.sddl);
        if sddl.is_none_or(|sddl| sddl.contains(";KA;;;BA)")) {
            return Ok(());
        }
        Err(EffectError::Registry {
            op,
            key: key.to_string(),
            message: "Access is denied. (0x80070005)".to_string(),
        })
    }

    fn key_mut(&mut self, key: &str, op: &'static str) -> Result<&mut FakeKey> {
        self.keys
            .get_mut(&key.to_ascii_lowercase())
            .ok_or_else(|| EffectError::Registry {
                op,
                key: key.to_string(),
                message: "key does not exist".to_string(),
            })
    }
}

fn fx_key_of(id: &str) -> String {
    let guid = id.rsplit_once('.').map_or(id, |(_, guid)| guid);
    crate::ids::fx_key(guid)
}

fn sorted(values: &BTreeMap<String, RegValue>) -> Vec<RegValue> {
    values.values().cloned().collect()
}

impl Registry for FakeHost {
    fn read_values(&self, key: &str) -> Result<Option<Vec<RegValue>>> {
        Ok(self
            .keys
            .get(&key.to_ascii_lowercase())
            .map(|data| sorted(&data.values)))
    }

    fn set_value(&mut self, key: &str, value: &RegValue) -> Result<()> {
        self.check("set_value")?;
        let entry = self
            .keys
            .entry(key.to_ascii_lowercase())
            .or_insert_with(|| FakeKey {
                values: BTreeMap::new(),
                sddl: DEFAULT_SDDL.to_string(),
            });
        entry
            .values
            .insert(value.name.to_ascii_lowercase(), value.clone());
        Ok(())
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<()> {
        self.check("delete_value")?;
        let data = self.key_mut(key, "delete value")?;
        data.values.remove(&name.to_ascii_lowercase());
        Ok(())
    }

    fn create_key(&mut self, key: &str) -> Result<()> {
        self.check("create_key")?;
        if let Some((parent, _)) = key.rsplit_once('\\') {
            self.check_key_access(parent, "create key")?;
        }
        let written = self.on_create_key.clone();
        let written = written.map(|value| (value.name.to_ascii_lowercase(), value));
        self.keys
            .entry(key.to_ascii_lowercase())
            .or_insert_with(|| FakeKey {
                values: written.into_iter().collect(),
                sddl: DEFAULT_SDDL.to_string(),
            });
        Ok(())
    }

    fn delete_key_tree(&mut self, key: &str) -> Result<()> {
        self.check("delete_key_tree")?;
        self.check_key_access(key, "delete key")?;
        let lower = key.to_ascii_lowercase();
        let prefix = format!("{lower}\\");
        self.keys
            .retain(|name, _| name != &lower && !name.starts_with(&prefix));
        Ok(())
    }

    fn security(&self, key: &str) -> Result<String> {
        self.keys
            .get(&key.to_ascii_lowercase())
            .map(|data| data.sddl.clone())
            .ok_or_else(|| EffectError::Registry {
                op: "security",
                key: key.to_string(),
                message: "key does not exist".to_string(),
            })
    }

    fn take_ownership(&mut self, key: &str) -> Result<()> {
        self.check("take_ownership")?;
        let sddl = &mut self.key_mut(key, "take ownership")?.sddl;
        if let Some(group) = sddl.find("G:") {
            sddl.replace_range(..group, "O:BA");
        }
        *self
            .ownership_takes
            .entry(key.to_ascii_lowercase())
            .or_insert(0) += 1;
        Ok(())
    }

    fn set_security(&mut self, key: &str, sddl: &str, _auto_inherit: bool) -> Result<()> {
        self.check("set_security")?;
        // The owner may always change the access list.
        if !self.security(key)?.starts_with("O:BA") {
            self.check_key_access(key, "security write")?;
        }
        self.key_mut(key, "set security")?.sddl = sddl.to_string();
        Ok(())
    }
}

impl Files for FakeHost {
    fn exists(&self, path: &Path) -> Result<bool> {
        self.check_read_access(path, "check")?;
        Ok(self.files.contains_key(path) || self.dirs.contains(path))
    }

    fn read_text(&self, path: &Path) -> Result<String> {
        self.check_read_access(path, "read")?;
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| EffectError::File {
                op: "read",
                path: path.to_path_buf(),
                message: "file does not exist".to_string(),
            })
    }

    fn write_text(&mut self, path: &Path, text: &str) -> Result<()> {
        self.check("write_text")?;
        self.require_parent(path, "write")?;
        self.files.insert(path.to_path_buf(), text.to_string());
        Ok(())
    }

    fn append_line(&mut self, path: &Path, line: &str) -> Result<()> {
        self.check("append_line")?;
        self.require_parent(path, "append")?;
        let text = self.files.entry(path.to_path_buf()).or_default();
        text.push_str(line);
        text.push('\n');
        Ok(())
    }

    fn create_dir_all(&mut self, path: &Path) -> Result<()> {
        for ancestor in path.ancestors().filter(|item| !item.as_os_str().is_empty()) {
            self.dirs.insert(ancestor.to_path_buf());
        }
        Ok(())
    }

    fn same_content(&self, one: &Path, other: &Path) -> Result<bool> {
        Ok(self.read_text(one)? == self.read_text(other)?)
    }

    fn copy(&mut self, from: &Path, to: &Path) -> Result<()> {
        self.check("copy")?;
        let text = self.read_text(from)?;
        self.require_parent(to, "copy")?;
        self.files.insert(to.to_path_buf(), text);
        Ok(())
    }

    fn list_files(&self, dir: &Path) -> Result<Vec<String>> {
        Ok(self
            .files
            .keys()
            .filter(|path| path.parent() == Some(dir))
            .filter_map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .collect())
    }

    fn remove_file(&mut self, path: &Path) -> Result<()> {
        self.check("remove_file")?;
        self.files.remove(path);
        Ok(())
    }

    fn remove_dir_all(&mut self, path: &Path) -> Result<()> {
        self.check("remove_dir_all")?;
        self.dirs.retain(|dir| !dir.starts_with(path));
        self.files.retain(|file, _| !file.starts_with(path));
        Ok(())
    }

    fn remove_empty_dir(&mut self, path: &Path) -> Result<()> {
        self.check("remove_empty_dir")?;
        let inside = |item: &PathBuf| item != path && item.starts_with(path);
        if !self.dirs.iter().any(inside) && !self.files.keys().any(inside) {
            self.dirs.remove(path);
        }
        Ok(())
    }

    fn folder_kind(&self, path: &Path) -> Result<FolderKind> {
        // Its own access decides here, not that of the folder around it.
        self.check_read_access(&path.join("owner"), "check folder")?;
        Ok(match self.planted.get(path) {
            Some(kind) => *kind,
            None if self.dirs.contains(path) => FolderKind::Trusted,
            None => FolderKind::Missing,
        })
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        self.check("rename")?;
        let moved = |path: &PathBuf| match path.strip_prefix(from) {
            Ok(rest) if rest.as_os_str().is_empty() => to.to_path_buf(),
            Ok(rest) => to.join(rest),
            Err(_) => path.clone(),
        };
        self.dirs = self.dirs.iter().map(moved).collect();
        self.files = std::mem::take(&mut self.files)
            .into_iter()
            .map(|(path, text)| (moved(&path), text))
            .collect();
        self.planted.retain(|path, _| !path.starts_with(from));
        Ok(())
    }

    fn protect_folder(&mut self, path: &Path, sddl: &str) -> Result<()> {
        self.check("protect_folder")?;
        if self.folder_kind(path)? == FolderKind::Link {
            return Err(EffectError::File {
                op: "protect",
                path: path.to_path_buf(),
                message: "it is a link".to_string(),
            });
        }
        self.planted.remove(path);
        self.folder_access
            .insert(path.to_path_buf(), sddl.to_string());
        Ok(())
    }
}

impl FakeHost {
    fn require_parent(&self, path: &Path, op: &'static str) -> Result<()> {
        match path.parent() {
            Some(parent) if parent.as_os_str().is_empty() || self.dirs.contains(parent) => Ok(()),
            _ => Err(EffectError::File {
                op,
                path: path.to_path_buf(),
                message: "parent folder does not exist".to_string(),
            }),
        }
    }
}

impl Audio for FakeHost {
    fn render_outputs(&self) -> Result<Vec<Output>> {
        Ok(self.outputs.clone())
    }

    fn stop_services(&mut self) -> Result<()> {
        // A failure comes from the second service, when the first has already stopped.
        self.services_running = false;
        self.check("stop_services")?;
        self.service_events.push("stop");
        Ok(())
    }

    fn start_services(&mut self) -> Result<()> {
        self.check("start_services")?;
        if !self.services_running {
            self.loaded = Some(self.snapshot());
        }
        self.services_running = true;
        self.service_events.push("start");
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        self.elevated
    }
}
