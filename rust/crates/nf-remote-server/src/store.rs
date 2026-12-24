//! Paired-device persistence.
//!
//! The desktop stores only a SHA-256 of the long-lived pairing token plus a
//! user-visible label. The file lives under the app-data directory and is
//! written atomically with owner-only permissions on Unix. A revoked device is
//! removed from the file; its token stops authenticating immediately.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const STORE_FILE: &str = "paired-devices.json";

/// Public device row shown in the desktop UI. Never contains a token or hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDevice {
    /// Stable server-assigned id.
    pub id: String,
    /// User-visible label (`Studio iPhone`, …).
    pub label: String,
    /// ISO-8601 UTC pairing time, for display only.
    pub paired_at: String,
    /// ISO-8601 UTC time the device last authenticated, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredDevice {
    id: String,
    label: String,
    paired_at_ms: u64,
    #[serde(default)]
    last_seen_ms: Option<u64>,
    token_sha256: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoreFile {
    #[serde(default)]
    devices: Vec<StoredDevice>,
}

/// JSON-backed paired-device store.
#[derive(Debug)]
pub struct DeviceStore {
    path: PathBuf,
    devices: Mutex<Vec<StoredDevice>>,
    /// Why the file could not be read, when this store started empty instead.
    damage: Option<String>,
}

impl DeviceStore {
    /// Open (or create) the store in `data_dir`. A damaged file is copied to
    /// `paired-devices.json.bad` and the store starts empty, so Remote still
    /// starts and phones can pair again.
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, StoreError> {
        fs::create_dir_all(data_dir.as_ref())?;
        let path = data_dir.as_ref().join(STORE_FILE);
        let bytes = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(StoreError::Io(error)),
        };
        let mut damage = None;
        let file: StoreFile = match bytes {
            None => StoreFile::default(),
            Some(bytes) => match serde_json::from_slice(&bytes) {
                Ok(file) => file,
                Err(error) => {
                    write_owner_only(&path.with_extension("json.bad"), &bytes)?;
                    damage = Some(error.to_string());
                    StoreFile::default()
                }
            },
        };
        Ok(Self {
            path,
            devices: Mutex::new(file.devices),
            damage,
        })
    }

    /// Why the paired phones on disk could not be read, if they could not.
    pub(crate) fn damage(&self) -> Option<&str> {
        self.damage.as_deref()
    }

    /// Every paired device, oldest first.
    pub fn list(&self) -> Result<Vec<PairedDevice>, StoreError> {
        let devices = self.devices.lock().map_err(|_| StoreError::Poisoned)?;
        Ok(devices.iter().map(public_row).collect())
    }

    /// Add a newly paired device. `token` is the raw pairing token; only its
    /// hash is written.
    pub fn add(&self, label: &str, token: &str) -> Result<PairedDevice, StoreError> {
        let id = new_device_id();
        let now = now_unix_ms();
        let device = StoredDevice {
            id,
            label: normalize_label(label),
            paired_at_ms: now,
            last_seen_ms: None,
            token_sha256: sha256_hex(token.as_bytes()),
        };
        let row = public_row(&device);
        let mut devices = self.devices.lock().map_err(|_| StoreError::Poisoned)?;
        let mut next = devices.clone();
        next.push(device);
        self.persist(&next)?;
        *devices = next;
        Ok(row)
    }

    /// Remove a device. Returns `true` when a row was revoked.
    pub fn revoke(&self, id: &str) -> Result<bool, StoreError> {
        let mut devices = self.devices.lock().map_err(|_| StoreError::Poisoned)?;
        let next: Vec<StoredDevice> = devices
            .iter()
            .filter(|device| device.id != id)
            .cloned()
            .collect();
        if next.len() == devices.len() {
            return Ok(false);
        }
        self.persist(&next)?;
        *devices = next;
        Ok(true)
    }

    /// Resolve a raw pairing token to a device row, using constant-time hash
    /// comparison. Does not update `last_seen` (call [`Self::touch`]).
    pub fn find_by_token(&self, token: &str) -> Result<Option<PairedDevice>, StoreError> {
        let digest = sha256_hex(token.as_bytes());
        let devices = self.devices.lock().map_err(|_| StoreError::Poisoned)?;
        for device in devices.iter() {
            if constant_time_eq(device.token_sha256.as_bytes(), digest.as_bytes()) {
                return Ok(Some(public_row(device)));
            }
        }
        Ok(None)
    }

    /// Whether a device row still exists.
    pub fn contains(&self, id: &str) -> Result<bool, StoreError> {
        let devices = self.devices.lock().map_err(|_| StoreError::Poisoned)?;
        Ok(devices.iter().any(|device| device.id == id))
    }

    /// Update the last-seen timestamp for an authenticated device.
    pub fn touch(&self, id: &str) -> Result<(), StoreError> {
        let mut devices = self.devices.lock().map_err(|_| StoreError::Poisoned)?;
        let Some(device) = devices.iter_mut().find(|device| device.id == id) else {
            return Ok(());
        };
        device.last_seen_ms = Some(now_unix_ms());
        self.persist(&devices)
    }

    fn persist(&self, devices: &[StoredDevice]) -> Result<(), StoreError> {
        let file = StoreFile {
            devices: devices.to_vec(),
        };
        let text = serde_json::to_string_pretty(&file)?;
        let temporary = self.path.with_extension("json.tmp");
        write_owner_only(&temporary, format!("{text}\n").as_bytes())?;
        fs::rename(&temporary, &self.path)?;
        Ok(())
    }
}

fn public_row(device: &StoredDevice) -> PairedDevice {
    PairedDevice {
        id: device.id.clone(),
        label: device.label.clone(),
        paired_at: format_unix_ms(device.paired_at_ms),
        last_seen_at: device.last_seen_ms.map(format_unix_ms),
    }
}

pub(crate) fn normalize_label(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        "Phone".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn new_device_id() -> String {
    let mut bytes = [0_u8; 8];
    let _ = getrandom::fill(&mut bytes);
    format!("dev_{}", hex_lower(&bytes))
}

/// Lowercase hex SHA-256 of arbitrary bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex_lower(&digest)
}

/// Lowercase hex encoding for fingerprints and hashes.
pub fn hex_lower(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// The 32 bytes behind 64 lowercase hex digits.
pub(crate) fn hex_32(text: &str) -> Option<[u8; 32]> {
    let digits = text.as_bytes();
    if digits.len() != 64
        || !digits
            .iter()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let mut bytes = [0_u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

/// Compare two equal-length byte slices without an early exit.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0_u8;
    for (a, b) in left.iter().zip(right.iter()) {
        difference |= a ^ b;
    }
    difference == 0
}

pub(crate) fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn format_unix_ms(milliseconds: u64) -> String {
    let seconds = (milliseconds / 1000) as i64;
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()
        .and_then(|value| {
            value
                .format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string())
}

/// Write secrets (TLS private key, paired-device file) with `0600` on Unix.
pub(crate) fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_owner_only(path, bytes)
}

/// Take a file that was restored or copied with wider rights back to `0600`.
#[cfg(unix)]
pub(crate) fn make_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

fn write_owner_only(path: &Path, bytes: &[u8]) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        // The mode above is only for a file that is new.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, bytes)
    }
}

/// Persistence failure.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// Filesystem failure.
    #[error("paired-device store I/O: {0}")]
    Io(#[from] io::Error),
    /// Corrupt or unreadable JSON.
    #[error("paired-device store JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// A previous panic poisoned the in-process lock.
    #[error("paired-device store lock poisoned")]
    Poisoned,
}

#[cfg(test)]
mod tests;
