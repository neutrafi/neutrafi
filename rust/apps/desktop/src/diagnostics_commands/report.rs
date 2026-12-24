//! Diagnostics report: sanitizing, status roll-up and Markdown rendering.

#[allow(clippy::wildcard_imports)]
use super::*;

// ---------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------

/// Identifiers of the app and host the report describes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    /// `macOS`, `Linux` or `Windows`.
    pub platform: String,
    /// `15.4` on macOS, the PRETTY_NAME on Linux, `11 24H2 (build 26100)` on Windows.
    pub os_version: String,
    pub arch: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportCheck {
    pub id: String,
    pub title: String,
    pub status: String,
    pub summary: String,
    pub answer: Option<String>,
    pub details: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub schema: String,
    pub generated_at: String,
    pub app: AppInfo,
    pub system: SystemInfo,
    pub overall: String,
    pub checks: Vec<ReportCheck>,
    pub dropouts: DropoutStatus,
}

/// Keys that never reach a report: identifiers, pairing material, serials, and
/// the apps that played while one app was checked.
pub(crate) fn is_private_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.contains("serial")
        || matches!(
            key.as_str(),
            "uid"
                | "handle"
                | "token"
                | "secret"
                | "password"
                | "code"
                | "uri"
                | "pairing"
                | "candidates"
        )
}

pub(crate) fn sanitize_value(value: &Value, redactor: &Redactor) -> Value {
    match value {
        Value::String(text) => Value::String(redactor.apply(text)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| sanitize_value(item, redactor))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !is_private_key(key))
                .map(|(key, item)| (key.clone(), sanitize_value(item, redactor)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub(crate) fn normalize_status(status: &str) -> &'static str {
    STATUSES
        .iter()
        .copied()
        .find(|known| *known == status)
        .unwrap_or("notRun")
}

/// `fail` if any check failed, `pass` only when every check passed, and
/// `incomplete` otherwise (skipped or not run checks).
pub fn overall_status(statuses: &[&str]) -> &'static str {
    if statuses.contains(&"fail") {
        "fail"
    } else if !statuses.is_empty() && statuses.iter().all(|status| *status == "pass") {
        "pass"
    } else {
        "incomplete"
    }
}

pub(crate) fn build_report(
    checks: &[CheckInput],
    app: AppInfo,
    system: SystemInfo,
    redactor: &Redactor,
    generated_at: String,
) -> Report {
    let rows: Vec<ReportCheck> = checks
        .iter()
        .map(|check| ReportCheck {
            id: check.id.clone(),
            title: check.title.clone(),
            status: normalize_status(&check.status).to_string(),
            summary: redactor.apply(&check.summary),
            answer: check.answer.as_deref().map(|answer| redactor.apply(answer)),
            details: sanitize_value(&check.details, redactor),
        })
        .collect();
    let statuses: Vec<&str> = rows.iter().map(|row| row.status.as_str()).collect();
    Report {
        schema: "neutrafi.hardware-check/1".to_string(),
        generated_at,
        app,
        system,
        overall: overall_status(&statuses).to_string(),
        checks: rows,
        dropouts: dropout_counters::status(),
    }
}

/// One line for the report: the counts, or why they are missing.
fn dropouts_label(dropouts: &DropoutStatus) -> String {
    match dropouts.counts {
        Some(counts) => counts.to_string(),
        None => "not available on this platform".to_string(),
    }
}

fn status_label(status: &str) -> &'static str {
    match status {
        "pass" => "PASS",
        "fail" => "FAIL",
        "skipped" => "SKIPPED",
        _ => "NOT RUN",
    }
}

pub(crate) fn render_markdown(report: &Report) -> String {
    let mut out = String::new();
    if report.checks.is_empty() {
        out.push_str("# Neutrafi report\n\n");
    } else {
        out.push_str("# Neutrafi hardware check\n\n");
    }
    out.push_str(&format!("- Generated: {}\n", report.generated_at));
    out.push_str(&format!(
        "- App: {} {}\n",
        report.app.name, report.app.version
    ));
    out.push_str(&format!(
        "- OS: {} {}, {}\n",
        report.system.platform, report.system.os_version, report.system.arch
    ));
    out.push_str(&format!("- Overall: {}\n", report.overall));
    out.push_str(&format!(
        "- Audio dropouts since launch: {}\n\n",
        dropouts_label(&report.dropouts)
    ));
    out.push_str("Local report. Nothing was uploaded. The home folder appears as `~`.\n");
    if report.checks.is_empty() {
        out.push_str("\nNo hardware check was run before this report was saved.\n");
    }
    for check in &report.checks {
        out.push_str(&format!(
            "\n## {} - {}\n\n",
            check.title,
            status_label(&check.status)
        ));
        out.push_str(&format!("{}\n", check.summary));
        if let Some(answer) = &check.answer {
            out.push_str(&format!("\nUser observation: {answer}\n"));
        }
        if !check.details.is_null() {
            let raw = serde_json::to_string_pretty(&check.details).unwrap_or_default();
            out.push_str("\n<details>\n<summary>Raw details</summary>\n\n```json\n");
            out.push_str(&raw);
            out.push_str("\n```\n\n</details>\n");
        }
    }
    out
}
