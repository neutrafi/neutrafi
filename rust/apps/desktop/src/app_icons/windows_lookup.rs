use super::encode_png_rgba;
use std::ffi::c_void;
use std::mem::size_of;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
};

pub(super) const ICON_PIXELS: i32 = 64;

pub(crate) struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: `self.0` is non-null and not INVALID_HANDLE_VALUE, checked just above.
            // Handle only wraps handles this module opened itself (the snapshot and the process
            // handle), so this is the single close.
            unsafe { CloseHandle(self.0) };
        }
    }
}

pub(super) struct Bitmap(HGDIOBJ);
impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is non-null, checked just above. It is an HBITMAP that
            // GetIconInfo handed to the caller, which must delete it, and Bitmap wraps only
            // those, so each bitmap is deleted once.
            unsafe { DeleteObject(self.0) };
        }
    }
}

pub(super) fn wide_string(wide: &[u16]) -> String {
    let len = wide
        .iter()
        .position(|&code| code == 0)
        .unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len])
}

// Each helper's Win32 calls take handles and buffers that this module owns
// for the duration of the call.
unsafe fn process_image_path(identifier: &str) -> Option<Vec<u16>> {
    // SAFETY: the snapshot is checked for null and INVALID_HANDLE_VALUE before it is wrapped in
    // Handle, so it is closed once. `entry` is zeroed and its dwSize is set before each
    // Toolhelp call, as the API requires. A process handle is wrapped only when OpenProcess
    // returned one.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let snapshot = Handle(snapshot);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot.0, &mut entry) == 0 {
            return None;
        }
        loop {
            if wide_string(&entry.szExeFile).eq_ignore_ascii_case(identifier) {
                let process =
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !process.is_null() {
                    let process = Handle(process);
                    let mut buffer = vec![0_u16; 32_768];
                    let mut size = buffer.len() as u32;
                    let ok =
                        QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut size);
                    if ok != 0 && size > 0 {
                        buffer.truncate(size as usize);
                        return Some(buffer);
                    }
                }
            }
            if Process32NextW(snapshot.0, &mut entry) == 0 {
                return None;
            }
        }
    }
}

unsafe fn icon_png(icon: HICON) -> Option<Vec<u8>> {
    // SAFETY: `info` is a zeroed ICONINFO that GetIconInfo fills, and each bitmap is wrapped in
    // Bitmap only when non-null, so it is deleted once. `bitmap` is a zeroed BITMAP, and
    // `pixels` is sized for the 32-bit rows GetDIBits writes (a negative biHeight makes them
    // top-down). The device context is released on every path after GetDC.
    unsafe {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(icon, &mut info) == 0 {
            return None;
        }
        let color = if info.hbmColor.is_null() {
            None
        } else {
            Some(Bitmap(info.hbmColor as HGDIOBJ))
        };
        let _mask = if info.hbmMask.is_null() {
            None
        } else {
            Some(Bitmap(info.hbmMask as HGDIOBJ))
        };
        let color = color?;
        let mut bitmap: BITMAP = std::mem::zeroed();
        if GetObjectW(
            color.0,
            size_of::<BITMAP>() as i32,
            (&mut bitmap as *mut BITMAP).cast::<c_void>(),
        ) == 0
        {
            return None;
        }
        let width = bitmap.bmWidth;
        let height = bitmap.bmHeight;
        if width <= 0 || height <= 0 || width > 512 || height > 512 {
            return None;
        }
        let mut info_header: BITMAPINFO = std::mem::zeroed();
        info_header.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info_header.bmiHeader.biWidth = width;
        info_header.bmiHeader.biHeight = -height;
        info_header.bmiHeader.biPlanes = 1;
        info_header.bmiHeader.biBitCount = 32;
        info_header.bmiHeader.biCompression = BI_RGB;
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        let device = GetDC(std::ptr::null_mut());
        if device.is_null() {
            return None;
        }
        let scanlines = GetDIBits(
            device,
            color.0.cast(),
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &mut info_header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(std::ptr::null_mut(), device);
        if scanlines == 0 {
            return None;
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        if !pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0) {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel[3] = u8::from(pixel[0] != 0 || pixel[1] != 0 || pixel[2] != 0) * 255;
            }
        }
        Some(encode_png_rgba(width as u32, height as u32, &pixels))
    }
}

unsafe fn program_icon_png(path: &[u16]) -> Option<Vec<u8>> {
    let mut wide_path = path.to_vec();
    wide_path.push(0);
    // SAFETY: `wide_path` ends in the NUL pushed above and lives for the call. `icon` is
    // written only on success and is destroyed once, after icon_png has read it.
    unsafe {
        let mut icon: HICON = std::ptr::null_mut();
        let count = PrivateExtractIconsW(
            wide_path.as_ptr(),
            0,
            ICON_PIXELS,
            ICON_PIXELS,
            &mut icon,
            std::ptr::null_mut(),
            1,
            0,
        );
        if count != 1 || icon.is_null() {
            return None;
        }
        let png = icon_png(icon);
        DestroyIcon(icon);
        png
    }
}

pub fn live_icon(identifier: &str) -> Option<Vec<u8>> {
    // SAFETY: neither call has a precondition beyond the Win32 contracts documented on them.
    // process_image_path returns an owned Vec<u16> and no handle escapes. program_icon_png
    // copies that path into its own NUL-terminated buffer before passing a pointer to
    // PrivateExtractIconsW.
    unsafe {
        let path = process_image_path(identifier)?;
        program_icon_png(&path)
    }
}
