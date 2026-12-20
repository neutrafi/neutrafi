//! The backup of one output, written once before its first change. Restore
//! writes back exactly these values and this SDDL.

use crate::error::{EffectError, Result};
use crate::value::RegValue;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const BACKUP_FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupFile {
    pub format: u32,
    /// Render endpoint ID of the output.
    pub endpoint_id: String,
    /// False when setup created the FxProperties key, so remove deletes it again.
    pub key_existed: bool,
    /// Owner, group and DACL of the FxProperties key before setup.
    pub security: String,
    /// Every value the FxProperties key had, not only the maker's effects.
    pub values: Vec<RegValue>,
}

impl BackupFile {
    pub fn new(
        endpoint_id: &str,
        key_existed: bool,
        security: String,
        values: Vec<RegValue>,
    ) -> Self {
        Self {
            format: BACKUP_FORMAT,
            endpoint_id: endpoint_id.to_string(),
            key_existed,
            security,
            values,
        }
    }

    pub fn to_json(&self) -> String {
        // Serializing plain strings, numbers and vectors cannot fail.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn parse(path: &Path, text: &str) -> Result<Self> {
        let backup_error = |message: String| EffectError::Backup {
            path: path.to_path_buf(),
            message,
        };
        let backup: Self =
            serde_json::from_str(text).map_err(|error| backup_error(error.to_string()))?;
        if backup.format != BACKUP_FORMAT {
            return Err(backup_error(format!(
                "format {} is not supported",
                backup.format
            )));
        }
        Ok(backup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::RegData;

    #[test]
    fn backup_round_trips_and_keeps_kinds() {
        let backup = BackupFile::new(
            "{0.0.0.00000000}.{b0a636dc-770c-42ba-b8e9-e86babf5c3f1}",
            true,
            "O:BAG:SYD:P".into(),
            vec![
                RegValue::dword("{x},0", 1),
                RegValue::multi("{y},13", &["{905069CC-CF0D-4EAD-B7D7-FBC5A9E38BD5}"]),
                RegValue {
                    name: "{z},7".into(),
                    data: RegData::Qword(9),
                },
            ],
        );
        let back = BackupFile::parse(Path::new("b.json"), &backup.to_json()).expect("parse");
        assert_eq!(back, backup);
    }

    #[test]
    fn unknown_format_and_bad_json_are_refused() {
        let text = BackupFile::new("id", false, String::new(), Vec::new())
            .to_json()
            .replace("\"format\": 1", "\"format\": 9");
        assert!(BackupFile::parse(Path::new("b.json"), &text).is_err());
        assert!(BackupFile::parse(Path::new("b.json"), "{").is_err());
    }
}
