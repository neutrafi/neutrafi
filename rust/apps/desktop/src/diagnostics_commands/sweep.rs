//! Check sweep request, playback and the audio stop command.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct SweepRequest {
    pub output_uid: String,
    /// Output channels to carry the sweep: `[left]`, `[right]` or `[left, right]`.
    pub channels: Vec<u16>,
    pub level_dbfs: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepOutcome {
    pub completed: bool,
    pub stopped: bool,
    pub channels: Vec<u16>,
    pub level_dbfs: f32,
    pub duration_ms: u32,
}

// Only the macOS sweep check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn validate_sweep_request(request: &SweepRequest) -> Result<(), CommandError> {
    if request.output_uid.trim().is_empty() {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "Choose an output device first.",
        ));
    }
    let channels = &request.channels;
    let distinct = channels
        .iter()
        .enumerate()
        .all(|(index, channel)| !channels[..index].contains(channel));
    if channels.is_empty() || channels.len() > 2 || !distinct {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "Choose the left, the right or both output channels.",
        ));
    }
    if !(SWEEP_LEVEL_MIN_DBFS..=SWEEP_LEVEL_MAX_DBFS).contains(&request.level_dbfs) {
        return Err(CommandError::new(
            "diagnostics.level",
            format!(
                "The check level must be between {SWEEP_LEVEL_MIN_DBFS} and {SWEEP_LEVEL_MAX_DBFS} dBFS."
            ),
        ));
    }
    Ok(())
}

/// The quiet 20 Hz to 20 kHz sweep used by every hardware check.
#[cfg(target_os = "macos")]
pub(super) fn check_sweep_spec() -> SweepSpec {
    SweepSpec {
        start_hz: 20.0,
        end_hz: 20_000.0,
        duration_s: CHECK_DURATION_S,
        sample_rate: CHECK_SAMPLE_RATE,
        fade_s: 0.01,
    }
}

#[cfg(target_os = "macos")]
fn route_for(channels: &[u16]) -> OutputRoute {
    match channels {
        [single] => OutputRoute::Channel(*single),
        many => OutputRoute::Channels(many.to_vec()),
    }
}

#[cfg(target_os = "macos")]
fn play_check_sweep(app: &AppHandle, request: &SweepRequest) -> Result<SweepOutcome, CommandError> {
    let token = CancelToken::new();
    attach(token.clone());
    let config = SweepPlaybackConfig {
        output_uid: request.output_uid.clone(),
        output_channel: u32::from(request.channels[0]),
        sample_rate: CHECK_SAMPLE_RATE,
        sweep_spec: check_sweep_spec(),
        level_dbfs: request.level_dbfs,
        ..SweepPlaybackConfig::default()
    };
    let options = PlaybackOptions::new()
        .with_output_route(route_for(&request.channels))
        .with_hook(build_hook(app, true)?)
        .with_cancel(token.clone());
    let result = play_sweep(&config, options);
    let stopped = token.is_cancelled();
    let outcome = |completed: bool| SweepOutcome {
        completed,
        stopped,
        channels: request.channels.clone(),
        level_dbfs: request.level_dbfs,
        duration_ms: (CHECK_DURATION_S * 1_000.0 + 250.0) as u32,
    };
    match result {
        Ok(_) => Ok(outcome(!stopped)),
        Err(_) if stopped => Ok(outcome(false)),
        Err(error) => Err(CommandError::new(error.code(), error.to_string())),
    }
}

/// Play the check sweep to the chosen output channels. Returns when playback
/// finishes or Stop is pressed.
#[tauri::command]
pub async fn diagnostics_play_sweep(
    app: AppHandle,
    request: SweepRequest,
) -> Result<SweepOutcome, CommandError> {
    #[cfg(target_os = "macos")]
    {
        validate_sweep_request(&request)?;
        let guard = RunGuard::begin()?;
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = guard;
            play_check_sweep(&app, &request)
        })
        .await
        .map_err(|error| CommandError::internal(format!("playback worker failed: {error}")))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, request);
        Err(unsupported())
    }
}

/// Stop the sweep or loopback run that is in progress, if any.
#[tauri::command]
pub fn diagnostics_stop_audio() -> bool {
    #[cfg(target_os = "macos")]
    {
        request_stop()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn unsupported() -> CommandError {
    CommandError::new(
        "diagnostics.unsupported",
        "The hardware check plays audio through Core Audio, so it runs on macOS.",
    )
}

// ---------------------------------------------------------------------------
// Loopback measurement
// ---------------------------------------------------------------------------
