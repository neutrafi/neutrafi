//! Phone-survey links: the minimal record that lets a paired phone reconnect to
//! a room survey after the desktop restarts.
//!
//! One `link.json` sits beside each survey's recordings, at
//! `<app data>/surveys/<survey id>/link.json`. It holds identifiers and layout
//! only: the survey id, the draft id the wizard knows it by, the sweep settings,
//! the desktop certificate pin the phone trusted, the paired device ids and the
//! point ids already captured. It never holds a pairing token, a session token
//! or any key material, and nothing in it is logged.
//!
//! A link expires [`LINK_TTL_MS`] after its last change, the same thirty-day
//! horizon the saved recordings keep. An expired or re-keyed link is refused
//! with a [`LinkError`] whose text is shown to the user.

use crate::survey_session::SweepSettings;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// File name of a survey's link record.
pub const LINK_FILE: &str = "link.json";
/// How long a link stays resumable after its last change.
pub const LINK_TTL_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// Persisted phone-survey association. Identifiers only; see the module docs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyLink {
    /// Desktop survey id (`srv_…`), also the recordings directory name.
    pub survey_id: String,
    /// Wizard draft the phone survey was started from, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_id: Option<String>,
    /// Display name shown on the phone and the desktop.
    pub name: String,
    /// Number of positions in the survey.
    pub point_count: usize,
    /// Sweep the phone records and the desktop deconvolves.
    pub sweep: SweepSettings,
    /// SHA-256 pin (`sha256:<hex>`) of the desktop certificate the phone trusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_pin: Option<String>,
    /// Paired phones that have joined this survey.
    #[serde(default)]
    pub paired_device_ids: Vec<String>,
    /// Point ids whose recordings are stored on the desktop.
    #[serde(default)]
    pub captured_point_ids: Vec<String>,
    /// Unix milliseconds when the survey started.
    pub created_at_ms: u64,
    /// Unix milliseconds of the last change; drives expiry.
    pub updated_at_ms: u64,
}

/// Why a link cannot be resumed. The display text is user-facing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// The link has not changed for thirty days.
    #[error(
        "This survey's phone pairing expired after 30 days. Pair the phone again with Remote from the calibration survey."
    )]
    Expired,
    /// The desktop certificate was regenerated, so the phone's pin no longer matches.
    #[error(
        "This desktop's certificate changed since the phone was paired. Pair the phone again in Remote."
    )]
    PinChanged,
}

impl SurveyLink {
    /// Start a link for a new survey.
    pub fn new(
        survey_id: impl Into<String>,
        name: impl Into<String>,
        point_count: usize,
        sweep: SweepSettings,
        now_ms: u64,
    ) -> Self {
        Self {
            survey_id: survey_id.into(),
            draft_id: None,
            name: name.into(),
            point_count,
            sweep,
            desktop_pin: None,
            paired_device_ids: Vec::new(),
            captured_point_ids: Vec::new(),
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        }
    }

    /// Whether the link has not changed within the retention window.
    pub fn expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.updated_at_ms) > LINK_TTL_MS
    }

    /// Whether `device_id` has joined this survey before.
    pub fn is_paired_to(&self, device_id: &str) -> bool {
        self.paired_device_ids.iter().any(|id| id == device_id)
    }

    /// Whether every point has a stored recording.
    pub fn completed(&self) -> bool {
        self.point_count > 0 && self.captured_point_ids.len() >= self.point_count
    }

    /// Refuse expired links and links bound to a different desktop identity.
    pub fn check_resumable(&self, now_ms: u64, desktop_pin: &str) -> Result<(), LinkError> {
        if self.expired(now_ms) {
            return Err(LinkError::Expired);
        }
        if self
            .desktop_pin
            .as_deref()
            .is_some_and(|pin| pin != desktop_pin)
        {
            return Err(LinkError::PinChanged);
        }
        Ok(())
    }

    /// Record that `device_id` joined. Returns `false` when it was already paired.
    pub fn bind_device(&mut self, device_id: &str, now_ms: u64) -> bool {
        self.updated_at_ms = now_ms;
        if self.is_paired_to(device_id) {
            return false;
        }
        self.paired_device_ids.push(device_id.to_string());
        true
    }

    /// Record a stored recording for `point_id`.
    pub fn mark_captured(&mut self, point_id: &str, now_ms: u64) {
        self.updated_at_ms = now_ms;
        if !self.captured_point_ids.iter().any(|id| id == point_id) {
            self.captured_point_ids.push(point_id.to_string());
        }
    }
}

/// Current Unix time in milliseconds.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// Location of one survey's link record under the app-data root.
pub fn link_path(root: &Path, survey_id: &str) -> PathBuf {
    root.join("surveys").join(survey_id).join(LINK_FILE)
}

/// Write a link atomically (temporary file, then rename).
pub fn save(root: &Path, link: &SurveyLink) -> io::Result<()> {
    let path = link_path(root, &link.survey_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(link).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(temporary, path)
}

/// Read one survey's link. `Ok(None)` when no link was ever saved.
pub fn load(root: &Path, survey_id: &str) -> io::Result<Option<SurveyLink>> {
    let bytes = match std::fs::read(link_path(root, survey_id)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let link: SurveyLink = serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if link.survey_id != survey_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "link belongs to another survey",
        ));
    }
    Ok(Some(link))
}

/// Every readable link under the root, most recently changed first. Damaged
/// files are skipped so one bad record cannot hide the others.
pub fn all(root: &Path) -> Vec<SurveyLink> {
    let Ok(entries) = std::fs::read_dir(root.join("surveys")) else {
        return Vec::new();
    };
    let mut links: Vec<SurveyLink> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            load(root, &name).ok().flatten()
        })
        .collect();
    links.sort_by_key(|link| std::cmp::Reverse(link.updated_at_ms));
    links
}

/// Most recently changed link that a draft started, if any.
pub fn find_for_draft(root: &Path, draft_id: &str) -> Option<SurveyLink> {
    all(root)
        .into_iter()
        .find(|link| link.draft_id.as_deref() == Some(draft_id))
}

/// Forget every link a draft started, once the draft cannot be opened again.
/// Recordings saved beside a link stay.
pub fn remove_for_draft(root: &Path, draft_id: &str) -> io::Result<()> {
    for link in all(root) {
        if link.draft_id.as_deref() != Some(draft_id) {
            continue;
        }
        let path = link_path(root, &link.survey_id);
        std::fs::remove_file(&path)?;
        if let Some(folder) = path.parent() {
            // Fails when recordings are left in it, which is wanted.
            let _ = std::fs::remove_dir(folder);
        }
    }
    Ok(())
}

/// Wizard position id for a phone position id.
///
/// The phone survey numbers its positions `pt_001`, `pt_002`, … and the wizard
/// numbers the same positions (in the same order) `p0`, `p1`, …. A linked
/// draft therefore maps `pt_NNN` to `p(NNN - 1)`. `None` for ids that are not
/// phone positions.
pub fn draft_point_id(phone_point_id: &str) -> Option<String> {
    let number: usize = phone_point_id.strip_prefix("pt_")?.parse().ok()?;
    number.checked_sub(1).map(|index| format!("p{index}"))
}

/// Phone survey position id for a wizard position id (`p0` -> `pt_001`).
/// The inverse of [`draft_point_id`]; `None` for ids that are not wizard positions.
pub fn phone_point_id(draft_point_id: &str) -> Option<String> {
    let digits = draft_point_id.strip_prefix('p')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let index: usize = digits.parse().ok()?;
    Some(format!("pt_{:03}", index + 1))
}

/// Most recently changed unexpired, unfinished survey this phone joined.
pub fn find_for_device(root: &Path, device_id: &str, now_ms: u64) -> Option<SurveyLink> {
    all(root)
        .into_iter()
        .find(|link| link.is_paired_to(device_id) && !link.expired(now_ms) && !link.completed())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "nf-survey-link-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn link(survey_id: &str, now: u64) -> SurveyLink {
        SurveyLink::new(survey_id, "Room", 3, SweepSettings::default(), now)
    }

    #[test]
    fn round_trips_identifiers_without_secrets() {
        let root = temp_root("round-trip");
        let mut value = link("srv_a", 1_000);
        value.draft_id = Some("draft-1".into());
        value.desktop_pin = Some(format!("sha256:{}", "ab".repeat(32)));
        value.bind_device("dev_1", 2_000);
        save(&root, &value).unwrap();

        let loaded = load(&root, "srv_a").unwrap().expect("saved link");
        assert_eq!(loaded, value);
        let text = std::fs::read_to_string(link_path(&root, "srv_a")).unwrap();
        assert!(!text.contains("token"), "links never store tokens");
        assert_eq!(find_for_draft(&root, "draft-1").unwrap().survey_id, "srv_a");
        assert!(find_for_draft(&root, "other").is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_draft_that_is_over_leaves_no_link() {
        let root = temp_root("over");
        for (id, draft) in [
            ("srv_a", "draft-1"),
            ("srv_b", "draft-1"),
            ("srv_c", "draft-2"),
        ] {
            let mut value = link(id, 1_000);
            value.draft_id = Some(draft.into());
            value.bind_device("dev_1", 1_000);
            save(&root, &value).unwrap();
        }
        let recording = root.join("surveys/srv_b/captures");
        std::fs::create_dir_all(&recording).unwrap();

        remove_for_draft(&root, "draft-1").unwrap();
        assert!(!root.join("surveys/srv_a").exists());
        assert!(
            recording.exists(),
            "recordings are not the link's to delete"
        );
        let found = find_for_device(&root, "dev_1", 2_000).unwrap();
        assert_eq!(found.survey_id, "srv_c");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn missing_and_damaged_links_are_reported_distinctly() {
        let root = temp_root("damaged");
        assert!(load(&root, "srv_missing").unwrap().is_none());
        save(&root, &link("srv_bad", 1)).unwrap();
        std::fs::write(link_path(&root, "srv_bad"), b"{not json").unwrap();
        assert_eq!(
            load(&root, "srv_bad").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        // A damaged neighbour does not hide a readable link.
        save(&root, &link("srv_good", 2)).unwrap();
        let found = find_for_device(&root, "nobody", 3);
        assert!(found.is_none());
        assert_eq!(all(&root).len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn phone_positions_map_onto_wizard_positions_in_order() {
        assert_eq!(draft_point_id("pt_001").as_deref(), Some("p0"));
        assert_eq!(draft_point_id("pt_009").as_deref(), Some("p8"));
        assert_eq!(draft_point_id("pt_000"), None);
        assert_eq!(draft_point_id("p0"), None);
        assert_eq!(draft_point_id("pt_x"), None);
        assert_eq!(phone_point_id("p0").as_deref(), Some("pt_001"));
        assert_eq!(phone_point_id("p14").as_deref(), Some("pt_015"));
        assert_eq!(phone_point_id("pt_001"), None);
        assert_eq!(phone_point_id("p"), None);
        assert_eq!(phone_point_id("px"), None);
    }

    #[test]
    fn expiry_and_pin_are_checked_before_resume() {
        let now = 100 * LINK_TTL_MS;
        let mut value = link("srv_a", now - 1_000);
        value.desktop_pin = Some("sha256:one".into());
        assert_eq!(value.check_resumable(now, "sha256:one"), Ok(()));
        assert_eq!(
            value.check_resumable(now, "sha256:two"),
            Err(LinkError::PinChanged)
        );
        let stale = link("srv_b", now - LINK_TTL_MS - 1);
        assert_eq!(
            stale.check_resumable(now, "sha256:one"),
            Err(LinkError::Expired)
        );
        assert!(LinkError::Expired.to_string().contains("expired"));
    }

    #[test]
    fn device_lookup_skips_expired_and_finished_surveys() {
        let root = temp_root("lookup");
        let now = 50 * LINK_TTL_MS;
        let mut expired = link("srv_old", now - LINK_TTL_MS - 5);
        expired.bind_device("dev_1", now - LINK_TTL_MS - 5);
        save(&root, &expired).unwrap();
        let mut finished = link("srv_done", now);
        finished.bind_device("dev_1", now);
        for point in ["pt_001", "pt_002", "pt_003"] {
            finished.mark_captured(point, now);
        }
        save(&root, &finished).unwrap();
        let mut open = link("srv_open", now - 10);
        open.bind_device("dev_1", now - 10);
        save(&root, &open).unwrap();

        assert_eq!(
            find_for_device(&root, "dev_1", now).unwrap().survey_id,
            "srv_open"
        );
        assert!(find_for_device(&root, "dev_2", now).is_none());
        let _ = std::fs::remove_dir_all(root);
    }
}
