//! Maps the stream HRESULTs that WASAPI returns to measurement errors. Pure.

use nf_measure::MeasureError;

/// `E_ACCESSDENIED`: Windows refused the microphone (a privacy switch or policy).
pub const E_ACCESSDENIED: u32 = 0x8007_0005;
/// `AUDCLNT_E_DEVICE_INVALIDATED`: the endpoint was removed or its format changed.
pub const AUDCLNT_E_DEVICE_INVALIDATED: u32 = 0x8889_0004;
/// `AUDCLNT_E_SERVICE_NOT_RUNNING`: the Windows audio service is stopped.
pub const AUDCLNT_E_SERVICE_NOT_RUNNING: u32 = 0x8889_0010;

/// The measurement error for a failed stream call. `capture` is true for the
/// microphone stream, where access denial means the privacy switch is off.
pub fn stream_error(code: u32, capture: bool) -> MeasureError {
    match code {
        E_ACCESSDENIED if capture => MeasureError::PermissionDenied,
        AUDCLNT_E_DEVICE_INVALIDATED => {
            MeasureError::Backend("the audio device was removed".to_string())
        }
        AUDCLNT_E_SERVICE_NOT_RUNNING => {
            MeasureError::Backend("the Windows audio service is not running".to_string())
        }
        _ => MeasureError::Backend(format!("Windows audio error 0x{code:08X}")),
    }
}
