//! Index and file cache in the app cache folder. Each entry is one file,
//! named by the SHA-256 of its key, so no key can escape the folder.
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// How long a fresh copy is used before the source is asked again.
pub const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.root
            .join(format!("{}.txt", nf_headphone::sha256_hex(key.as_bytes())))
    }

    /// The saved text for `key`. With `max_age`, an older copy is `None`.
    pub fn read(&self, key: &str, max_age: Option<Duration>) -> Option<String> {
        let path = self.path(key);
        if let Some(max_age) = max_age {
            let modified = fs::metadata(&path).ok()?.modified().ok()?;
            if modified.elapsed().ok()? > max_age {
                return None;
            }
        }
        fs::read_to_string(path).ok()
    }

    pub fn write(&self, key: &str, text: &str) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::write(self.path(key), text)
    }
}
