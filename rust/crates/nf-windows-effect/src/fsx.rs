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

    pub fn open_write_existing(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(false)
            .truncate(false)
            .open(path)
    }
}

pub use imp::{is_reparse, open_read, open_write_existing};

/// A regular file that is not a link.
pub fn is_plain_file(meta: &std::fs::Metadata) -> bool {
    meta.is_file() && !is_reparse(meta)
}
