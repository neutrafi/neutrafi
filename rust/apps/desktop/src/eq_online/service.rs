//! Gate, fetch and parse. Every entry point checks the allowlist and the
//! opt-in switch first, so a command cannot reach the network for a source
//! that has not given permission.
use super::cache::{Cache, MAX_AGE};
use super::search::{parse_index, rank, Hit};
use super::Source;
use crate::CommandError;
use nf_headphone::eq_file::{self, EqImport};
use serde::Serialize;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);
/// Same cap as a file the user imports by hand.
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

/// Text over the network. Tests replace this with an in-memory copy.
pub trait Fetch {
    fn text(&self, url: &str) -> Result<String, String>;
}

pub struct HttpFetch;

impl Fetch for HttpFetch {
    fn text(&self, url: &str) -> Result<String, String> {
        // shortcut: reads the whole body before the size check; the sources
        // serve small text files, so a streamed cap is not needed yet.
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder().timeout(TIMEOUT).build()?;
            client
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
        })
        .map_err(|error| error.to_string())
    }
}

/// A fetched EQ file with its parse, shown in the import sheet before anything changes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineEq {
    pub name: String,
    pub text: String,
    pub preview: EqImport,
}

/// The source with `id`, if it is on the allowlist and search is on.
pub fn gate<'a>(
    sources: &'a [Source],
    enabled: bool,
    id: &str,
) -> Result<&'a Source, CommandError> {
    let source = sources
        .iter()
        .find(|source| source.id == id)
        .ok_or_else(|| {
            CommandError::new(
                "eq.online.not_allowed",
                "this source has not given permission to share its measurements",
            )
        })?;
    if !enabled {
        return Err(CommandError::new(
            "eq.online.off",
            "online headphone search is off",
        ));
    }
    Ok(source)
}

pub fn search(
    sources: &[Source],
    enabled: bool,
    fetch: &dyn Fetch,
    cache: &Cache,
    id: &str,
    query: &str,
) -> Result<Vec<Hit>, CommandError> {
    let source = gate(sources, enabled, id)?;
    let text = load(
        cache,
        &format!("index:{}", source.id),
        source.index_url,
        fetch,
        |text| {
            parse_index(text)
                .map(|_| ())
                .map_err(|message| CommandError::new("eq.online.index", message))
        },
    )?;
    let hits =
        parse_index(&text).map_err(|message| CommandError::new("eq.online.index", message))?;
    Ok(rank(&hits, query))
}

pub fn fetch_eq(
    sources: &[Source],
    enabled: bool,
    fetch: &dyn Fetch,
    cache: &Cache,
    id: &str,
    url: &str,
    name: &str,
) -> Result<OnlineEq, CommandError> {
    let source = gate(sources, enabled, id)?;
    if origin(url) != origin(source.index_url) {
        return Err(CommandError::new(
            "eq.online.bad_url",
            "that file is not on this source's site",
        ));
    }
    let text = load(cache, &format!("file:{url}"), url, fetch, |text| {
        eq_file::import_eq_text(text, &format!("{name}.txt"))
            .map(|_| ())
            .map_err(Into::into)
    })?;
    // Same parser as a file the user imports by hand.
    let preview = eq_file::import_eq_text(&text, &format!("{name}.txt"))?;
    Ok(OnlineEq {
        name: name.to_string(),
        text,
        preview,
    })
}

/// A fresh saved copy, else the network, else any saved copy when offline.
/// Only text that passes `check` is saved.
fn load(
    cache: &Cache,
    key: &str,
    url: &str,
    fetch: &dyn Fetch,
    check: impl Fn(&str) -> Result<(), CommandError>,
) -> Result<String, CommandError> {
    if let Some(text) = cache.read(key, Some(MAX_AGE)) {
        if check(&text).is_ok() {
            return Ok(text);
        }
    }
    match fetch.text(url) {
        Ok(text) => {
            if text.len() > MAX_FILE_BYTES {
                return Err(CommandError::new(
                    "eq.online.too_large",
                    "the file is too large to be an EQ file (over 2 MB)",
                ));
            }
            check(&text)?;
            // A failed save only means the next search asks the source again.
            let _ = cache.write(key, &text);
            Ok(text)
        }
        Err(error) => cache
            .read(key, None)
            .filter(|text| check(text).is_ok())
            .ok_or_else(|| {
                CommandError::new(
                    "eq.online.offline",
                    format!("could not reach the source ({error}), and no saved copy is on this computer"),
                )
            }),
    }
}

/// `scheme://host`, so a file is only taken from the source's own site.
fn origin(url: &str) -> &str {
    let start = url.find("://").map_or(0, |index| index + 3);
    let end = url[start..]
        .find('/')
        .map_or(url.len(), |index| start + index);
    &url[..end]
}
