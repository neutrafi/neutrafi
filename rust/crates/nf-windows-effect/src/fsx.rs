//! File access that never follows a link. `live\` is writable by every local
//! user, so a planted link must never send this DLL to another file.

#[cfg(windows)]
mod imp {
    use std::fs::{File, Metadata, OpenOptions};
    use std::io;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::Path;

    /// `FILE_ATTRIBUTE_REPARSE_POINT`: a symbolic link, junction or other reparse point.
    const REPARSE_POINT: u32 = 0x0400;
    /// `FILE_FLAG_OPEN_REPARSE_POINT`: open the link itself, never its target.
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    pub fn is_reparse(meta: &Metadata) -> bool {
        meta.file_attributes() & REPARSE_POINT != 0
    }

    pub fn open_read(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(path)
    }

    pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };

        static NEXT: AtomicU64 = AtomicU64::new(0);
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "state path has no folder")
        })?;
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "state path has no name"))?;
        let temp = parent.join(format!(
            ".{}.{}.{}.tmp",
            name.to_string_lossy(),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let write = || -> io::Result<()> {
            use std::io::Write;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        };
        if let Err(error) = write() {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        let from: Vec<u16> = OsStr::new(&temp).encode_wide().chain([0]).collect();
        let to: Vec<u16> = OsStr::new(path).encode_wide().chain([0]).collect();
        // SAFETY: both paths are NUL-terminated UTF-16 buffers that live for the call.
        let moved = unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if let Err(error) = moved {
            let _ = std::fs::remove_file(&temp);
            return Err(io::Error::from(error));
        }
        Ok(())
    }

    /// Opens an existing file for writing without creating or truncating it.
    pub fn open_write_existing(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(false)
            .truncate(false)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(path)
    }
}

#[cfg(not(windows))]
mod imp {
    use std::fs::{File, Metadata, OpenOptions};
    use std::io;
    use std::path::Path;

    pub fn is_reparse(_meta: &Metadata) -> bool {
        false
    }

    pub fn open_read(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "state path has no folder")
        })?;
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "state path has no name"))?;
        let temp = parent.join(format!(
            ".{}.{}.{}.tmp",
            name.to_string_lossy(),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if let Err(error) = std::fs::write(&temp, bytes) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        if let Err(error) = std::fs::rename(&temp, path) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        Ok(())
    }

    pub fn open_write_existing(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(false)
            .truncate(false)
            .open(path)
    }
}

pub use imp::{is_reparse, open_read, open_write_existing, write_atomic};

/// A regular file that is not a link.
pub fn is_plain_file(meta: &std::fs::Metadata) -> bool {
    meta.is_file() && !is_reparse(meta)
}
