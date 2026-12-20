//! WirePlumber version parsing, the config layout it selects, and the restart
//! check. Every command answer is canned; no program runs.

use super::super::format_config::Layout;
use super::super::format_env::{ensure_restartable, layout, parse_version, CommandRunner};
use crate::types::DeviceError;

/// A runner that answers every command with one canned result.
#[derive(Debug)]
struct Canned(Result<String, DeviceError>);

impl CommandRunner for Canned {
    fn run(&self, _program: &str, _args: &[&str]) -> Result<String, DeviceError> {
        self.0.clone()
    }
}

fn answer(text: &str) -> Canned {
    Canned(Ok(text.to_string()))
}

#[test]
fn version_is_read_from_the_compiled_line() {
    assert_eq!(
        parse_version(
            "wireplumber\nCompiled with libwireplumber 0.5.21\nLinked with libwireplumber 0.5.21\n"
        ),
        Some((0, 5))
    );
    assert_eq!(parse_version("wireplumber 0.4.17\n"), Some((0, 4)));
    assert_eq!(parse_version("no version here"), None);
    assert_eq!(parse_version(""), None);
}

#[test]
fn wireplumber_05_and_later_use_conf_fragments() {
    let runner = answer("Compiled with libwireplumber 0.5.21\n");
    assert_eq!(layout(&runner).unwrap(), Layout::Conf05);
}

#[test]
fn wireplumber_04_uses_lua_fragments() {
    let runner = answer("wireplumber 0.4.17\n");
    assert_eq!(layout(&runner).unwrap(), Layout::Lua04);
}

#[test]
fn an_older_wireplumber_is_refused_with_its_version() {
    let error = layout(&answer("wireplumber 0.3.9\n")).unwrap_err();
    assert!(error.is_unsupported());
    assert!(
        error.to_string().contains("WirePlumber 0.3 is too old"),
        "{error}"
    );
}

#[test]
fn a_newer_major_wireplumber_is_not_called_too_old() {
    let error = layout(&answer("wireplumber 1.0.2\n")).unwrap_err();
    assert!(error.is_unsupported());
    let text = error.to_string();
    assert!(
        text.contains("Neutrafi does not support WirePlumber 1.0 yet"),
        "{text}"
    );
    assert!(!text.contains("too old"), "{text}");
}

#[test]
fn an_unreadable_version_is_refused() {
    assert!(layout(&answer("")).unwrap_err().is_unsupported());
    let missing = Canned(Err(DeviceError::platform_unsupported(
        "`wireplumber` was not found.".to_string(),
    )));
    assert!(layout(&missing).unwrap_err().is_unsupported());
}

#[test]
fn a_loaded_service_can_be_restarted() {
    assert!(ensure_restartable(&answer("loaded\n")).is_ok());
}

#[test]
fn a_missing_service_is_refused_with_a_plain_reason() {
    let error = ensure_restartable(&answer("not-found\n")).unwrap_err();
    assert!(error.is_unsupported());
    assert!(error.to_string().contains("wireplumber.service"), "{error}");
}
