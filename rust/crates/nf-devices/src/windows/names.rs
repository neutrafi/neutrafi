use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::IAudioSessionControl;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub(super) fn utf16z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(super) fn take_wide(raw: PWSTR) -> String {
    if raw.0.is_null() {
        return String::new();
    }
    // SAFETY: `raw` is non-null, checked above. Per GetDisplayName's contract it points to a
    // NUL-terminated string that stays valid until the CoTaskMemFree below. The slice is read only
    // before that free.
    let text = unsafe { raw.as_wide() };
    let text = String::from_utf16_lossy(text);
    // SAFETY: `raw` was returned by a COM call that transfers ownership of a CoTaskMemAlloc'd
    // buffer to the caller, so it is freed exactly once here. The borrowed slice above is no longer
    // used.
    unsafe { CoTaskMemFree(Some(raw.0 as *const _)) };
    text
}

pub(super) fn session_display_name(control: &IAudioSessionControl) -> Option<String> {
    // SAFETY: `control` is a live IAudioSessionControl. GetDisplayName returns an owned PWSTR, or
    // fails and allocates nothing. take_wide takes ownership of a successful result.
    let raw = unsafe { control.GetDisplayName() }.ok()?;
    let text = take_wide(raw);
    let text = text.trim();
    (!text.is_empty() && !text.starts_with('@')).then(|| text.to_string())
}

pub(super) fn file_name(path: &str) -> Option<&str> {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    (!name.is_empty()).then_some(name)
}

pub(super) fn without_exe(file: &str) -> &str {
    if file.len() >= 4
        && file
            .get(file.len() - 4..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".exe"))
    {
        &file[..file.len() - 4]
    } else {
        file
    }
}

pub(super) fn file_description(path: &str) -> Option<String> {
    let path = utf16z(path);
    // SAFETY: `path` and the keys are NUL-terminated buffers that live for their calls.
    // GetFileVersionInfoW writes at most `size` bytes into `data`, which holds ceil(size/4) u32s,
    // so the buffer is large enough. VerQueryValueW returns pointers into `data`, which is not
    // changed here. The translation table is read as u32 pairs within the length reported (version
    // resources are DWORD-aligned), and the description is read as at most `text_len` UTF-16 units,
    // stopping at NUL. Null pointers are rejected before any read.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
        if size == 0 {
            return None;
        }
        // `u32` units, because the translation table is read as `u32` pairs.
        let mut data = vec![0u32; (size as usize).div_ceil(4)];
        if GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast()).is_err()
        {
            return None;
        }
        let mut translations = Vec::new();
        let translation_key = utf16z("\\VarFileInfo\\Translation");
        let mut block: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(translation_key.as_ptr()),
            &mut block,
            &mut len,
        )
        .as_bool()
            && !block.is_null()
        {
            let pairs = std::slice::from_raw_parts(block.cast::<u32>(), len as usize / 4);
            for pair in pairs {
                // Low word language, high word code page.
                translations.push(((pair & 0xffff) as u16, (pair >> 16) as u16));
            }
        }
        if translations.is_empty() {
            translations.push((0x0409, 0x04b0));
        }
        for (language, codepage) in translations {
            let key = utf16z(&format!(
                "\\StringFileInfo\\{language:04x}{codepage:04x}\\FileDescription"
            ));
            let mut text_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut text_len = 0u32;
            if VerQueryValueW(
                data.as_ptr().cast(),
                PCWSTR(key.as_ptr()),
                &mut text_ptr,
                &mut text_len,
            )
            .as_bool()
                && !text_ptr.is_null()
            {
                let units = text_ptr.cast::<u16>();
                let mut chars = Vec::new();
                for index in 0..text_len as usize {
                    let unit = *units.add(index);
                    if unit == 0 {
                        break;
                    }
                    chars.push(unit);
                }
                let text = String::from_utf16_lossy(&chars);
                let text = text.trim();
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
        }
        None
    }
}

pub(super) struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful OpenProcess. This Drop is its only close, so it
        // is closed exactly once and never used after.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub(super) fn process_exe(pid: u32) -> Option<String> {
    // SAFETY: OpenProcess takes no pointers and accepts any pid. Failure returns Err, which
    // `.ok()?` turns into None. On success the handle is owned by ProcessHandle, which closes it.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let handle = ProcessHandle(raw);
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    // SAFETY: `handle` is open with PROCESS_QUERY_LIMITED_INFORMATION, which this query needs.
    // `buffer` has 32768 units, and `size` is set to that capacity, as lpdwSize requires. On
    // success `size` is the number of units written, so `buffer[..size]` is in bounds.
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..size as usize]))
}
