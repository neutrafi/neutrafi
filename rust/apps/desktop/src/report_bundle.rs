//! The report bundle: one zip with the hardware-check report, the rolling log
//! files, crash reports and a short system summary.
//!
//! The zip is written only to the path the user picked. Every text file goes
//! through the redactor again, logs included, as a second line of defence. When
//! the logs would push the zip past GitHub's attachment limit, the oldest log
//! files are left out and `system.txt` names them.

use crate::logging::{is_log_folder_file, CRASH_FILE_PREFIX};
use crate::redact::{redact_log_line, Redactor};
use std::fs;
use std::io::{self, Cursor, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// GitHub accepts issue attachments up to 25 MiB.
pub const MAX_BUNDLE_BYTES: u64 = 25 * 1024 * 1024;
/// The newest crash report in the log folder, by modification time.
pub fn newest_crash_report(dir: &Path) -> Option<String> {
    collect_logs(dir)
        .into_iter()
        .find(|file| file.crash)
        .map(|file| file.name)
}

/// Text the bundle writes besides the log files.
pub struct BundleParts<'a> {
    pub report_markdown: &'a str,
    pub report_json: &'a str,
    pub app: &'a str,
    pub os: &'a str,
    pub arch: &'a str,
    pub generated_at: &'a str,
}

/// What the bundle left out, so the caller can tell the user.
#[derive(Debug, PartialEq, Eq)]
pub struct BundleOutcome {
    pub left_out: Vec<String>,
    pub bytes: u64,
}

struct LogFile {
    name: String,
    path: std::path::PathBuf,
    modified: SystemTime,
    crash: bool,
}

/// Matching files in `dir`, newest first. A missing folder holds no logs.
fn collect_logs(dir: &Path) -> Vec<LogFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<LogFile> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().ok()?;
            (is_log_folder_file(&name) && meta.is_file()).then(|| LogFile {
                crash: name.starts_with(CRASH_FILE_PREFIX),
                modified: meta.modified().unwrap_or(UNIX_EPOCH),
                path: entry.path(),
                name,
            })
        })
        .collect();
    found.sort_by(|left, right| {
        right
            .modified
            .cmp(&left.modified)
            .then_with(|| right.name.cmp(&left.name))
    });
    found
}

/// Redact a text file line by line, keeping its line breaks.
pub fn redact_text(redactor: &Redactor, text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| redact_log_line(redactor, line))
        .collect()
}

fn system_text(parts: &BundleParts<'_>, unread: &[String], left_out: &[String]) -> String {
    let mut out = format!(
        "Neutrafi report bundle\nApp: Neutrafi {}\nOS: {}\nArchitecture: {}\nGenerated: {}\n",
        parts.app, parts.os, parts.arch, parts.generated_at
    );
    if unread.is_empty() && left_out.is_empty() {
        out.push_str("Logs left out: none\n");
    }
    if !unread.is_empty() {
        out.push_str(&format!(
            "Logs left out because they could not be read: {}\n",
            unread.join(", ")
        ));
    }
    if !left_out.is_empty() {
        out.push_str(&format!(
            "Logs left out to keep the zip under 25 MB (the newest logs are kept): {}\n",
            left_out.join(", ")
        ));
    }
    out
}

fn build_zip(entries: &[(String, Vec<u8>)]) -> io::Result<Vec<u8>> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(name.as_str(), options)
            .map_err(|error| io::Error::other(error.to_string()))?;
        writer.write_all(bytes)?;
    }
    let cursor = writer
        .finish()
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(cursor.into_inner())
}

/// Write the bundle to `dest`. `max_bytes` caps the zip; the newest logs are
/// kept and the oldest dropped first. Crash reports and the report are never
/// dropped for their size. A file that cannot be read is left out.
pub fn write_bundle(
    dest: &Path,
    parts: &BundleParts<'_>,
    log_dir: &Path,
    redactor: &Redactor,
    max_bytes: u64,
) -> io::Result<BundleOutcome> {
    let mut logs: Vec<(String, Vec<u8>, bool)> = Vec::new();
    let mut unread: Vec<String> = Vec::new();
    for file in collect_logs(log_dir) {
        let bytes = match fs::read(&file.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!("Could not add {} to the report: {error}", file.name);
                unread.push(file.name);
                continue;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        logs.push((
            file.name,
            redact_text(redactor, &text).into_bytes(),
            file.crash,
        ));
    }
    let report_md = redact_text(redactor, parts.report_markdown);
    let report_json = redact_text(redactor, parts.report_json);
    let mut left_out: Vec<String> = Vec::new();
    loop {
        let mut entries = vec![
            ("report.md".to_string(), report_md.clone().into_bytes()),
            ("report.json".to_string(), report_json.clone().into_bytes()),
            (
                "system.txt".to_string(),
                redact_text(redactor, &system_text(parts, &unread, &left_out)).into_bytes(),
            ),
        ];
        entries.extend(
            logs.iter()
                .map(|(name, bytes, _)| (name.clone(), bytes.clone())),
        );
        let zipped = build_zip(&entries)?;
        if zipped.len() as u64 <= max_bytes {
            fs::write(dest, &zipped)?;
            unread.append(&mut left_out);
            return Ok(BundleOutcome {
                left_out: unread,
                bytes: zipped.len() as u64,
            });
        }
        // Drop the oldest log that is still in the bundle.
        let Some(index) = logs.iter().rposition(|(_, _, crash)| !crash) else {
            return Err(io::Error::other(
                "the report is larger than 25 MB even without logs",
            ));
        };
        let (name, _, _) = logs.remove(index);
        left_out.push(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use zip::ZipArchive;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("neutrafi-bundle-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test dir");
        dir
    }

    fn write_aged(dir: &Path, name: &str, bytes: &[u8], age_hours: u64) {
        let path = dir.join(name);
        fs::write(&path, bytes).expect("write file");
        let modified = SystemTime::now() - Duration::from_secs(age_hours * 3600);
        fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(modified))
            .expect("set mtime");
    }

    /// Pseudo-random text lines: valid UTF-8 that deflate shrinks only a little.
    fn noise_text(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed.max(1);
        (0..len)
            .map(|index| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                if index % 80 == 79 {
                    b'\n'
                } else {
                    b'a' + ((state >> 24) % 26) as u8
                }
            })
            .collect()
    }

    fn parts() -> BundleParts<'static> {
        BundleParts {
            report_markdown: "# Neutrafi hardware check\n- Home: /home/tester/music\n",
            report_json: "{\"schema\":\"neutrafi.hardware-check/1\"}\n",
            app: "0.1.0",
            os: "Linux Arch Linux",
            arch: "x86_64",
            generated_at: "2026-12-19T10:00:00Z",
        }
    }

    fn entry_names(zip_path: &Path) -> Vec<String> {
        let file = fs::File::open(zip_path).expect("open zip");
        let mut archive = ZipArchive::new(file).expect("read zip");
        let mut names: Vec<String> = (0..archive.len())
            .map(|index| {
                archive
                    .by_index(index)
                    .expect("entry")
                    .name()
                    .expect("name")
                    .to_string()
            })
            .collect();
        names.sort();
        names
    }

    fn read_entry(zip_path: &Path, wanted: &str) -> String {
        let file = fs::File::open(zip_path).expect("open zip");
        let mut archive = ZipArchive::new(file).expect("read zip");
        let mut entry = archive.by_name(wanted).expect("entry exists");
        let mut text = String::new();
        std::io::Read::read_to_string(&mut entry, &mut text).expect("read entry");
        text
    }

    #[test]
    fn bundles_only_logs_crashes_and_phone_logs() {
        assert!(is_log_folder_file("neutrafi.log.2026-12-19"));
        assert!(is_log_folder_file("phone.log.2026-12-19"));
        assert!(is_log_folder_file("crash-20261219-100000.txt"));
        assert!(!is_log_folder_file("crash-notes.md"));
        assert!(!is_log_folder_file("config.toml"));

        let logs = temp_dir("names");
        write_aged(&logs, "neutrafi.log.2026-12-19", b"ok\n", 1);
        write_aged(&logs, "crash-20261219-100000.txt", b"boom\n", 2);
        write_aged(&logs, "phone.log.2026-12-19", b"phone\n", 3);
        write_aged(&logs, "profile.json", b"{}", 1);
        let out = temp_dir("names-out");
        let zip = out.join("report.zip");
        let outcome = write_bundle(
            &zip,
            &parts(),
            &logs,
            &Redactor::new(None, None),
            MAX_BUNDLE_BYTES,
        )
        .expect("bundle");

        assert_eq!(
            entry_names(&zip),
            vec![
                "crash-20261219-100000.txt",
                "neutrafi.log.2026-12-19",
                "phone.log.2026-12-19",
                "report.json",
                "report.md",
                "system.txt",
            ]
        );
        assert!(outcome.left_out.is_empty());
        assert_eq!(outcome.bytes, fs::metadata(&zip).expect("zip").len());
        let _ = fs::remove_dir_all(&logs);
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn redacts_every_text_entry_again() {
        let logs = temp_dir("redact");
        write_aged(
            &logs,
            "neutrafi.log.2026-12-19",
            b"opened /home/tester/music.wav for tester (tester@example.com)\n",
            1,
        );
        let out = temp_dir("redact-out");
        let zip = out.join("report.zip");
        let redactor = Redactor::new(Some("/home/tester"), Some("tester"));
        write_bundle(&zip, &parts(), &logs, &redactor, MAX_BUNDLE_BYTES).expect("bundle");

        let log = read_entry(&zip, "neutrafi.log.2026-12-19");
        assert!(log.contains("~/music.wav"), "{log}");
        assert!(!log.contains("tester"), "{log}");
        let md = read_entry(&zip, "report.md");
        assert!(md.contains("~/music"), "{md}");
        assert!(!md.contains("/home/tester"), "{md}");
        let _ = fs::remove_dir_all(&logs);
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn size_cap_drops_the_oldest_logs_and_says_so() {
        let names = [
            "neutrafi.log.2026-12-15",
            "neutrafi.log.2026-12-16",
            "neutrafi.log.2026-12-17",
            "neutrafi.log.2026-12-18",
        ];
        let ages = [80, 56, 32, 8];
        let newest_only = temp_dir("cap-newest");
        write_aged(&newest_only, names[3], &noise_text(40_000, 4), ages[3]);
        let newest_zip =
            std::env::temp_dir().join(format!("neutrafi-cap-{}-one.zip", std::process::id()));
        let one = write_bundle(
            &newest_zip,
            &parts(),
            &newest_only,
            &Redactor::new(None, None),
            u64::MAX,
        )
        .expect("one log");

        let logs = temp_dir("cap");
        for (index, name) in names.iter().enumerate() {
            write_aged(
                &logs,
                name,
                &noise_text(40_000, index as u64 + 1),
                ages[index],
            );
        }
        let out = temp_dir("cap-out");
        let zip = out.join("report.zip");
        // Room for the newest log and the system text, but not a second log.
        let cap = one.bytes + 2_000;
        let outcome =
            write_bundle(&zip, &parts(), &logs, &Redactor::new(None, None), cap).expect("bundle");

        assert_eq!(
            outcome.left_out,
            vec![
                "neutrafi.log.2026-12-15",
                "neutrafi.log.2026-12-16",
                "neutrafi.log.2026-12-17"
            ]
        );
        assert!(outcome.bytes <= cap);
        let names_in_zip = entry_names(&zip);
        assert!(names_in_zip.contains(&"neutrafi.log.2026-12-18".to_string()));
        assert!(!names_in_zip.contains(&"neutrafi.log.2026-12-17".to_string()));
        let system = read_entry(&zip, "system.txt");
        assert!(
            system.contains(
                "neutrafi.log.2026-12-15, neutrafi.log.2026-12-16, neutrafi.log.2026-12-17"
            ),
            "{system}"
        );
        let _ = fs::remove_file(&newest_zip);
        let _ = fs::remove_dir_all(&newest_only);
        let _ = fs::remove_dir_all(&logs);
        let _ = fs::remove_dir_all(&out);
    }

    #[cfg(unix)]
    #[test]
    fn a_log_that_cannot_be_read_is_left_out_and_named() {
        use std::os::unix::fs::PermissionsExt;
        let logs = temp_dir("unread");
        write_aged(&logs, "neutrafi.log.2026-12-18", b"locked\n", 24);
        write_aged(&logs, "neutrafi.log.2026-12-19", b"ok\n", 1);
        let locked = logs.join("neutrafi.log.2026-12-18");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock the log");
        let out = temp_dir("unread-out");
        let zip = out.join("report.zip");
        let redactor = Redactor::new(None, None);
        let outcome =
            write_bundle(&zip, &parts(), &logs, &redactor, MAX_BUNDLE_BYTES).expect("bundle");

        assert_eq!(outcome.left_out, vec!["neutrafi.log.2026-12-18"]);
        assert_eq!(
            entry_names(&zip),
            vec![
                "neutrafi.log.2026-12-19",
                "report.json",
                "report.md",
                "system.txt"
            ]
        );
        let system = read_entry(&zip, "system.txt");
        assert!(
            system.contains("could not be read: neutrafi.log.2026-12-18\n"),
            "{system}"
        );
        assert!(!system.contains("25 MB"), "{system}");
        let _ = fs::remove_dir_all(&logs);
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn missing_log_folder_still_writes_the_report() {
        let out = temp_dir("missing-out");
        let zip = out.join("report.zip");
        let missing = out.join("no-such-logs");
        let outcome = write_bundle(
            &zip,
            &parts(),
            &missing,
            &Redactor::new(None, None),
            MAX_BUNDLE_BYTES,
        )
        .expect("bundle");
        assert!(outcome.left_out.is_empty());
        assert_eq!(
            entry_names(&zip),
            vec!["report.json", "report.md", "system.txt"]
        );
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn newest_crash_report_is_the_newest_by_mtime() {
        let logs = temp_dir("crash-pick");
        assert_eq!(newest_crash_report(&logs), None);
        write_aged(&logs, "crash-20261201-000000.txt", b"old\n", 100);
        write_aged(&logs, "crash-20261218-000000.txt", b"new\n", 2);
        write_aged(&logs, "neutrafi.log.2026-12-19", b"log\n", 1);
        assert_eq!(
            newest_crash_report(&logs).as_deref(),
            Some("crash-20261218-000000.txt")
        );
        let _ = fs::remove_dir_all(&logs);
    }
}
