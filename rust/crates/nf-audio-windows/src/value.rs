//! A registry value as the effect reads and writes it. Kinds and bytes are
//! kept exactly, so a restore writes back what the backup recorded.

use serde::{Deserialize, Serialize};

// Registry value kinds, as the API reports them.
const KIND_SZ: u32 = 1;
const KIND_EXPAND_SZ: u32 = 2;
const KIND_BINARY: u32 = 3;
const KIND_DWORD: u32 = 4;
const KIND_MULTI_SZ: u32 = 7;
const KIND_QWORD: u32 = 11;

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
    /// Data of another kind, or whose bytes do not fit its kind, kept as Windows returned it.
    Raw {
        kind: u32,
        #[serde(with = "hex_bytes")]
        bytes: Vec<u8>,
    },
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
            RegData::Raw { kind, bytes } => {
                matches!(*kind, KIND_SZ | KIND_EXPAND_SZ | KIND_MULTI_SZ)
                    && bytes.iter().any(|&byte| byte != 0)
            }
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

/// Reads registry data. Data that its typed form would not write back with the same
/// kind and bytes is kept as `Raw`.
pub fn decode(kind: u32, bytes: &[u8]) -> RegData {
    decode_typed(kind, bytes)
        .filter(|data| encode(data).is_some_and(|written| written.0 == kind && written.1 == bytes))
        .unwrap_or_else(|| RegData::Raw {
            kind,
            bytes: bytes.to_vec(),
        })
}

fn decode_typed(kind: u32, bytes: &[u8]) -> Option<RegData> {
    Some(match kind {
        KIND_SZ => RegData::String(decode_string(bytes)?),
        KIND_EXPAND_SZ => RegData::ExpandString(decode_string(bytes)?),
        KIND_MULTI_SZ => {
            let text = decode_string(bytes)?;
            RegData::MultiString(text.split_terminator('\0').map(str::to_string).collect())
        }
        KIND_DWORD => RegData::Dword(u32::from_le_bytes(bytes.try_into().ok()?)),
        KIND_QWORD => RegData::Qword(u64::from_le_bytes(bytes.try_into().ok()?)),
        KIND_BINARY => RegData::Binary(bytes.to_vec()),
        _ => return None,
    })
}

/// UTF-16 text without its last terminator.
fn decode_string(bytes: &[u8]) -> Option<String> {
    let (pairs, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16(units.strip_suffix(&[0])?).ok()
}

/// The registry kind and bytes of a value, as Windows stores them. `None` when a
/// string holds a NUL character, which the registry cannot store.
pub fn encode(data: &RegData) -> Option<(u32, Vec<u8>)> {
    let text_bytes = |text: &str| -> Option<Vec<u8>> {
        if text.contains('\0') {
            return None;
        }
        Some(
            text.encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(u16::to_le_bytes)
                .collect(),
        )
    };
    Some(match data {
        RegData::String(text) => (KIND_SZ, text_bytes(text)?),
        RegData::ExpandString(text) => (KIND_EXPAND_SZ, text_bytes(text)?),
        RegData::MultiString(items) => {
            let mut bytes = Vec::new();
            for item in items {
                bytes.extend(text_bytes(item)?);
            }
            // The list ends with one more terminator; an empty list needs two.
            bytes.extend([0, 0]);
            if items.is_empty() {
                bytes.extend([0, 0]);
            }
            (KIND_MULTI_SZ, bytes)
        }
        RegData::Dword(value) => (KIND_DWORD, value.to_le_bytes().to_vec()),
        RegData::Qword(value) => (KIND_QWORD, value.to_le_bytes().to_vec()),
        RegData::Binary(bytes) => (KIND_BINARY, bytes.clone()),
        RegData::Raw { kind, bytes } => (*kind, bytes.clone()),
    })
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
