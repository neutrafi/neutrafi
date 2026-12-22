//! The machine the effect works on, as traits. The real Windows implementation
//! and the in-memory fake both implement them, so every operation is tested
//! without touching the registry, services or ProgramData.

use crate::error::Result;
use crate::value::RegValue;
use std::path::Path;

/// Whether an output is connected now. Setup covers both states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceState {
    Active,
    Unplugged,
}

impl DeviceState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Unplugged => "unplugged",
        }
    }
}

/// What is at the path of one of the effect's folders. Every local user can create a
/// folder in ProgramData, and can turn the `live` folder into a link while it is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderKind {
    Missing,
    /// A folder that Administrators or SYSTEM own.
    Trusted,
    /// A folder of another account, which can change its access at any time.
    Foreign,
    /// A link, a junction or a file.
    Link,
}

/// One render output from MMDevice enumeration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// Endpoint ID, such as `{0.0.0.00000000}.{GUID}`.
    pub id: String,
    pub name: String,
    pub state: DeviceState,
}

/// Registry access, HKLM only. Keys are relative paths such as `SOFTWARE\...`.
pub trait Registry {
    /// All values of a key, sorted by name. `None` when the key does not exist.
    fn read_values(&self, key: &str) -> Result<Option<Vec<RegValue>>>;

    /// Sets one value, creating the key when missing.
    fn set_value(&mut self, key: &str, value: &RegValue) -> Result<()>;

    /// Deletes one value. Deleting an absent value does nothing; the key must exist.
    fn delete_value(&mut self, key: &str, name: &str) -> Result<()>;

    /// Creates a key and its missing parents. Does nothing when it exists.
    fn create_key(&mut self, key: &str) -> Result<()>;

    /// Deletes a key with all its subkeys. Does nothing when it is absent.
    fn delete_key_tree(&mut self, key: &str) -> Result<()>;

    /// Owner, group and DACL of a key as SDDL. The owner is the `O:` part.
    fn security(&self, key: &str) -> Result<String>;

    /// Makes BUILTIN\Administrators the owner, so the DACL can then be changed.
    fn take_ownership(&mut self, key: &str) -> Result<()>;

    /// Sets owner, group and DACL from SDDL. `auto_inherit` keeps the `AI` flag the original key had.
    fn set_security(&mut self, key: &str, sddl: &str, auto_inherit: bool) -> Result<()>;
}

/// Files and folders the effect owns, plus the ACL changes on them.
pub trait Files {
    fn exists(&self, path: &Path) -> Result<bool>;

    fn read_text(&self, path: &Path) -> Result<String>;

    /// Writes a file, replacing it. The parent folder must exist.
    fn write_text(&mut self, path: &Path, text: &str) -> Result<()>;

    /// Appends one line to a file, creating the file if needed.
    fn append_line(&mut self, path: &Path, line: &str) -> Result<()>;

    /// Creates a folder and its missing parents.
    fn create_dir_all(&mut self, path: &Path) -> Result<()>;

    /// Whether two existing files hold the same bytes.
    fn same_content(&self, one: &Path, other: &Path) -> Result<bool>;

    /// Copies one file over another path, in one step. The source must exist.
    fn copy(&mut self, from: &Path, to: &Path) -> Result<()>;

    /// Names of the files directly inside a folder. Empty when the folder is absent.
    fn list_files(&self, dir: &Path) -> Result<Vec<String>>;

    fn remove_file(&mut self, path: &Path) -> Result<()>;

    /// Deletes a folder with everything in it. Does nothing when it is absent.
    fn remove_dir_all(&mut self, path: &Path) -> Result<()>;

    /// Deletes a folder that holds nothing. Does nothing when it holds something or is absent.
    fn remove_empty_dir(&mut self, path: &Path) -> Result<()>;

    /// What is at a folder's path. A link there is never followed.
    fn folder_kind(&self, path: &Path) -> Result<FolderKind>;

    /// Moves a folder to another name beside it. A link is moved, not its target.
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()>;

    /// Sets a folder's owner and its whole DACL from SDDL, dropping what it inherited.
    /// Refuses a link, so a link never gives its target this access.
    fn protect_folder(&mut self, path: &Path, sddl: &str) -> Result<()>;
}

/// Audio services and the process rights the effect needs.
pub trait Audio {
    /// Active and unplugged render outputs.
    fn render_outputs(&self) -> Result<Vec<Output>>;

    /// Stops `AudioEndpointBuilder` and `audiosrv`, and waits until both have stopped.
    fn stop_services(&mut self) -> Result<()>;

    /// Starts `AudioEndpointBuilder` and `audiosrv`, and waits until both run.
    fn start_services(&mut self) -> Result<()>;

    fn is_elevated(&self) -> bool;
}

/// Everything the effect needs from the machine.
pub trait Host: Registry + Files + Audio {}

impl<T: Registry + Files + Audio> Host for T {}
