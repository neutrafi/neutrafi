#[cfg(target_os = "linux")]
use super::setsid;
#[cfg(windows)]
use super::windows_console;
use super::{Path, PathBuf, ProcessCommand, Stdio};

/// Attach to the parent console on Windows release builds so CLI output shows
/// up in cmd and PowerShell while redirected output and pipes keep working.
pub fn attach_console() {
    #[cfg(windows)]
    windows_console::attach_parent_console();
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn bundle_path(executable: &Path) -> Option<PathBuf> {
    // macOS names the program as it was called, and that may be a link in `/usr/local/bin`.
    executable
        .canonicalize()
        .unwrap_or_else(|_| executable.to_path_buf())
        .ancestors()
        .find(|ancestor| {
            ancestor
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf)
}

/// Start the desktop app hidden in the tray and detached from this terminal.
pub fn launch_hidden() -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("could not find the Neutrafi executable: {error}"))?;
    #[cfg(target_os = "macos")]
    {
        if let Some(bundle) = bundle_path(&executable) {
            let status = ProcessCommand::new("/usr/bin/open")
                .arg("-g")
                .arg(&bundle)
                .arg("--args")
                .arg("--hidden")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|error| format!("could not start Neutrafi with open: {error}"))?;
            if !status.success() {
                return Err(format!(
                    "`/usr/bin/open` failed to start Neutrafi ({status})"
                ));
            }
            return Ok(());
        }
        ProcessCommand::new(&executable)
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let mut command = ProcessCommand::new(&executable);
        command
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: `pre_exec` runs the closure in the forked child before `exec`,
        // where only async-signal-safe calls are allowed. `setsid` is
        // async-signal-safe, and the closure does not allocate on either path:
        // `last_os_error` only reads errno. It captures nothing, so it borrows
        // no parent state that could be invalid in the child.
        unsafe {
            command.pre_exec(|| {
                if setsid() == -1 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        command
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        windows_console::keep_output_handles_private();
        ProcessCommand::new(&executable)
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        ProcessCommand::new(&executable)
            .arg("--hidden")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start Neutrafi: {error}"))?;
        Ok(())
    }
}
