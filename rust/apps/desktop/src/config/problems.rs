use super::{
    fmt, BTreeMap, Deserialize, DocumentMut, ExcludedApp, Item, Path, PriorityOutput, Serialize,
    TableLike, UserConfig, Value,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigProblem {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl ConfigProblem {
    pub(super) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            ..Self::default()
        }
    }
    pub(super) fn at(
        code: &str,
        key: impl Into<String>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            line,
            key: Some(key.into()),
        }
    }
}

pub(super) fn ser_error(error: toml_edit::ser::Error) -> ConfigProblem {
    ConfigProblem::new("config.invalid", error.to_string())
}

pub(crate) fn io_error(path: &Path, what: &str, error: impl fmt::Display) -> ConfigProblem {
    ConfigProblem::new(
        "io",
        format!("Could not {what} config file {}: {error}", path.display()),
    )
}

pub(super) fn watch_error(detail: impl fmt::Display) -> ConfigProblem {
    ConfigProblem::new("config.watch", detail.to_string())
}

pub(super) fn line_at(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

pub(super) fn error_key(
    document: &toml_edit::Document<String>,
    span: Option<&std::ops::Range<usize>>,
) -> Option<String> {
    let rendered = toml_edit::de::from_document::<UserConfig>(document.clone().into_mut())
        .err()?
        .to_string();
    let mut key = rendered
        .rsplit_once("in `")?
        .1
        .trim()
        .trim_end_matches('`')
        .to_string();
    if let Some(span) = span {
        for (table, list) in [
            ("apps", "excluded_apps"),
            ("apps", "pinned_apps"),
            ("apps", "hidden_apps"),
            ("outputs", "priority"),
        ] {
            if !key.contains(&format!(".{list}.")) {
                continue;
            }
            let entries = document
                .as_table()
                .get(table)
                .and_then(Item::as_table_like)
                .and_then(|table| table.get(list));
            let inside = |range: Option<std::ops::Range<usize>>| {
                range.is_some_and(|range| range.start <= span.start && span.start <= range.end)
            };
            let index = match entries {
                Some(Item::Value(Value::Array(a))) => a.iter().position(|v| inside(v.span())),
                Some(Item::ArrayOfTables(a)) => a.iter().position(|t| inside(t.span())),
                _ => None,
            };
            if let Some(index) = index {
                key = key.replacen(&format!(".{list}."), &format!(".{list}[{index}]."), 1);
                break;
            }
        }
    }
    Some(key)
}

pub(super) fn format_problem(
    code: &str,
    text: &str,
    message: &str,
    span: Option<std::ops::Range<usize>>,
    key: Option<String>,
) -> ConfigProblem {
    let line = span.as_ref().map(|range| line_at(text, range.start));
    let message = message.trim().trim_end_matches('.');
    let labelled = match line {
        Some(line) => {
            let snippet = text.lines().nth(line - 1).unwrap_or("").trim();
            if snippet.is_empty() {
                format!("Line {line}: {message}.")
            } else {
                format!("Line {line}, `{snippet}`: {message}.")
            }
        }
        None => format!("{message}."),
    };
    ConfigProblem {
        code: code.to_string(),
        message: labelled,
        line,
        key,
    }
}

pub(super) fn validate_shortcuts_document(
    document: &toml_edit::Document<String>,
    text: &str,
) -> Result<(), ConfigProblem> {
    let Some(shortcuts) = document
        .as_table()
        .get("shortcuts")
        .and_then(Item::as_table_like)
    else {
        return Ok(());
    };
    let mut seen = BTreeMap::new();
    for (raw_key, item) in shortcuts.iter() {
        let Some(command) = item.as_str() else {
            continue;
        };
        let span = shortcuts
            .get_key_value(raw_key)
            .and_then(|(key, _)| key.span().or_else(|| item.span()));
        let problem = |message: String| {
            format_problem(
                "config.invalid",
                text,
                &message,
                span.clone(),
                Some(format!("shortcuts.{raw_key}")),
            )
        };
        let canonical = crate::shortcuts::parse_key(raw_key)
            .map_err(|error| problem(format!("`{raw_key}` is not a shortcut key: {error}")))?
            .canonical();
        if let Some(previous) = seen.get(&canonical) {
            return Err(problem(format!(
                "`{raw_key}` and `{previous}` set the same shortcut `{canonical}`"
            )));
        }
        seen.insert(canonical, raw_key.to_string());
        crate::shortcuts::validate_entry(raw_key, command)
            .map_err(|error| problem(format!("`{command}` is not a shortcut action: {error}")))?;
    }
    Ok(())
}

pub(super) fn parse_config(
    text: &str,
) -> Result<(UserConfig, DocumentMut, Vec<ConfigProblem>), ConfigProblem> {
    let document = text
        .parse::<toml_edit::Document<String>>()
        .map_err(|error| {
            format_problem(
                "config.syntax",
                text,
                &error.message().replace('\n', " "),
                error.span(),
                None,
            )
        })?;
    validate_shortcuts_document(&document, text)?;
    let config: UserConfig = toml_edit::de::from_document(document.clone()).map_err(|error| {
        let message = error.message();
        let code = if message.starts_with("invalid type") {
            "config.type"
        } else {
            "config.invalid"
        };
        let span = error.span();
        format_problem(
            code,
            text,
            message,
            span.clone(),
            error_key(&document, span.as_ref()),
        )
    })?;
    let mut schema = UserConfig::default();
    // One sample entry gives each list its keys when the list is empty.
    schema.apps.excluded_apps.push(ExcludedApp::default());
    schema.apps.pinned_apps.push(ExcludedApp::default());
    schema.apps.hidden_apps.push(ExcludedApp::default());
    schema.outputs.priority.push(PriorityOutput {
        name: String::new(),
        id: Some(String::new()),
    });
    let schema = toml_edit::ser::to_document(&schema).map_err(ser_error)?;
    let mut warnings = Vec::new();
    warn_table(
        document.as_table(),
        schema.as_table(),
        text,
        "",
        &mut warnings,
    );
    Ok((config, document.into_mut(), warnings))
}

pub(super) fn warn_table(
    user: &dyn TableLike,
    schema: &dyn TableLike,
    text: &str,
    prefix: &str,
    warnings: &mut Vec<ConfigProblem>,
) {
    for (key, item) in user.iter() {
        let full = if prefix.is_empty() {
            key.to_string()
        } else {
            format!("{prefix}.{key}")
        };
        let line = user
            .get_key_value(key)
            .and_then(|(key, _)| key.span().or_else(|| item.span()))
            .map(|span| line_at(text, span.start));
        if prefix.is_empty() && key == "shortcuts" {
            continue;
        }
        match schema.get(key) {
            Some(schema_item) => warn_item(item, schema_item, text, &full, warnings),
            None => warnings.push(ConfigProblem::at(
                "config.unknown",
                full.clone(),
                line,
                format!("Unknown key `{full}` is kept but not used."),
            )),
        }
    }
}

pub(super) fn warn_item(
    item: &Item,
    schema: &Item,
    text: &str,
    prefix: &str,
    warnings: &mut Vec<ConfigProblem>,
) {
    if let (Some(user_table), Some(schema_table)) = (item.as_table_like(), schema.as_table_like()) {
        warn_table(user_table, schema_table, text, prefix, warnings);
        return;
    }
    let schema_entry = match schema {
        Item::Value(Value::Array(a)) => a
            .get(0)
            .and_then(Value::as_inline_table)
            .map(|t| t as &dyn TableLike),
        Item::ArrayOfTables(a) => a.get(0).map(|t| t as &dyn TableLike),
        _ => None,
    };
    let Some(schema_entry) = schema_entry else {
        return;
    };
    let entries: Vec<&dyn TableLike> = match item {
        Item::Value(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_inline_table)
            .map(|t| t as &dyn TableLike)
            .collect(),
        Item::ArrayOfTables(a) => a.iter().map(|t| t as &dyn TableLike).collect(),
        _ => Vec::new(),
    };
    for (index, entry) in entries.into_iter().enumerate() {
        warn_table(
            entry,
            schema_entry,
            text,
            &format!("{prefix}[{index}]"),
            warnings,
        );
    }
}

pub(super) fn parse_config_json(value: serde_json::Value) -> Result<UserConfig, ConfigProblem> {
    let document = toml_edit::ser::to_document(&value).map_err(ser_error)?;
    toml_edit::de::from_document(document).map_err(|error| {
        let rendered = error.to_string();
        let (message, key) = rendered
            .split_once("\nin `")
            .map(|(message, key)| (message.trim(), key.trim_end_matches('`')))
            .unwrap_or((error.message(), ""));
        if key.is_empty() {
            ConfigProblem::new("config.invalid", message)
        } else {
            ConfigProblem::at("config.invalid", key, None, format!("`{key}` {message}"))
        }
    })
}

pub(super) fn invalid_file(path: &Path, error: &ConfigProblem) -> ConfigProblem {
    ConfigProblem {
        code: "config.invalid".to_string(),
        message: format!(
            "Config file {}: {}. Fix it before changing settings; nothing was changed.",
            path.display(),
            error.message.trim_end_matches('.')
        ),
        line: error.line,
        key: error.key.clone(),
    }
}

pub(super) fn log_problem(path: &str, error: &ConfigProblem) {
    tracing::warn!("Neutrafi config {path}: {}", error.message);
}
