use super::{
    migrate_value, Correction, LatencyMode, OutputBinding, ProfileEq, ProfileError,
    ProvenanceEntry, Safety, MAX_PROVENANCE_ENTRIES, PROFILE_KIND, SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The complete Profile document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// On-disk schema version.
    pub schema_version: u32,
    /// Document kind, always [`PROFILE_KIND`].
    pub kind: String,
    /// Stable profile id.
    pub id: String,
    /// User-visible name.
    pub name: String,
    /// Output/device binding.
    pub output: OutputBinding,
    /// Active correction.
    pub correction: Correction,
    /// EQ stage.
    pub eq: ProfileEq,
    /// Safety stage.
    pub safety: Safety,
    /// Latency mode.
    pub latency_mode: LatencyMode,
    /// Provenance for correction/curve data.
    #[serde(default)]
    pub provenance: Vec<ProvenanceEntry>,
    /// Unknown top-level fields, preserved for forward compatibility.
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl Profile {
    /// Validate the complete document.
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ProfileError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: SCHEMA_VERSION,
            });
        }
        if self.kind != PROFILE_KIND {
            return Err(ProfileError::InvalidKind(self.kind.clone()));
        }
        if self.id.trim().is_empty() {
            return Err(ProfileError::EmptyId);
        }
        if self.name.trim().is_empty() {
            return Err(ProfileError::EmptyName);
        }
        self.output.validate()?;
        self.correction.validate()?;
        self.eq.validate()?;
        self.safety.validate()?;
        if self.provenance.len() > MAX_PROVENANCE_ENTRIES {
            return Err(ProfileError::TooManyProvenanceEntries(
                self.provenance.len(),
            ));
        }
        for (index, entry) in self.provenance.iter().enumerate() {
            entry.validate(index)?;
        }
        Ok(())
    }

    /// Parse, migrate and validate a profile from JSON text.
    pub fn from_json(text: &str) -> Result<Self, ProfileError> {
        let value: Value = serde_json::from_str(text)?;
        Self::from_value(value)
    }

    /// Parse, migrate and validate a profile from an already-parsed JSON value.
    pub fn from_value(mut value: Value) -> Result<Self, ProfileError> {
        let version = value
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .ok_or(ProfileError::MissingSchemaVersion)?;
        let version = u32::try_from(version).unwrap_or(u32::MAX);
        if version > SCHEMA_VERSION {
            return Err(ProfileError::UnsupportedSchemaVersion {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }
        migrate_value(&mut value, version)?;
        let profile: Self = serde_json::from_value(value)?;
        profile.validate()?;
        Ok(profile)
    }

    /// Validate and serialise to compact JSON.
    pub fn to_json(&self) -> Result<String, ProfileError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    /// Validate and serialise to pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, ProfileError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Load and validate a profile from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProfileError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text)
    }

    /// Validate and write a profile to disk.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProfileError> {
        let text = self.to_json_pretty()?;
        std::fs::write(path, format!("{text}\n"))?;
        Ok(())
    }
}
