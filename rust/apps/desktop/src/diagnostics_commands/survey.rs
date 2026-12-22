//! Survey store round-trip check.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyCheck {
    pub status: String,
    pub summary: String,
    pub samples: usize,
    pub restored: usize,
    pub restore_failures: usize,
    pub sha256: Option<String>,
    pub sha256_matches: bool,
    pub deleted: bool,
}

/// A deterministic synthetic impulse response: a direct sound at sample 480,
/// an exponential tail and a small fixed noise floor.
pub(crate) fn synthetic_ir(length: usize) -> Vec<f64> {
    let mut seed: u32 = 0x1234_5678;
    (0..length)
        .map(|index| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(seed >> 8) / f64::from(1_u32 << 24) * 2.0 - 1.0;
            let direct = if index == 480 { 1.0 } else { 0.0 };
            let tail = (-(index as f64) / 400.0).exp();
            direct * 0.8 + tail * 0.05 * noise + 0.0005 * noise
        })
        .collect()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Save one synthetic capture under `root`, reopen the store as if the app had
/// restarted, verify the file checksum and delete the throwaway survey.
pub(crate) fn survey_roundtrip(root: &Path, survey_id: &str) -> Result<SurveyCheck, String> {
    let samples = synthetic_ir(4_096);
    let sample_count = samples.len();
    let point_id = "check";
    let channel = CaptureChannel::Both;

    {
        let store = CaptureStore::with_root(root);
        store
            .insert(NewCapture {
                survey_id: survey_id.to_string(),
                point_id: point_id.to_string(),
                label: "Hardware check".to_string(),
                channel,
                sample_rate: CHECK_SAMPLE_RATE,
                samples,
                arrival_ms: None,
                clipped: false,
                drift_ppm: None,
                drift_warning: None,
            })
            .map_err(|error| error.to_string())?;
    }

    // A fresh store over the same folder is the restart: nothing is cached.
    let resumed = CaptureStore::with_root(root);
    let restore = resumed
        .load_survey(survey_id)
        .map_err(|error| error.to_string())?;
    let restored = restore.restored.len();
    let restore_failures = restore.failures.len();

    let captures_dir = root.join("surveys").join(survey_id).join("captures");
    let stem = format!("{point_id}-{}", channel.as_str());
    let wav_bytes =
        fs::read(captures_dir.join(format!("{stem}.wav"))).map_err(|error| error.to_string())?;
    let sidecar: Value = serde_json::from_slice(
        &fs::read(captures_dir.join(format!("{stem}.json"))).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    let recorded = sidecar
        .get("sha256")
        .and_then(Value::as_str)
        .map(str::to_string);
    let actual = sha256_hex(&wav_bytes);
    let sha256_matches = recorded.as_deref() == Some(actual.as_str());

    resumed
        .delete_survey(survey_id)
        .map_err(|error| error.to_string())?;
    let deleted = !root.join("surveys").join(survey_id).exists();

    let ok = restored == 1 && restore_failures == 0 && sha256_matches && deleted;
    Ok(SurveyCheck {
        status: if ok { "pass" } else { "fail" }.to_string(),
        summary: if ok {
            "A synthetic recording saved, reloaded with a matching SHA-256, and was deleted."
                .to_string()
        } else {
            "The recording did not survive the reload. See the details.".to_string()
        },
        samples: sample_count,
        restored,
        restore_failures,
        sha256: Some(actual),
        sha256_matches,
        deleted,
    })
}

#[tauri::command]
pub fn diagnostics_survey_roundtrip(app: AppHandle) -> Result<SurveyCheck, CommandError> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|error| CommandError::internal(error.to_string()))?
        .join("diagnostics");
    let survey_id = format!("hardware-check-{}", unix_millis());
    survey_roundtrip(&root, &survey_id).map_err(CommandError::internal)
}

// ---------------------------------------------------------------------------
// Phone link
// ---------------------------------------------------------------------------
