//! Microphone calibration files and phone-to-reference transfer.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) fn mic_error(error: nf_room::MicError) -> RoomCommandError {
    match error {
        nf_room::MicError::Line { line, message } => {
            RoomCommandError::line("room.mic.line", line, message)
        }
        other => RoomCommandError::new("room.mic", other.to_string()),
    }
}

pub(super) fn mic_summary(text: &str) -> Result<RoomMicSummary, RoomCommandError> {
    let calibration = MicCalibration::parse(text).map_err(mic_error)?;
    let frequencies: Vec<f64> = calibration.points().iter().map(|point| point.hz).collect();
    let correction: Vec<RoomPoint> = frequencies
        .iter()
        .zip(calibration.correction_curve(&frequencies))
        .filter_map(|(hz, db)| db.map(|db| RoomPoint { hz: *hz, db }))
        .collect();
    Ok(RoomMicSummary {
        model: None,
        serial: calibration.serial().map(str::to_string),
        orientation: None,
        sens_factor_db: calibration.sens_factor_db(),
        sensitivity_dbfs_at_94_db: calibration.sensitivity_dbfs_at_94_db(),
        min_hz: calibration.min_hz(),
        max_hz: calibration.max_hz(),
        point_count: calibration.points().len(),
        points: calibration
            .points()
            .iter()
            .map(|point| RoomPoint {
                hz: point.hz,
                db: point.response_db,
            })
            .collect(),
        correction,
        polarity: match calibration.polarity() {
            nf_room::MicPolarity::Response => "response".to_string(),
            nf_room::MicPolarity::Correction => "correction".to_string(),
        },
        sha256: Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    })
}

/// `room_phone_transfer` input: take pairs recorded in one survey.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneTransferRequest {
    pub survey_id: String,
    /// Reference (wired) mic recordings, in take order.
    pub reference_handles: Vec<String>,
    /// Phone recordings at the same spots, in the same order.
    pub phone_handles: Vec<String>,
    /// Calibration file of the reference mic; absent treats it as flat.
    #[serde(default)]
    pub reference_mic_text: Option<String>,
    /// Name written into the file, such as the phone's model.
    pub phone_name: String,
}

/// The phone's calibration file and how consistent the takes were.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneTransferResult {
    /// Mic calibration file text for this phone.
    pub file_text: String,
    /// Phone response, 0 dB at 1 kHz.
    pub points: Vec<RoomPoint>,
    pub spread_db: f64,
    pub repeat_db: f64,
    pub takes: usize,
}

/// Compute a phone mic calibration from stored take pairs.
pub(super) fn phone_transfer_blocking(
    store: &CaptureStore,
    request: &PhoneTransferRequest,
) -> Result<PhoneTransferResult, RoomCommandError> {
    if request.reference_handles.len() != request.phone_handles.len() {
        return Err(RoomCommandError::new(
            "room.phone_transfer.pairs",
            "every reference recording needs a phone recording",
        ));
    }
    let phone_name = request.phone_name.trim();
    // The name becomes a header line of the mic file, so one line only.
    if phone_name.is_empty()
        || phone_name.chars().count() > 80
        || phone_name.chars().any(char::is_control)
    {
        return Err(RoomCommandError::new(
            "room.phone_transfer.name",
            "name the phone in 1 to 80 characters",
        ));
    }
    let reference_mic = request
        .reference_mic_text
        .as_deref()
        .map(MicCalibration::parse)
        .transpose()
        .map_err(mic_error)?;
    let references = store
        .resolve(&request.survey_id, &request.reference_handles)
        .map_err(capture_error)?;
    let phones = store
        .resolve(&request.survey_id, &request.phone_handles)
        .map_err(capture_error)?;
    let rate = |captures: &[ResolvedCapture]| -> Result<u32, RoomCommandError> {
        let first = captures
            .first()
            .map(|capture| capture.summary.sample_rate)
            .unwrap_or(0);
        if captures
            .iter()
            .any(|capture| capture.summary.sample_rate != first)
        {
            return Err(RoomCommandError::new(
                "room.phone_transfer.sample_rate",
                "recordings of one mic must share a sample rate",
            ));
        }
        Ok(first)
    };
    let reference_rate = rate(&references)?;
    let phone_rate = rate(&phones)?;
    let takes: Vec<nf_room::phone_transfer::TransferTake<'_>> = references
        .iter()
        .zip(&phones)
        .map(|(reference, phone)| nf_room::phone_transfer::TransferTake {
            reference_ir: &reference.samples,
            phone_ir: &phone.samples,
        })
        .collect();
    let transfer = nf_room::phone_transfer::phone_transfer(
        &takes,
        reference_rate,
        phone_rate,
        reference_mic.as_ref(),
    )
    .map_err(|error| RoomCommandError::new("room.phone_transfer", error.to_string()))?;
    Ok(PhoneTransferResult {
        file_text: nf_room::phone_transfer::phone_mic_file_text(phone_name, &transfer),
        points: transfer
            .points
            .iter()
            .map(|&(hz, db)| RoomPoint { hz, db })
            .collect(),
        spread_db: transfer.spread_db,
        repeat_db: transfer.repeat_db,
        takes: transfer.takes,
    })
}

/// Calibrate a phone mic against a calibrated reference mic from take pairs
/// recorded at the same spots. The file is for this one phone; nothing is
/// shared or looked up.
#[tauri::command]
pub async fn room_phone_transfer(
    app: AppHandle,
    request: PhoneTransferRequest,
) -> Result<PhoneTransferResult, RoomCommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        phone_transfer_blocking(&state.captures, &request)
    })
    .await
    .map_err(|error| RoomCommandError::internal(format!("worker failed: {error}")))?
}

/// Parse a microphone calibration file with the canonical `nf-room` rules.
#[tauri::command]
pub fn room_mic_import(text: String) -> Result<RoomMicSummary, RoomCommandError> {
    mic_summary(&text)
}
