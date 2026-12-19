use super::super::*;
use std::ffi::OsString;

#[test]
fn runtime_socket_path_needs_an_absolute_runtime_dir() {
    assert_eq!(
        runtime_socket_path(Some(OsString::from("/run/user/1000"))),
        Some(PathBuf::from(
            "/run/user/1000/com.neutrafi.eq/control-ipc.sock"
        ))
    );
    assert_eq!(runtime_socket_path(Some(OsString::from("run"))), None);
    assert_eq!(runtime_socket_path(None), None);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_socket_path_falls_back_from_data_home_to_home() {
    let lookup = |pairs: &[(&str, &str)]| {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| OsString::from(value))
        }
    };
    // A relative XDG_DATA_HOME is ignored in favour of $HOME/.local/share.
    assert_eq!(
        linux_default_socket_path(lookup(&[
            ("XDG_DATA_HOME", "relative/data"),
            ("HOME", "/home/dev"),
        ])),
        Some(PathBuf::from(
            "/home/dev/.local/share/com.neutrafi.eq/run/control-ipc.sock"
        ))
    );
    assert_eq!(
        linux_default_socket_path(lookup(&[("XDG_DATA_HOME", "/data")])),
        Some(PathBuf::from("/data/com.neutrafi.eq/run/control-ipc.sock"))
    );
    assert_eq!(linux_default_socket_path(lookup(&[])), None);
}
