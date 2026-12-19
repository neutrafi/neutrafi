//! Tauri commands for online EQ search. Each one refuses a source that is
//! not on `ALLOWED_SOURCES`, whatever the UI sends.
use super::{fetch_eq, search, Cache, Hit, HttpFetch, OnlineEq, SourceInfo, ALLOWED_SOURCES};
use crate::{config, offload, CommandError};
use tauri::{AppHandle, Manager};

fn cache(app: &AppHandle) -> Result<Cache, CommandError> {
    let root = app
        .path()
        .app_cache_dir()
        .map_err(|error| CommandError::internal(format!("no cache folder: {error}")))?;
    Ok(Cache::new(root.join("eq-online")))
}

fn online_search_on(app: &AppHandle) -> bool {
    config::manager(app).config().eq.online_search
}

/// Every source on the allowlist. Empty until a source gives permission.
#[tauri::command]
pub fn eq_online_sources() -> Vec<SourceInfo> {
    ALLOWED_SOURCES
        .iter()
        .map(|source| SourceInfo::of(source, true))
        .collect()
}

#[tauri::command]
pub async fn eq_online_search(
    app: AppHandle,
    source_id: String,
    query: String,
) -> Result<Vec<Hit>, CommandError> {
    let enabled = online_search_on(&app);
    let cache = cache(&app)?;
    offload(move || {
        search(
            ALLOWED_SOURCES,
            enabled,
            &HttpFetch,
            &cache,
            &source_id,
            &query,
        )
    })
    .await
}

/// Fetch one file from a search result and parse it. Changes nothing: the
/// import sheet shows the preview and imports only when the user presses Import.
#[tauri::command]
pub async fn eq_online_fetch(
    app: AppHandle,
    source_id: String,
    url: String,
    name: String,
) -> Result<OnlineEq, CommandError> {
    let enabled = online_search_on(&app);
    let cache = cache(&app)?;
    offload(move || {
        fetch_eq(
            ALLOWED_SOURCES,
            enabled,
            &HttpFetch,
            &cache,
            &source_id,
            &url,
            &name,
        )
    })
    .await
}
