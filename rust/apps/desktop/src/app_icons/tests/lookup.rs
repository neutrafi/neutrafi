#![cfg(target_os = "linux")]

use super::*;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

type Files<'a> = Vec<(&'a str, &'a str)>;

fn lookup_in(name: &str, files: &[(&str, &str)], identifier: &str) -> Option<String> {
    let root = Fixture::new(name);
    for (file, text) in files {
        write(root.0.join("share/applications").join(file), text);
    }
    find_desktop_entry(identifier, &fixture_paths(&root.0))
}

fn assert_skipped(name: &str, setup: impl FnOnce(&Path)) {
    let root = Fixture::new(name);
    let apps = root.0.join("share/applications");
    fs::create_dir_all(&apps).unwrap();
    setup(&apps);
    assert_eq!(
        find_desktop_entry("target", &fixture_paths(&root.0)),
        None,
        "{name}"
    );
}

#[test]
fn default_paths_fall_back_to_root_and_the_system_data_dirs() {
    let paths = LinuxPaths::from_values(None, None, None);
    assert_eq!(
        paths.pixmaps,
        [
            "/pixmaps",
            "/usr/local/share/pixmaps",
            "/usr/share/pixmaps",
            "/flatpak/exports/share/pixmaps",
            "/var/lib/flatpak/exports/share/pixmaps",
        ]
        .map(PathBuf::from)
    );
    assert_eq!(paths.icons.len(), 5, "no home means no ~/.icons");
    assert!(!paths.icons.iter().any(|path| path.ends_with(".icons")));
}

#[test]
fn empty_data_dirs_count_as_unset_and_empty_parts_are_skipped() {
    let defaults = LinuxPaths::from_values(None, None, None);
    let empty = LinuxPaths::from_values(None, Some(String::new()), None);
    assert_eq!(empty.applications, defaults.applications);

    let gaps = LinuxPaths::from_values(None, Some("::/opt/share:".to_string()), None);
    assert_eq!(
        gaps.applications,
        [
            "/applications",
            "/opt/share/applications",
            "/flatpak/exports/share/applications",
            "/var/lib/flatpak/exports/share/applications",
        ]
        .map(PathBuf::from)
    );
}

#[test]
fn split_exec_keeps_a_trailing_backslash_inside_quotes() {
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("\"abc\\", vec!["abc\\"]),
        ("'abc\\", vec!["abc\\"]),
        ("\"a\\b\" c", vec!["a\\b", "c"]),
    ];
    for (input, want) in cases {
        assert_eq!(split_exec(input), want, "input {input:?}");
    }
}

#[test]
fn desktop_entry_ranks_file_name_then_wm_class_then_program_then_name() {
    let cases: Vec<(Files, Option<&str>)> = vec![
        (
            vec![("a.desktop", "[Desktop Entry]\nName=Target\nIcon=by-name\n")],
            Some("by-name"),
        ),
        (
            vec![
                (
                    "a-name.desktop",
                    "[Desktop Entry]\nName=Target\nIcon=name\n",
                ),
                (
                    "b-prog.desktop",
                    "[Desktop Entry]\nExec=env A=1 /opt/TARGET --x\nIcon=prog\n",
                ),
            ],
            Some("prog"),
        ),
        (
            vec![
                (
                    "a-prog.desktop",
                    "[Desktop Entry]\nExec=/usr/bin/target\nIcon=prog\n",
                ),
                (
                    "b-wm.desktop",
                    "[Desktop Entry]\nStartupWMClass=Target\nIcon=wm\n",
                ),
            ],
            Some("wm"),
        ),
        (
            vec![
                (
                    "a-wm.desktop",
                    "[Desktop Entry]\nStartupWMClass=target\nIcon=wm\n",
                ),
                ("target.desktop", "[Desktop Entry]\nIcon=file\n"),
            ],
            Some("file"),
        ),
        (
            vec![("other.desktop", "[Desktop Entry]\nName=Other\nIcon=other\n")],
            None,
        ),
    ];
    for (index, (files, want)) in cases.into_iter().enumerate() {
        let name = format!("rank-{index}");
        let got = lookup_in(&name, &files, "Target");
        assert_eq!(got.as_deref(), want, "case {index}");
    }
}

#[test]
fn desktop_entry_keeps_the_first_directory_that_reaches_the_best_tier() {
    let root = Fixture::new("dir-order");
    write(
        root.0.join("first/app.desktop"),
        "[Desktop Entry]\nName=Target\nIcon=first-name\n",
    );
    write(
        root.0.join("second/app.desktop"),
        "[Desktop Entry]\nStartupWMClass=target\nIcon=second-wm\n",
    );
    write(
        root.0.join("third/app.desktop"),
        "[Desktop Entry]\nStartupWMClass=target\nIcon=third-wm\n",
    );
    let paths = LinuxPaths {
        applications: vec![
            root.0.join("first"),
            root.0.join("second"),
            root.0.join("third"),
        ],
        icons: Vec::new(),
        pixmaps: Vec::new(),
    };
    assert_eq!(
        find_desktop_entry("target", &paths).as_deref(),
        Some("second-wm")
    );
}

#[test]
fn desktop_entry_search_skips_a_missing_directory_and_reads_upper_case_extensions() {
    let root = Fixture::new("missing-dir");
    write(
        root.0.join("share/applications/App.DESKTOP"),
        "[Desktop Entry]\nName=Target\nIcon=upper\n",
    );
    let paths = LinuxPaths {
        applications: vec![root.0.join("absent"), root.0.join("share/applications")],
        icons: Vec::new(),
        pixmaps: Vec::new(),
    };
    assert_eq!(
        find_desktop_entry("target", &paths).as_deref(),
        Some("upper")
    );
}

#[test]
fn desktop_entry_search_skips_every_unreadable_or_foreign_file() {
    assert_skipped("skip-dir", |apps| {
        write(apps.join("target.desktop/inner"), "x");
    });
    assert_skipped("skip-utf8", |apps| {
        let mut bytes = b"[Desktop Entry]\nName=Target\nIcon=bad\n".to_vec();
        bytes.push(0xff);
        write(apps.join("target.desktop"), bytes);
    });
    assert_skipped("skip-oversize", |apps| {
        let mut bytes = b"[Desktop Entry]\nName=Target\nIcon=bad\n".to_vec();
        bytes.resize(MAX_ICON_BYTES as usize + 1, b'#');
        write(apps.join("target.desktop"), bytes);
    });
    assert_skipped("skip-no-main", |apps| {
        write(
            apps.join("target.desktop"),
            "[Desktop Action Quit]\nName=Target\nIcon=bad\n",
        );
    });
    assert_skipped("skip-extension", |apps| {
        write(
            apps.join("target.txt"),
            "[Desktop Entry]\nName=Target\nIcon=bad\n",
        );
    });
    assert_skipped("skip-dangling-link", |apps| {
        std::os::unix::fs::symlink(apps.join("gone"), apps.join("target.desktop")).unwrap();
    });
    assert_skipped("skip-non-utf8-stem", |apps| {
        let name = OsStr::from_bytes(b"\xff.desktop");
        write(apps.join(name), "[Desktop Entry]\nName=Target\nIcon=bad\n");
    });
}

#[test]
fn icon_data_url_accepts_only_png_and_svg_files_that_exist() {
    let root = Fixture::new("icon-ext");
    let bytes = b"abc";
    let cases = [
        ("a.PNG", Some(data_url("image/png", bytes))),
        ("b.svg", Some(data_url("image/svg+xml", bytes))),
        ("c.gif", None),
        ("d", None),
    ];
    for (file, want) in cases {
        write(root.0.join(file), bytes);
        assert_eq!(icon_data_url_from_file(&root.0.join(file)), want, "{file}");
    }
    assert_eq!(icon_data_url_from_file(&root.0.join("e.png")), None);
}

#[test]
fn icon_file_ok_rejects_folders_missing_and_oversize_files() {
    let root = Fixture::new("icon-ok");
    fs::create_dir_all(root.0.join("folder")).unwrap();
    write(root.0.join("small.png"), [1_u8]);
    write(
        root.0.join("big.png"),
        vec![0_u8; MAX_ICON_BYTES as usize + 1],
    );
    assert!(!icon_file_ok(&root.0.join("folder")));
    assert!(!icon_file_ok(&root.0.join("missing.png")));
    assert!(icon_file_ok(&root.0.join("small.png")));
    assert!(!icon_file_ok(&root.0.join("big.png")));
}

#[test]
fn icon_candidates_prefer_png_and_keep_an_explicit_extension() {
    let root = Fixture::new("candidates");
    let dir = root.0.join("apps");
    write(dir.join("app.svg"), b"<svg/>");
    write(dir.join("app.png"), [1_u8]);
    write(dir.join("svg-only.svg"), b"<svg/>");
    fs::create_dir_all(dir.join("folder.png")).unwrap();

    assert_eq!(icon_candidates(&dir, "app"), Some(dir.join("app.png")));
    assert_eq!(icon_candidates(&dir, "app.svg"), Some(dir.join("app.svg")));
    assert_eq!(
        icon_candidates(&dir, "svg-only"),
        Some(dir.join("svg-only.svg"))
    );
    assert_eq!(icon_candidates(&dir, "app.gif"), None);
    assert_eq!(icon_candidates(&dir, "missing"), None);
    assert_eq!(icon_candidates(&dir, "folder"), None);
}

#[test]
fn parse_icon_size_accepts_only_square_sizes() {
    let cases = [
        ("48x48", Some(48)),
        ("16x16@2", Some(16)),
        ("48x40", None),
        ("0x0", None),
        ("scalable", None),
        ("48", None),
        ("symbolic", None),
        ("ax8", None),
        ("48x48x", None),
    ];
    for (dir_name, want) in cases {
        assert_eq!(parse_icon_size(dir_name), want, "dir {dir_name:?}");
    }
}

#[test]
fn resolve_icon_value_rejects_blank_and_relative_path_values() {
    let paths = LinuxPaths::default();
    assert_eq!(resolve_icon_value("", &paths), None);
    assert_eq!(resolve_icon_value("   ", &paths), None);
    assert_eq!(resolve_icon_value("icons/app.png", &paths), None);
}

#[test]
fn resolve_icon_value_picks_largest_small_size_when_none_reach_64() {
    let root = Fixture::new("small-sizes");
    let hicolor = root.0.join("share/icons/hicolor");
    write(hicolor.join("16x16/apps/app.png"), [16_u8]);
    write(hicolor.join("48x48/apps/app.png"), [48_u8]);
    write(hicolor.join("32x32/apps/app.png"), [32_u8]);
    let paths = fixture_paths(&root.0);
    assert_eq!(resolve_icon_value("app", &paths), Some(png_data_url(&[48])));
}

#[test]
fn resolve_icon_value_takes_the_first_scalable_icon_root() {
    let root = Fixture::new("scalable-roots");
    write(
        root.0.join("a/hicolor/scalable/apps/app.svg"),
        b"<svg id=\"a\"/>",
    );
    write(
        root.0.join("b/hicolor/scalable/apps/app.svg"),
        b"<svg id=\"b\"/>",
    );
    let paths = LinuxPaths {
        applications: Vec::new(),
        icons: vec![root.0.join("a"), root.0.join("b")],
        pixmaps: Vec::new(),
    };
    assert_eq!(
        resolve_icon_value("app", &paths),
        Some(data_url("image/svg+xml", b"<svg id=\"a\"/>"))
    );
}

#[test]
fn resolve_icon_value_ignores_non_square_and_non_size_folders() {
    let root = Fixture::new("sized-folders");
    let hicolor = root.0.join("share/icons/hicolor");
    write(hicolor.join("16x17/apps/app.png"), [1_u8]);
    write(hicolor.join("symbolic/apps/app.png"), [1_u8]);
    write(
        hicolor
            .join(OsStr::from_bytes(b"\xff"))
            .join("apps/app.png"),
        [1_u8],
    );
    assert_eq!(resolve_icon_value("app", &fixture_paths(&root.0)), None);

    write(hicolor.join("48x48@2/apps/app.png"), [48_u8]);
    assert_eq!(
        resolve_icon_value("app", &fixture_paths(&root.0)),
        Some(png_data_url(&[48]))
    );
}
