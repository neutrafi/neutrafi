//! Values and keys under HKLM. Each value keeps its kind and exact bytes, so a
//! restore writes back what the backup recorded. Strings that are not standard
//! NUL-terminated UTF-16 are refused, never rewritten with different bytes.

use super::wide::{check_registry, registry_error, to_wide};
use crate::error::Result;
use crate::value::{RegData, RegValue};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_VALUE_TYPE,
};

// Registry value kinds, as the API reports them.
const KIND_SZ: u32 = 1;
const KIND_EXPAND_SZ: u32 = 2;
const KIND_BINARY: u32 = 3;
const KIND_DWORD: u32 = 4;
const KIND_MULTI_SZ: u32 = 7;
const KIND_QWORD: u32 = 11;

const SUBKEY_NAME_CHARS: usize = 256;

/// An open registry key, closed when dropped.
pub struct Key(HKEY);

impl Key {
    pub fn raw(&self) -> HKEY {
        self.0
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful RegOpenKeyExW or RegCreateKeyExW and
        // is closed only here, once, when the Key is dropped.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Opens an existing key under HKLM with `access`. A missing key is an error here.
pub fn open_existing(key: &str, access: REG_SAM_FLAGS, op: &'static str) -> Result<Key> {
    open(key, access, op)?.ok_or_else(|| registry_error(op, key, "key does not exist"))
}

/// Opens a key if it exists. `Ok(None)` when it is absent.
fn open(key: &str, access: REG_SAM_FLAGS, op: &'static str) -> Result<Option<Key>> {
    let wide = to_wide(key);
    let mut handle = HKEY(std::ptr::null_mut());
    // SAFETY: `wide` is NUL-terminated and lives for the call; `handle` is a valid out pointer.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(wide.as_ptr()),
            None,
            access,
            &raw mut handle,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check_registry(status, op, key)?;
    Ok(Some(Key(handle)))
}

/// Creates the key and any missing parents. An existing key is opened.
fn create(key: &str, access: REG_SAM_FLAGS, op: &'static str) -> Result<Key> {
    let wide = to_wide(key);
    let mut handle = HKEY(std::ptr::null_mut());
    // SAFETY: `wide` is NUL-terminated and lives for the call; no class name is given (null);
    // `handle` is a valid out pointer and the disposition output is not requested.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(wide.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            access,
            None,
            &raw mut handle,
            None,
        )
    };
    check_registry(status, op, key)?;
    Ok(Key(handle))
}

pub fn read_values(key: &str) -> Result<Option<Vec<RegValue>>> {
    let Some(handle) = open(key, KEY_READ, "read")? else {
        return Ok(None);
    };
    let (mut count, mut max_name, mut max_data) = (0u32, 0u32, 0u32);
    // SAFETY: `handle` is open. Only the three counts are requested; the rest are None.
    let status = unsafe {
        RegQueryInfoKeyW(
            handle.raw(),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&raw mut count),
            Some(&raw mut max_name),
            Some(&raw mut max_data),
            None,
            None,
        )
    };
    check_registry(status, "read", key)?;
    let mut values = Vec::new();
    for index in 0..count {
        values.push(read_value(&handle, index, key, max_name, max_data)?);
    }
    values.sort_by_key(|value| value.name.to_ascii_lowercase());
    Ok(Some(values))
}

fn read_value(
    handle: &Key,
    index: u32,
    key: &str,
    max_name: u32,
    max_data: u32,
) -> Result<RegValue> {
    let mut name = vec![0u16; max_name as usize + 1];
    let mut name_len = u32::try_from(name.len()).unwrap_or(u32::MAX);
    let mut kind = 0u32;
    let mut data = vec![0u8; max_data as usize + 2];
    let mut data_len = u32::try_from(data.len()).unwrap_or(u32::MAX);
    // SAFETY: `handle` is open. `name` and `data` are live buffers, and the length arguments
    // tell the call how large each one is, so it writes only inside them.
    let status = unsafe {
        RegEnumValueW(
            handle.raw(),
            index,
            Some(windows::core::PWSTR(name.as_mut_ptr())),
            &raw mut name_len,
            None,
            Some(&raw mut kind),
            Some(data.as_mut_ptr()),
            Some(&raw mut data_len),
        )
    };
    check_registry(status, "enumerate", key)?;
    let name_text = name
        .get(..name_len as usize)
        .and_then(|units| String::from_utf16(units).ok())
        .ok_or_else(|| registry_error("enumerate", key, "a value name is not valid UTF-16"))?;
    let bytes = data.get(..data_len as usize).unwrap_or_default();
    let data = decode(kind, bytes).ok_or_else(|| {
        registry_error(
            "read",
            key,
            format!("value `{name_text}` has an unsupported kind or data"),
        )
    })?;
    Ok(RegValue {
        name: name_text,
        data,
    })
}

/// Reads registry data. `None` for a kind or layout this module will not write back exactly.
fn decode(kind: u32, bytes: &[u8]) -> Option<RegData> {
    match kind {
        KIND_SZ => decode_string(bytes).map(RegData::String),
        KIND_EXPAND_SZ => decode_string(bytes).map(RegData::ExpandString),
        KIND_MULTI_SZ => decode_multi(bytes).map(RegData::MultiString),
        KIND_DWORD => Some(RegData::Dword(u32::from_le_bytes(bytes.try_into().ok()?))),
        KIND_QWORD => Some(RegData::Qword(u64::from_le_bytes(bytes.try_into().ok()?))),
        KIND_BINARY => Some(RegData::Binary(bytes.to_vec())),
        _ => None,
    }
}

/// One NUL-terminated UTF-16 string, with exactly one terminator and no NUL inside.
fn decode_string(bytes: &[u8]) -> Option<String> {
    let units = utf16_units(bytes)?;
    let (last, body) = units.split_last()?;
    if *last != 0 || body.contains(&0) {
        return None;
    }
    String::from_utf16(body).ok()
}

/// A REG_MULTI_SZ list: each item NUL-terminated, the list ended by an empty item.
fn decode_multi(bytes: &[u8]) -> Option<Vec<String>> {
    let units = utf16_units(bytes)?;
    let mut items = Vec::new();
    let mut current = Vec::new();
    let mut ended = false;
    for unit in units {
        if unit != 0 {
            current.push(unit);
        } else if current.is_empty() {
            ended = true;
            break;
        } else {
            items.push(String::from_utf16(&current).ok()?);
            current.clear();
        }
    }
    // An empty item in the middle or a list without its final terminator is not written back exactly.
    (ended && items.iter().all(|item| !item.is_empty())).then_some(items)
}

fn utf16_units(bytes: &[u8]) -> Option<Vec<u16>> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    Some(pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect())
}

/// The registry kind and bytes of a value, as Windows stores them. `None` when a
/// string holds a NUL character, which the registry cannot store.
fn encode(data: &RegData) -> Option<(u32, Vec<u8>)> {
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
    })
}

pub fn set_value(key: &str, value: &RegValue) -> Result<()> {
    let handle = create(key, KEY_WRITE, "write")?;
    let (kind, bytes) = encode(&value.data).ok_or_else(|| {
        registry_error(
            "write",
            key,
            format!("value `{}` holds a NUL character", value.name),
        )
    })?;
    let name = to_wide(&value.name);
    // SAFETY: `handle` is open for writing. `name` is NUL-terminated, and `bytes` outlives the call
    // with the exact length passed to the API.
    let status = unsafe {
        RegSetValueExW(
            handle.raw(),
            PCWSTR(name.as_ptr()),
            None,
            REG_VALUE_TYPE(kind),
            Some(&bytes),
        )
    };
    check_registry(status, "write", key)
}

pub fn delete_value(key: &str, name: &str) -> Result<()> {
    let handle = open_existing(key, KEY_WRITE, "delete value")?;
    let wide = to_wide(name);
    // SAFETY: `handle` is open for writing and `wide` is a live NUL-terminated name.
    let status = unsafe { RegDeleteValueW(handle.raw(), PCWSTR(wide.as_ptr())) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check_registry(status, "delete value", key)
}

pub fn create_key(key: &str) -> Result<()> {
    create(key, KEY_WRITE, "create key").map(drop)
}

/// Deletes a key and everything under it. An absent key is not an error.
pub fn delete_key_tree(key: &str) -> Result<()> {
    let Some(handle) = open(key, KEY_READ, "delete key")? else {
        return Ok(());
    };
    let children = child_names(&handle, key)?;
    drop(handle);
    for child in children {
        delete_key_tree(&format!("{key}\\{child}"))?;
    }
    let wide = to_wide(key);
    // SAFETY: `wide` is a live NUL-terminated path relative to HKLM; the key has no subkeys now.
    let status = unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(wide.as_ptr()), 0, None) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check_registry(status, "delete key", key)
}

fn child_names(handle: &Key, key: &str) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut index = 0u32;
    loop {
        let mut name = vec![0u16; SUBKEY_NAME_CHARS];
        let mut len = u32::try_from(name.len()).unwrap_or(u32::MAX);
        // SAFETY: `handle` is open; `name` is a live buffer of `len` characters, which the call
        // updates to the length it wrote.
        let status = unsafe {
            RegEnumKeyExW(
                handle.raw(),
                index,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &raw mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            return Ok(names);
        }
        check_registry(status, "enumerate keys", key)?;
        let text = name
            .get(..len as usize)
            .and_then(|units| String::from_utf16(units).ok())
            .ok_or_else(|| {
                registry_error("enumerate keys", key, "a subkey name is not valid UTF-16")
            })?;
        names.push(text);
        index += 1;
    }
}
