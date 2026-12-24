//! Report path, export and the report link and crash commands.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::host_commands::home_dir;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportPathSuggestion {
    pub path: String,
}

/// A suggested zip path for the report: `~/Documents/Neutrafi-report-<stamp>.zip`.
#[tauri::command]
pub fn diagnostics_report_path() -> ReportPathSuggestion {
    let folder = match home_dir() {
        Some(home) => {
            let documents = home.join("Documents");
            if documents.is_dir() {
                documents
            } else {
                home
            }
        }
        None => std::env::temp_dir(),
    };
    let stamp = iso_utc(unix_secs())
        .replace([':', '-'], "")
        .replace('T', "-");
    let stamp = stamp.trim_end_matches('Z');
    ReportPathSuggestion {
        path: folder
            .join(format!("Neutrafi-report-{stamp}.zip"))
            .to_string_lossy()
            .into_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    /// The zip file that was written.
    pub path: String,
    pub overall: String,
    /// Log files left out: not readable, or too much for GitHub's attachment limit.
    pub left_out: Vec<String>,
}

/// The report the bundle and the issue link describe. With no check run, a
/// short report with app and system details only.
pub(crate) fn current_report(
    app: &AppHandle,
    checks: &[CheckInput],
    redactor: &Redactor,
) -> Report {
    let info = app.package_info();
    let app_info = AppInfo {
        name: info.name.clone(),
        version: info.version.to_string(),
    };
    let generated_at = iso_utc(unix_secs());
    let ran = checks
        .iter()
        .any(|check| normalize_status(&check.status) != "notRun");
    if ran {
        return build_report(checks, app_info, system_info(), redactor, generated_at);
    }
    Report {
        schema: "neutrafi.report/1".to_string(),
        generated_at,
        app: app_info,
        system: system_info(),
        overall: "notRun".to_string(),
        checks: Vec::new(),
        dropouts: dropout_counters::status(),
    }
}

/// Write the report bundle (`Neutrafi-report-<stamp>.zip`) to the chosen path:
/// the report, logs, crash reports and system details. Nothing is uploaded.
#[tauri::command]
pub async fn diagnostics_export_report(
    app: AppHandle,
    path: String,
    checks: Vec<CheckInput>,
) -> Result<ExportResult, CommandError> {
    tauri::async_runtime::spawn_blocking(move || export_report(&app, &path, &checks))
        .await
        .map_err(|error| CommandError::internal(format!("report export failed: {error}")))?
}

/// Reads, redacts and packs every log, so never call it on the main thread.
fn export_report(
    app: &AppHandle,
    path: &str,
    checks: &[CheckInput],
) -> Result<ExportResult, CommandError> {
    let redactor = Redactor::from_environment();
    let dest = resolve_bundle_path(path, home_dir().as_deref().and_then(Path::to_str))?;
    let report = current_report(app, checks, &redactor);
    let markdown = render_markdown(&report);
    let json = serde_json::to_string_pretty(&report)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let generated_at = report.generated_at.clone();
    let parts = report_bundle::BundleParts {
        report_markdown: &markdown,
        report_json: &format!("{json}\n"),
        app: &report.app.version,
        os: &format!("{} {}", report.system.platform, report.system.os_version),
        arch: &report.system.arch,
        generated_at: &generated_at,
    };
    let outcome = report_bundle::write_bundle(
        &dest,
        &parts,
        &logging::current_log_dir(),
        &redactor,
        report_bundle::MAX_BUNDLE_BYTES,
    )
    .map_err(|error| CommandError::new("io", format!("could not write the report: {error}")))?;
    Ok(ExportResult {
        path: dest.display().to_string(),
        overall: report.overall,
        left_out: outcome.left_out,
    })
}

/// The GitHub bug report link, prefilled from the redacted report. It carries
/// the check table, never log lines.
#[tauri::command]
pub fn diagnostics_report_link(app: AppHandle, checks: Vec<CheckInput>) -> String {
    let redactor = Redactor::from_environment();
    let report = current_report(&app, &checks, &redactor);
    issue_link::bug_report_url(&report)
}

/// The newest crash report in the log folder, by file name. The window asks
/// once at start and shows its offer unless this file was already dealt with.
#[tauri::command]
pub fn diagnostics_pending_crash() -> Option<String> {
    report_bundle::newest_crash_report(&logging::current_log_dir())
}
