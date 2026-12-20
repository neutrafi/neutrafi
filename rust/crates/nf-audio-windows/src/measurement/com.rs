//! COM initialisation and the string helpers the endpoint and stream code share.

use nf_measure::MeasureError;
use windows::core::PWSTR;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};

/// COM initialised on this thread, uninitialised when dropped. A thread that
/// already has a different apartment keeps it and this guard does nothing.
pub(super) struct Com(bool);

impl Com {
    pub(super) fn init() -> Self {
        // SAFETY: CoInitializeEx takes no pointers. S_OK and S_FALSE add a reference that Drop
        // balances; a failure (another apartment already set) adds none.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful CoInitializeEx on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Copies a COM-allocated string into a `String`, then frees the original once.
pub(super) fn take_string(raw: PWSTR) -> String {
    // SAFETY: `raw` is the NUL-terminated string GetId allocated for the caller. It is read
    // once, copied out, and freed exactly once; nothing uses it afterwards.
    unsafe {
        let text = String::from_utf16_lossy(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        text
    }
}

/// A NUL-terminated UTF-16 copy of a device ID, for `GetDevice`.
pub(super) fn wide(uid: &str) -> Result<Vec<u16>, MeasureError> {
    if uid.contains('\0') {
        return Err(MeasureError::InvalidConfig(
            "device UID contains a NUL".to_string(),
        ));
    }
    Ok(uid.encode_utf16().chain(std::iter::once(0)).collect())
}

/// A Windows failure as a backend error that names the step.
pub(super) fn com_error(step: &str, error: &windows::core::Error) -> MeasureError {
    MeasureError::Backend(format!("{step} failed: {error}"))
}
