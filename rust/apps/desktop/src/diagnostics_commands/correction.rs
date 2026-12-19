//! Correction engine self-check.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionCheck {
    pub status: String,
    pub summary: String,
    pub enabled: bool,
    pub stage_count: usize,
    pub bypass_engaged: bool,
    pub bypass_released: bool,
    pub channel_delay_ms: [f32; 2],
    pub crossfade_completed: bool,
    pub crossfade_settle_ms: f64,
    pub crossfade_max_error: f64,
}

/// A small test correction: one broad +3 dB boost at 1 kHz and a 1 ms
/// alignment on the right channel, the same shape "Align arrival times" writes.
fn test_correction_settings() -> nf_correction::CorrectionSettings {
    use nf_correction::{CorrectionSettings, CorrectionSource};
    use nf_eq::{Channel, FilterKind, ParametricBand};
    CorrectionSettings {
        enabled: true,
        source: CorrectionSource::Room,
        bands: vec![ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 3.0,
            q: 1.0,
            channel: Channel::Both,
        }],
        preamp_db: 0.0,
    }
}

/// Run the Correction control path on a private stage, so the user's live
/// Correction settings are never touched. No audio is played.
pub(crate) fn correction_verdict() -> Result<CorrectionCheck, String> {
    use crate::correction_commands::CorrectionControl;
    let mut control = CorrectionControl::default();
    let enabled = control.set_settings(test_correction_settings())?;
    let delayed = control.set_channel_delay([0.0, 1.0])?;
    let engaged = control.set_bypass(true);
    let released = control.set_bypass(false);
    let crossfade = control.bypass_crossfade_selftest();

    let checks = [
        enabled.settings.enabled && enabled.stage_count == 1,
        delayed.channel_delay_ms == [0.0, 1.0],
        engaged.bypassed,
        !released.bypassed,
        crossfade.completed,
    ];
    let passed = checks.iter().all(|ok| *ok);
    let summary = if passed {
        format!(
            "Correction enabled with {} stage. Right channel aligned by {:.1} ms. Bypass crossfade settled in {:.1} ms.",
            delayed.stage_count, delayed.channel_delay_ms[1], crossfade.settle_ms
        )
    } else {
        "A Correction step did not behave as expected. See the details.".to_string()
    };
    Ok(CorrectionCheck {
        status: if passed { "pass" } else { "fail" }.to_string(),
        summary,
        enabled: delayed.settings.enabled,
        stage_count: delayed.stage_count,
        bypass_engaged: engaged.bypassed,
        bypass_released: !released.bypassed,
        channel_delay_ms: delayed.channel_delay_ms,
        crossfade_completed: crossfade.completed,
        crossfade_settle_ms: crossfade.settle_ms,
        crossfade_max_error: crossfade.max_error,
    })
}

#[tauri::command]
pub fn diagnostics_correction() -> Result<CorrectionCheck, CommandError> {
    correction_verdict().map_err(CommandError::internal)
}

// ---------------------------------------------------------------------------
// App exclusions
// ---------------------------------------------------------------------------
