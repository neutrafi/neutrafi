//! A registry value as the effect reads and writes it. Kinds and bytes are
//! kept exactly, so a restore writes back what the backup recorded.

use serde::{Deserialize, Serialize};

/// One named registry value. The empty name is the key's default value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegValue {
    pub name: String,
    pub data: RegData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data")]
pub enum RegData {
    String(String),
    ExpandString(String),
    MultiString(Vec<String>),
    Dword(u32),
    Qword(u64),
    #[serde(with = "hex_bytes")]
    Binary(Vec<u8>),
}

impl RegValue {
    pub fn string(name: impl Into<String>, data: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            data: RegData::String(data.into()),
        }
    }

    pub fn expand_string(name: impl Into<String>, data: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            data: RegData::ExpandString(data.into()),
        }
    }

    pub fn multi(name: impl Into<String>, data: &[&str]) -> Self {
        Self {
            name: name.into(),
            data: RegData::MultiString(data.iter().map(|item| item.to_string()).collect()),
        }
    }

    pub fn dword(name: impl Into<String>, data: u32) -> Self {
        Self {
            name: name.into(),
            data: RegData::Dword(data),
        }
    }

    /// True when the value names at least one effect. An empty list or string is no effect.
    pub fn names_effect(&self) -> bool {
        match &self.data {
            RegData::String(text) | RegData::ExpandString(text) => !text.trim().is_empty(),
            RegData::MultiString(items) => items.iter().any(|item| !item.trim().is_empty()),
            RegData::Dword(_) | RegData::Qword(_) | RegData::Binary(_) => false,
        }
    }
}

/// Finds a value by name. Registry names are case-insensitive.
pub fn find<'a>(values: &'a [RegValue], name: &str) -> Option<&'a RegValue> {
    values
        .iter()
        .find(|value| value.name.eq_ignore_ascii_case(name))
}

/// Serde adapter: binary data as lower-case hex, so the backup stays readable JSON.
mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::fmt::Write;

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        let mut text = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(text, "{byte:02x}");
        }
        serializer.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        let digits = text.as_bytes();
        if digits.len() % 2 != 0 {
            return Err(serde::de::Error::custom(
                "binary value has an odd number of hex digits",
            ));
        }
        digits
            .chunks(2)
            .map(|pair| Ok(nibble(pair[0])? << 4 | nibble(pair[1])?))
            .collect()
    }

    fn nibble<E: serde::de::Error>(digit: u8) -> Result<u8, E> {
        match digit {
            b'0'..=b'9' => Ok(digit - b'0'),
            b'a'..=b'f' => Ok(digit - b'a' + 10),
            b'A'..=b'F' => Ok(digit - b'A' + 10),
            _ => Err(E::custom("binary value is not hex")),
        }
    }
}

#[cfg(test)]
#[path = "value_tests.rs"]
mod tests;
