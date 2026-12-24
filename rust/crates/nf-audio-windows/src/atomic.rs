//! Replacing a file in one step. The setup's backups, the app's settings files
//! and the effect's state files are all written this way.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How often, and how far apart, a refused replacement is tried: 100 ms in all.
const REPLACE_TRIES: u32 = 10;
const REPLACE_POLL: Duration = Duration::from_millis(10);
/// Windows' ERROR_SHARING_VIOLATION, which std gives no kind of its own.
const SHARING_VIOLATION: i32 = 32;

/// Writes `bytes` to a new file beside `path` and renames it over `path`, so a reader or a
/// power cut finds the old content or the new content, never a part of it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path names no file",
        ));
    };
    let temp = folder.join(format!(
        ".{}.{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    // `create_new` never opens a link another user planted at the temporary name.
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| replace(&temp, path));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Renames `from` over `to`. Windows refuses that while a reader or a virus scanner has one of
/// them open without sharing its deletion, so a refusal is tried again: "Access is denied" is
/// about `to`, and a sharing violation about `from`.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let held = |error: &io::Error| {
        error.kind() == io::ErrorKind::PermissionDenied
            || cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION)
    };
    let mut tries = REPLACE_TRIES;
    loop {
        match fs::rename(from, to) {
            Err(error) if held(&error) && tries > 1 => {
                tries -= 1;
                std::thread::sleep(REPLACE_POLL);
            }
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_file_that_is_being_read_is_replaced_in_one_step() {
        let dir = std::env::temp_dir().join(format!("nf-atomic-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("folder");
        let path = dir.join("live.json");
        write_atomic(&path, b"first").expect("first");
        let mut open = fs::File::open(&path).expect("open");
        let reader = std::thread::spawn(move || {
            std::thread::sleep(REPLACE_POLL * 3);
            let mut seen = String::new();
            open.read_to_string(&mut seen).expect("read");
            seen
        });
        write_atomic(&path, b"second").expect("replace");
        assert_eq!(
            reader.join().expect("reader"),
            "first",
            "the reader gets a whole file"
        );
        assert_eq!(fs::read(&path).expect("read"), b"second");
        assert_eq!(fs::read_dir(&dir).expect("list").count(), 1);
        fs::remove_dir_all(dir).expect("remove");
    }

    #[cfg(windows)]
    #[test]
    fn a_new_file_that_a_scanner_holds_is_renamed_when_it_lets_go() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let dir = std::env::temp_dir().join(format!("nf-atomic-held-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("folder");
        let (temp, path) = (dir.join("new.tmp"), dir.join("live.json"));
        fs::write(&path, b"first").expect("first");
        fs::write(&temp, b"second").expect("second");
        let held = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&temp)
            .expect("hold");
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(REPLACE_POLL * 3);
            drop(held);
        });
        replace(&temp, &path).expect("replace");
        scanner.join().expect("scanner");
        assert_eq!(fs::read(&path).expect("read"), b"second");
        fs::remove_dir_all(dir).expect("remove");
    }

    #[test]
    fn a_failed_write_keeps_the_old_file_and_leaves_no_temporary_one() {
        let dir = std::env::temp_dir().join(format!("nf-atomic-fail-{}", std::process::id()));
        // A folder at the target path cannot be replaced by a file.
        fs::create_dir_all(dir.join("live.json")).expect("folder");
        write_atomic(&dir.join("live.json"), b"x").expect_err("refused");
        assert_eq!(fs::read_dir(&dir).expect("list").count(), 1);
        fs::remove_dir_all(dir).expect("remove");
    }
}
