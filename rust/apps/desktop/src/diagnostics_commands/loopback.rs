//! Output-to-input loopback check: arrival timing and its verdict.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
// Deserialized on every platform; only macOS reads the fields.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct LoopbackRequest {
    pub input_uid: String,
    #[serde(default)]
    pub input_channel: u32,
    pub output_uid: String,
    pub left_channel: u32,
    pub right_channel: u32,
    #[serde(default)]
    pub loopback_channel: Option<u32>,
    pub level_dbfs: f32,
}

/// Per-channel arrival derived from one measurement take.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelArrival {
    pub direct_delay_ms: f64,
    pub loopback_delay_ms: Option<f64>,
    pub snr_db: Option<f64>,
    pub peak_dbfs: f32,
    pub clipped: bool,
    pub too_quiet: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
// Built only by the macOS loopback check; tests cover the summary everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct LoopbackVerdict {
    pub status: String,
    pub summary: String,
    pub latency_ms: f64,
    pub arrival_difference_ms: f64,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopbackCheck {
    pub status: String,
    pub summary: String,
    pub stopped: bool,
    pub left: Option<ChannelArrival>,
    pub right: Option<ChannelArrival>,
    pub latency_ms: Option<f64>,
    pub arrival_difference_ms: Option<f64>,
    pub warnings: Vec<String>,
}

/// Convert one take's delays (in samples) and metrics into a channel arrival.
// Only the macOS loopback check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn arrival_from_samples(
    direct_delay_samples: f64,
    snr_db: Option<f64>,
    loopback_delay_samples: Option<f64>,
    sample_rate: u32,
    peak_dbfs: f32,
    clipped: bool,
    too_quiet: bool,
) -> ChannelArrival {
    let to_ms = |samples: f64| samples / f64::from(sample_rate.max(1)) * 1_000.0;
    ChannelArrival {
        direct_delay_ms: to_ms(direct_delay_samples),
        loopback_delay_ms: loopback_delay_samples.map(to_ms),
        snr_db,
        peak_dbfs,
        clipped,
        too_quiet,
    }
}

/// Judge the left and right arrivals of one loopback run.
///
/// Clipping, a signal too quiet to use, or an SNR under [`SNR_MIN_DB`] fails
/// the check because the timing is not trustworthy. An arrival difference over
/// [`ARRIVAL_LIMIT_MS`] is a warning: it is a real room or placement property.
// Only the macOS loopback check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn summarize_loopback(left: &ChannelArrival, right: &ChannelArrival) -> LoopbackVerdict {
    let latency =
        |arrival: &ChannelArrival| arrival.loopback_delay_ms.unwrap_or(arrival.direct_delay_ms);
    let latency_ms = (latency(left) + latency(right)) / 2.0;
    let arrival_difference_ms = right.direct_delay_ms - left.direct_delay_ms;

    let mut warnings = Vec::new();
    let mut failed = false;
    for (name, arrival) in [("Left", left), ("Right", right)] {
        if arrival.clipped {
            failed = true;
            warnings.push(format!(
                "{name} clipped. Lower the check level and run again."
            ));
        }
        if arrival.too_quiet {
            failed = true;
            warnings.push(format!(
                "{name} was too quiet to measure. Raise the check level or check the input gain."
            ));
        }
        match arrival.snr_db {
            Some(snr) if snr < SNR_MIN_DB => {
                failed = true;
                warnings.push(format!(
                    "{name} SNR is {snr:.0} dB, below {SNR_MIN_DB:.0} dB. Timing is not reliable."
                ));
            }
            None => {
                failed = true;
                warnings.push(format!("{name} SNR could not be estimated."));
            }
            _ => {}
        }
    }
    if arrival_difference_ms.abs() > ARRIVAL_LIMIT_MS {
        warnings.push(format!(
            "The L/R arrival difference is {:.1} ms, more than the {ARRIVAL_LIMIT_MS:.0} ms that Align arrival times can correct.",
            arrival_difference_ms.abs()
        ));
    }
    let status = if failed { "fail" } else { "pass" };
    let summary = format!(
        "Latency {latency_ms:.1} ms, L/R arrival difference {arrival_difference_ms:+.2} ms, peak {:.1} dBFS.",
        left.peak_dbfs.max(right.peak_dbfs)
    );
    LoopbackVerdict {
        status: status.to_string(),
        summary,
        latency_ms,
        arrival_difference_ms,
        warnings,
    }
}

// Only the macOS loopback check calls this; the unit tests cover it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn validate_loopback_request(request: &LoopbackRequest) -> Result<(), CommandError> {
    if request.input_uid.trim().is_empty() || request.output_uid.trim().is_empty() {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "Choose an input and an output device first.",
        ));
    }
    if request.left_channel == request.right_channel {
        return Err(CommandError::new(
            "diagnostics.invalid",
            "The left and right output channels must differ.",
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

#[cfg(target_os = "macos")]
fn wait_for_result(session: &MeasurementSession) -> Result<MeasurementResult, CommandError> {
    loop {
        match session.recv_timeout(Duration::from_millis(200)) {
            Ok(SessionEvent::Done(result)) => return Ok(result),
            Ok(SessionEvent::Error(error)) => {
                return Err(CommandError::new(error.code(), error.to_string()))
            }
            Ok(SessionEvent::Progress(_) | SessionEvent::Level(_)) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(CommandError::internal(
                    "measurement worker exited without a result",
                ))
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn arrival_from_result(result: &MeasurementResult) -> Result<ChannelArrival, CommandError> {
    let take = result.takes.first().ok_or_else(|| {
        CommandError::new(
            "measure.no_signal",
            "The measurement finished without a usable impulse response.",
        )
    })?;
    Ok(arrival_from_samples(
        take.direct_delay_samples,
        take.analysis.snr_db,
        take.loopback_delay_samples,
        result.sample_rate,
        result.diagnostics.peak_dbfs,
        result.diagnostics.clipped,
        result.diagnostics.too_quiet,
    ))
}

#[cfg(target_os = "macos")]
fn stopped_loopback() -> LoopbackCheck {
    LoopbackCheck {
        status: "skipped".to_string(),
        summary: "Stopped before the check finished.".to_string(),
        stopped: true,
        left: None,
        right: None,
        latency_ms: None,
        arrival_difference_ms: None,
        warnings: Vec::new(),
    }
}

/// Measure left and right in turn through the selected input, then judge the
/// arrivals. Each channel gets its own exclusive session so the live tap is
/// suspended and restored around each one.
#[cfg(target_os = "macos")]
fn run_loopback(app: &AppHandle, request: &LoopbackRequest) -> Result<LoopbackCheck, CommandError> {
    let mut arrivals = Vec::with_capacity(2);
    for channel in [request.left_channel, request.right_channel] {
        if stop_requested() {
            return Ok(stopped_loopback());
        }
        let config = MeasureConfig {
            output_uid: request.output_uid.clone(),
            output_channel: channel,
            input_uid: request.input_uid.clone(),
            input_channel: request.input_channel,
            loopback_channel: request.loopback_channel,
            sample_rate: CHECK_SAMPLE_RATE,
            sweep_spec: check_sweep_spec(),
            level_dbfs: request.level_dbfs,
            repeats: 1,
            ..MeasureConfig::default()
        };
        config
            .validate()
            .map_err(|error| CommandError::new(error.code(), error.to_string()))?;
        let channel_u16 = u16::try_from(channel).map_err(|_| {
            CommandError::new("diagnostics.invalid", "Output channel out of range.")
        })?;
        let options = SessionOptions::new()
            .with_hook(build_hook(app, true)?)
            .with_output_route(OutputRoute::Channel(channel_u16));
        let session = MeasurementSession::start_with(config, options)
            .map_err(|error| CommandError::new(error.code(), error.to_string()))?;
        attach(session.cancel_token());
        let outcome = wait_for_result(&session);
        let _ = session.join();
        match outcome {
            Ok(result) => arrivals.push(arrival_from_result(&result)?),
            Err(_) if stop_requested() => return Ok(stopped_loopback()),
            Err(error) => return Err(error),
        }
    }
    let (left, right) = (arrivals[0].clone(), arrivals[1].clone());
    let verdict = summarize_loopback(&left, &right);
    Ok(LoopbackCheck {
        status: verdict.status,
        summary: verdict.summary,
        stopped: false,
        left: Some(left),
        right: Some(right),
        latency_ms: Some(verdict.latency_ms),
        arrival_difference_ms: Some(verdict.arrival_difference_ms),
        warnings: verdict.warnings,
    })
}

#[tauri::command]
pub async fn diagnostics_loopback(
    app: AppHandle,
    request: LoopbackRequest,
) -> Result<LoopbackCheck, CommandError> {
    #[cfg(target_os = "macos")]
    {
        validate_loopback_request(&request)?;
        let guard = RunGuard::begin()?;
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = guard;
            run_loopback(&app, &request)
        })
        .await
        .map_err(|error| CommandError::internal(format!("loopback worker failed: {error}")))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, request);
        Err(unsupported())
    }
}

// ---------------------------------------------------------------------------
// Correction stage
// ---------------------------------------------------------------------------
