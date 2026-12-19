use super::*;

#[test]
fn split_exec_follows_the_desktop_entry_quoting_rules() {
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("", vec![]),
        ("   ", vec![]),
        ("app --flag", vec!["app", "--flag"]),
        ("  spaced   out  ", vec!["spaced", "out"]),
        (r#"'/opt/My App/bin' --x"#, vec!["/opt/My App/bin", "--x"]),
        (
            r#""/opt/with space/app" "a b""#,
            vec!["/opt/with space/app", "a b"],
        ),
        (r"a\ b", vec!["a b"]),
        (r#""say \"hi\"""#, vec![r#"say "hi""#]),
        (r#""keep\n""#, vec![r"keep\n"]),
        (r"'single\back'", vec![r"single\back"]),
        (r"trailing\", vec![r"trailing\"]),
        (r"'' x", vec!["", "x"]),
    ];
    for (input, want) in cases {
        assert_eq!(split_exec(input), want, "input {input:?}");
    }
}

#[test]
fn basename_keeps_the_last_path_part() {
    let cases = [
        ("/usr/bin/app", "app"),
        ("app", "app"),
        ("/opt/app/", ""),
        ("", ""),
    ];
    for (token, want) in cases {
        assert_eq!(basename(token), want, "token {token:?}");
    }
}

#[test]
fn exec_program_skips_env_assignments_and_flags_to_find_the_program() {
    let cases = [
        ("/usr/bin/firefox %u", Some("firefox")),
        ("env FOO=1 -u BAR /opt/app/run", Some("run")),
        ("env -- prog x", Some("prog")),
        ("env --chdir /tmp prog", Some("prog")),
        ("env -i VAR=1 tool", Some("tool")),
        ("env", None),
        ("", None),
    ];
    for (exec, want) in cases {
        assert_eq!(exec_program(exec).as_deref(), want, "exec {exec:?}");
    }
}

#[test]
fn exec_program_reads_the_command_inside_a_flatpak_launch() {
    let cases = [
        ("flatpak run --command=sh org.example.App", Some("sh")),
        (
            "flatpak run --command /usr/bin/bash org.example.App",
            Some("bash"),
        ),
        ("flatpak run org.example.App", None),
        ("flatpak", None),
    ];
    for (exec, want) in cases {
        assert_eq!(exec_program(exec).as_deref(), want, "exec {exec:?}");
    }
}

#[test]
fn desktop_entry_reads_only_the_main_group() {
    let text = "\
# comment before any group
[Desktop Entry]
Name = Example Player
Icon=example-icon
Exec=\"/opt/example/bin\" --play %U
StartupWMClass=example.player
NoEquals
Unknown=kept out
[Desktop Action Quit]
Name=Quit
Exec=example --quit
[Desktop Entry]
Name=Second copy
";
    let entry = parse_desktop_entry(text).expect("main group");
    assert_eq!(entry.name.as_deref(), Some("Example Player"));
    assert_eq!(entry.icon.as_deref(), Some("example-icon"));
    assert_eq!(
        entry.exec.as_deref(),
        Some("\"/opt/example/bin\" --play %U")
    );
    assert_eq!(entry.startup_wm_class.as_deref(), Some("example.player"));
}

#[test]
fn desktop_entry_without_a_main_group_is_none_and_empty_values_are_kept() {
    assert!(parse_desktop_entry("[Desktop Action Only]\nName=X\n").is_none());
    assert!(parse_desktop_entry("").is_none());
    let entry = parse_desktop_entry("[Desktop Entry]\nName=\n").expect("entry");
    assert_eq!(entry.name.as_deref(), Some(""));
    assert!(entry.icon.is_none());
}
