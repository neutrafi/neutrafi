//! The GitHub bug report link. It opens the bug report form prefilled from the
//! redacted hardware-check report: app version, system, the overall status and
//! the check table. Log lines never go into the link. The user attaches the
//! report zip to the issue by hand.

use crate::diagnostics_commands::{Report, ReportCheck};
use nf_profile::SOURCE_URL;
use serde_json::Value;

/// Longest link the app builds. Shorter links paste reliably everywhere.
pub const MAX_URL_LEN: usize = 8000;
const TEMPLATE: &str = "bug_report.yml";
const SHORTENED: &str =
    "Some checks are left out of this link to keep it short. The attached report has every check.";

/// The prefilled bug report link for `report`, at most [`MAX_URL_LEN`] bytes.
pub fn bug_report_url(report: &Report) -> String {
    let rows: Vec<String> = report.checks.iter().map(table_row).collect();
    let mut shown = rows.len();
    loop {
        let note = (shown < rows.len()).then_some(SHORTENED);
        let body = body_text(report, &rows[..shown], note);
        let link = link_with(report, &body);
        // With no rows left the header alone is far below the cap: `short` bounds its fields.
        if link.len() <= MAX_URL_LEN || shown == 0 {
            return link;
        }
        shown -= 1;
    }
}

/// Header fields are cut to 200 characters, so the header never nears the cap.
fn short(text: &str) -> String {
    text.chars().take(200).collect()
}

fn link_with(report: &Report, body: &str) -> String {
    let fields = [
        ("template", TEMPLATE.to_string()),
        ("component", "Desktop app".to_string()),
        ("version", short(&report.app.version)),
        (
            "platform",
            short(&format!(
                "{} {}, {}",
                report.system.platform, report.system.os_version, report.system.arch
            )),
        ),
        ("logs", body.to_string()),
    ];
    let query: Vec<String> = fields
        .iter()
        .map(|(key, value)| format!("{key}={}", encode(value)))
        .collect();
    format!("{SOURCE_URL}/issues/new?{}", query.join("&"))
}

/// The text for the form's diagnostics box: overall status, the check table
/// and a line that says what to attach.
fn body_text(report: &Report, rows: &[String], note: Option<&str>) -> String {
    let overall = if report.checks.is_empty() {
        "not run".to_string()
    } else {
        report.overall.clone()
    };
    let mut out = format!(
        "Hardware check: {overall}\nApp: Neutrafi {}. OS: {}.\n",
        short(&report.app.version),
        short(&format!(
            "{} {}, {}",
            report.system.platform, report.system.os_version, report.system.arch
        ))
    );
    if report.checks.is_empty() {
        out.push_str("No hardware check was run before this report was made.\n");
    } else {
        out.push_str("\n| Check | Result | Summary |\n| --- | --- | --- |\n");
        for row in rows {
            out.push_str(row);
            out.push('\n');
        }
        if let Some(note) = note {
            out.push_str(&format!("\n{note}\n"));
        }
    }
    out.push_str(
        "\nAttach the report zip saved from Settings › Diagnostics › Export report. Nothing was uploaded.\n",
    );
    out
}

fn table_row(check: &ReportCheck) -> String {
    let mut summary = check.summary.clone();
    // Device names are part of the report on purpose; the details are already redacted.
    let names: Vec<&str> = check
        .details
        .get("devices")
        .and_then(Value::as_array)
        .map(|devices| {
            devices
                .iter()
                .filter_map(|device| device.get("name")?.as_str())
                .collect()
        })
        .unwrap_or_default();
    if !names.is_empty() {
        summary.push_str(&format!(" Devices: {}.", names.join(", ")));
    }
    format!(
        "| {} | {} | {} |",
        cell(&check.title),
        status_text(&check.status),
        cell(&summary)
    )
}

fn status_text(status: &str) -> &'static str {
    match status {
        "pass" => "Pass",
        "fail" => "Fail",
        "skipped" => "Skipped",
        _ => "Not run",
    }
}

/// One Markdown table cell: no line breaks, no bare pipes.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

/// Percent-encode everything except the unreserved characters.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics_commands::{AppInfo, SystemInfo};
    use serde_json::json;

    fn report(checks: Vec<ReportCheck>, overall: &str) -> Report {
        Report {
            schema: "neutrafi.hardware-check/1".to_string(),
            generated_at: "2026-12-19T10:00:00Z".to_string(),
            app: AppInfo {
                name: "neutrafi".to_string(),
                version: "0.1.0".to_string(),
            },
            system: SystemInfo {
                platform: "Linux".to_string(),
                os_version: "Arch Linux".to_string(),
                arch: "x86_64".to_string(),
            },
            overall: overall.to_string(),
            checks,
            dropouts: crate::dropout_counters::status(),
        }
    }

    fn check(id: &str, summary: &str, details: Value) -> ReportCheck {
        ReportCheck {
            id: id.to_string(),
            title: format!("Check {id}"),
            status: "pass".to_string(),
            summary: summary.to_string(),
            answer: None,
            details,
        }
    }

    fn decode(link: &str) -> String {
        // Undo `encode` for the checks below; `+` never appears in our output.
        let mut out = Vec::new();
        let bytes = link.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).expect("hex");
                out.push(u8::from_str_radix(hex, 16).expect("byte"));
                index += 3;
            } else {
                out.push(bytes[index]);
                index += 1;
            }
        }
        String::from_utf8(out).expect("utf8")
    }

    #[test]
    fn encodes_reserved_characters_spaces_and_unicode() {
        assert_eq!(
            encode("a b&c=d\n|é/?#%"),
            "a%20b%26c%3Dd%0A%7C%C3%A9%2F%3F%23%25"
        );
        assert_eq!(encode("Az09-_.~"), "Az09-_.~");
    }

    #[test]
    fn link_opens_the_bug_form_with_system_fields() {
        let link = bug_report_url(&report(
            vec![check("devices", "1 output and 0 input devices.", json!({}))],
            "pass",
        ));
        assert!(link.starts_with(
            "https://github.com/neutrafi/neutrafi/issues/new?template=bug_report.yml&component=Desktop%20app&version=0.1.0&platform=Linux%20Arch%20Linux%2C%20x86_64&logs="
        ));
        let body = decode(&link);
        assert!(body.contains("Hardware check: pass"), "{body}");
        assert!(
            body.contains("| Check devices | Pass | 1 output and 0 input devices. |"),
            "{body}"
        );
        assert!(body.contains("Attach the report zip"), "{body}");
    }

    #[test]
    fn device_names_are_listed_and_pipes_are_escaped() {
        let link = bug_report_url(&report(
            vec![check(
                "devices",
                "a | b\nline",
                json!({ "devices": [{ "name": "Desk speakers" }, { "name": "UMIK-1" }] }),
            )],
            "pass",
        ));
        let body = decode(&link);
        assert!(
            body.contains("a \\| b line Devices: Desk speakers, UMIK-1."),
            "{body}"
        );
    }

    #[test]
    fn no_check_run_says_so_and_has_no_table() {
        let link = bug_report_url(&report(Vec::new(), "notRun"));
        let body = decode(&link);
        assert!(body.contains("Hardware check: not run"), "{body}");
        assert!(!body.contains("| Check |"), "{body}");
    }

    #[test]
    fn long_tables_are_shortened_under_the_cap() {
        let long = "x".repeat(3_000);
        let checks = (0..7)
            .map(|index| check(&format!("c{index}"), &long, json!({})))
            .collect();
        let link = bug_report_url(&report(checks, "pass"));
        assert!(link.len() <= MAX_URL_LEN, "{}", link.len());
        assert!(decode(&link).contains("left out of this link"));
    }

    #[test]
    fn a_huge_header_field_is_cut_but_still_capped() {
        let mut big = report(Vec::new(), "fail");
        big.system.os_version = "y".repeat(12_000);
        let link = bug_report_url(&big);
        assert!(link.len() <= MAX_URL_LEN, "{}", link.len());
        assert!(link.starts_with("https://github.com/neutrafi/neutrafi/issues/new?"));
    }
}
