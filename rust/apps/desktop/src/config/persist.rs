use super::{
    fs, invalid_file, io_error, parse_config, ser_error, AtomicU64, ConfigProblem, DocumentMut,
    Inner, Item, Ordering, Path, PathBuf, TableLike, UserConfig, Value, Write, TEMPLATE,
};
#[cfg(windows)]
use std::time::Duration;

pub(crate) fn resolve_target(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..16 {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => match fs::read_link(&current) {
                Ok(link) => {
                    current = if link.is_absolute() {
                        link
                    } else {
                        current
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .join(link)
                    }
                }
                Err(_) => break,
            },
            _ => break,
        }
    }
    current
}

pub(super) static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replace `target` in one step, so a crash leaves the old file or the new one.
pub(crate) fn write_atomic(target: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    let temporary = target.with_file_name(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let permissions = fs::metadata(target).ok().map(|meta| meta.permissions());
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&temporary, permissions)?;
        }
        // Without this a power cut can leave an empty file behind the rename.
        file.sync_all()?;
        drop(file);
        rename_replace(&temporary, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Rename, trying again on Windows while a scanner still holds the file.
pub(crate) fn rename_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut result = fs::rename(from, to);
        for _ in 0..4 {
            if result.is_ok() {
                return result;
            }
            std::thread::sleep(Duration::from_millis(20));
            result = fs::rename(from, to);
        }
        result
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

pub(super) fn replace_item(user: &mut Item, new_item: &Item) {
    if let (Some(old_value), Some(new_value)) = (user.as_value(), new_item.as_value()) {
        let decor = old_value.decor().clone();
        let mut value = new_value.clone();
        *value.decor_mut() = decor;
        *user = Item::Value(value);
    } else {
        *user = new_item.clone();
    }
}

pub(super) fn diff_array(user: &mut Item, old: &Item, new: &Item) -> bool {
    let (Some(old_array), Some(new_array)) = (
        old.as_value().and_then(Value::as_array),
        new.as_value().and_then(Value::as_array),
    ) else {
        return false;
    };
    if old_array.len() != new_array.len()
        || !old_array.iter().all(Value::is_inline_table)
        || !new_array.iter().all(Value::is_inline_table)
    {
        return false;
    }
    let old_entries: Vec<_> = old_array
        .iter()
        .filter_map(Value::as_inline_table)
        .collect();
    let new_entries: Vec<_> = new_array
        .iter()
        .filter_map(Value::as_inline_table)
        .collect();
    // An entry that gains or loses a key, such as the id of an output, is another
    // entry: the user's key must not stay with it.
    let same_keys = old_entries.iter().zip(&new_entries).all(|(old, new)| {
        old.len() == new.len() && old.iter().all(|(key, _)| new.contains_key(key))
    });
    if !same_keys {
        return false;
    }
    match user {
        Item::ArrayOfTables(tables) if tables.len() == old_entries.len() => {
            for index in 0..tables.len() {
                if let Some(table) = tables.get_mut(index) {
                    diff_table(table, old_entries[index], new_entries[index]);
                }
            }
            true
        }
        Item::Value(Value::Array(array))
            if array.len() == old_entries.len() && array.iter().all(Value::is_inline_table) =>
        {
            for index in 0..array.len() {
                if let Some(table) = array.get_mut(index).and_then(Value::as_inline_table_mut) {
                    diff_table(table, old_entries[index], new_entries[index]);
                }
            }
            true
        }
        _ => false,
    }
}

pub(super) fn diff_table(user: &mut dyn TableLike, old: &dyn TableLike, new: &dyn TableLike) {
    for (key, new_item) in new.iter() {
        let Some(old_item) = old.get(key) else {
            continue;
        };
        if let Some(user_item) = user.get_mut(key) {
            if let (Some(old_table), Some(new_table)) =
                (old_item.as_table_like(), new_item.as_table_like())
            {
                if let Some(user_table) = user_item.as_table_like_mut() {
                    diff_table(user_table, old_table, new_table);
                    continue;
                }
            }
            // shortcut: a list that adds or removes entries is replaced whole,
            // dropping unknown keys in kept entries; merge by identity later.
            if !diff_array(user_item, old_item, new_item)
                && old_item.to_string() != new_item.to_string()
            {
                replace_item(user_item, new_item);
            }
        } else if old_item.to_string() != new_item.to_string() {
            let item = new_item
                .as_inline_table()
                .map(|table| Item::Table(table.clone().into_table()))
                .unwrap_or_else(|| new_item.clone());
            user.insert(key, item);
        }
    }
}

pub(super) fn diff_shortcuts(
    user: &mut DocumentMut,
    old: &UserConfig,
    new: &UserConfig,
    new_item: Option<Item>,
) {
    if old.shortcuts == new.shortcuts {
        return;
    }
    let new_table = new_item.as_ref().and_then(Item::as_table_like);
    let Some(shortcuts_item) = user.as_table_mut().get_mut("shortcuts") else {
        if !new.shortcuts.0.is_empty() {
            let mut table = toml_edit::Table::new();
            for (canonical, value) in &new.shortcuts.0 {
                table.insert(canonical, Item::Value(Value::from(value.as_str())));
            }
            user.as_table_mut().insert("shortcuts", Item::Table(table));
        }
        return;
    };
    let Some(table) = shortcuts_item.as_table_like_mut() else {
        if let Some(item) = new_item {
            *shortcuts_item = item;
        }
        return;
    };
    let existing: Vec<(String, String)> = table
        .iter()
        .filter_map(|(doc_key, _)| {
            crate::shortcuts::parse_key(doc_key)
                .ok()
                .map(|combo| (combo.canonical(), doc_key.to_string()))
        })
        .collect();
    let mut kept_comments = String::new();
    for (canonical, doc_key) in &existing {
        if !new.shortcuts.0.contains_key(canonical) {
            if let Some((key, _)) = table.get_key_value(doc_key) {
                if let Some(prefix) = key.leaf_decor().prefix().and_then(|raw| raw.as_str()) {
                    for line in prefix.lines() {
                        if line.trim_start().starts_with('#') {
                            kept_comments.push_str(line);
                            kept_comments.push('\n');
                        }
                    }
                }
            }
            table.remove(doc_key);
        }
    }
    if !kept_comments.is_empty() {
        let first = table.iter().next().map(|(key, _)| key.to_string());
        if let Some(first) = first {
            if let Some(mut key) = table.key_mut(&first) {
                let old = key
                    .leaf_decor()
                    .prefix()
                    .and_then(|raw| raw.as_str())
                    .unwrap_or("")
                    .to_string();
                key.leaf_decor_mut()
                    .set_prefix(format!("{kept_comments}{old}"));
            }
        }
    }
    for (canonical, value) in &new.shortcuts.0 {
        let doc_key = existing
            .iter()
            .find(|(existing_canonical, _)| existing_canonical == canonical)
            .map(|(_, doc_key)| doc_key.clone());
        match doc_key {
            Some(doc_key) => {
                if let Some(user_item) = table.get_mut(&doc_key) {
                    replace_item(user_item, &Item::Value(Value::from(value.as_str())));
                }
            }
            None => {
                let item = new_table
                    .and_then(|new_table| new_table.get(canonical))
                    .cloned()
                    .unwrap_or(Item::Value(Value::from(value.as_str())));
                table.insert(canonical, item);
            }
        }
    }
}

pub(super) fn apply_diff(
    user: &mut DocumentMut,
    old: &UserConfig,
    new: &UserConfig,
) -> Result<(), ConfigProblem> {
    let to_doc = |config: &UserConfig| toml_edit::ser::to_document(config).map_err(ser_error);
    let (old_doc, mut new_doc) = (to_doc(old)?, to_doc(new)?);
    let new_shortcuts = new_doc.as_table_mut().remove("shortcuts");
    diff_table(user.as_table_mut(), old_doc.as_table(), new_doc.as_table());
    diff_shortcuts(user, old, new, new_shortcuts);
    Ok(())
}

pub(super) fn read_disk(
    inner: &Inner,
) -> Result<(Option<String>, DocumentMut, UserConfig), ConfigProblem> {
    match fs::read_to_string(inner.target()) {
        Ok(text) => match parse_config(&text) {
            Ok((config, document, _)) => Ok((Some(text), document, config)),
            Err(error) => Err(invalid_file(&inner.path, &error)),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let (config, document, _) = parse_config(TEMPLATE)?;
            Ok((None, document, config))
        }
        Err(error) => Err(io_error(&inner.path, "read", error)),
    }
}
