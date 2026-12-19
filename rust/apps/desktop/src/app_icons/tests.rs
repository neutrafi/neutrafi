use super::linux::*;
use super::*;
use std::fs;
use std::path::PathBuf;

mod desktop_entry;
mod lookup;

pub(super) struct Fixture(PathBuf);
impl Fixture {
    pub(super) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nf-app-icons-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn write(path: PathBuf, contents: impl AsRef<[u8]>) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

pub(super) fn fixture_paths(root: &Path) -> LinuxPaths {
    LinuxPaths {
        applications: vec![root.join("share/applications")],
        icons: vec![root.join("share/icons")],
        pixmaps: vec![root.join("share/pixmaps")],
    }
}

#[test]
pub(super) fn shortens_helper_bundle_ids_but_not_below_two_parts() {
    assert_eq!(
        bundle_id_candidates("com.google.Chrome.helper"),
        vec![
            "com.google.Chrome.helper",
            "com.google.Chrome",
            "com.google"
        ]
    );
    assert_eq!(
        bundle_id_candidates("com.example.app.helper.renderer"),
        vec![
            "com.example.app.helper.renderer",
            "com.example.app.helper",
            "com.example.app",
            "com.example"
        ]
    );
    assert_eq!(bundle_id_candidates("com.example"), vec!["com.example"]);
    assert_eq!(bundle_id_candidates("spotify"), vec!["spotify"]);
}

#[test]
pub(super) fn cache_file_name_is_a_hash_not_the_identifier() {
    assert_eq!(
        cache_file_name("com.example.player"),
        "8f805091770497ca3a68e2bffcd708aa25812f8ff768d01fb7eabacfb8919748.png"
    );
    let name = cache_file_name("../../evil/../path");
    assert!(!name.contains("evil"));
    assert!(!name.contains('/'));
    assert!(name.ends_with(".png"));
}

#[test]
pub(super) fn png_encoder_writes_a_valid_rgba_png() {
    let png = encode_png_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 128]);
    assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 2);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 1);
    assert_eq!(png[25], 6);
}

#[test]
pub(super) fn path_builder_follows_xdg_and_flatpak_exports() {
    let root = Fixture::new("paths");
    let home = root.0.join("home");
    let data_home = home.join(".local/share");
    let paths = LinuxPaths::from_values(
        Some(data_home.clone()),
        Some("/opt/share:/usr/share".to_string()),
        Some(home.clone()),
    );
    assert_eq!(paths.applications[0], data_home.join("applications"));
    assert!(paths
        .applications
        .contains(&PathBuf::from("/opt/share/applications")));
    assert!(paths
        .applications
        .contains(&data_home.join("flatpak/exports/share/applications")));
    assert!(paths.applications.contains(&PathBuf::from(
        "/var/lib/flatpak/exports/share/applications"
    )));
    assert!(paths
        .icons
        .contains(&PathBuf::from("/var/lib/flatpak/exports/share/icons")));
    assert!(paths.icons.contains(&home.join(".icons")));
    assert!(paths.icons.contains(&PathBuf::from("/opt/share/icons")));
    assert!(paths.pixmaps.contains(&PathBuf::from("/usr/share/pixmaps")));
}

#[test]
pub(super) fn matches_flatpak_id_by_file_name_and_icon_name() {
    let root = Fixture::new("flatpak");
    let png = [1_u8, 2, 3, 4];
    write(
            root.0.join("share/applications/org.fixture.Music.desktop"),
            "[Desktop Entry]\nName=Fixture Music\nExec=/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=fixture-music org.fixture.Music\nIcon=org.fixture.Music\n",
        );
    write(
        root.0
            .join("share/icons/hicolor/128x128/apps/org.fixture.Music.png"),
        png,
    );
    let url = linux_lookup("org.fixture.Music", &fixture_paths(&root.0)).unwrap();
    assert_eq!(url, png_data_url(&png));
}

#[test]
pub(super) fn matches_wm_class_and_returns_svg_data_url() {
    let root = Fixture::new("wmclass");
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"64\" height=\"64\"/></svg>";
    write(
            root.0.join("share/applications/fixture-player.desktop"),
            "[Desktop Entry]\nName=Fixture Player\nStartupWMClass=FixturePlayerWM\nExec=/usr/bin/something-else\nIcon=fixture-icon\n",
        );
    write(
        root.0
            .join("share/icons/hicolor/scalable/apps/fixture-icon.svg"),
        svg,
    );
    let url = linux_lookup("fixtureplayerwm", &fixture_paths(&root.0)).unwrap();
    assert_eq!(url, data_url("image/svg+xml", svg));
}

#[test]
pub(super) fn matches_exec_program_through_env() {
    let root = Fixture::new("env");
    let png = [9_u8, 8, 7];
    write(
            root.0.join("share/applications/env-app.desktop"),
            "[Desktop Entry]\nName=Env App\nExec=env SOME_VAR=1 /usr/bin/fixture-env-app --flag %U\nIcon=env-icon\n",
        );
    write(
        root.0.join("share/icons/hicolor/64x64/apps/env-icon.png"),
        png,
    );
    let url = linux_lookup("FIXTURE-ENV-APP", &fixture_paths(&root.0)).unwrap();
    assert_eq!(url, png_data_url(&png));
}

#[test]
pub(super) fn matches_application_name_and_prefers_nearest_size() {
    let root = Fixture::new("sizes");
    let small = [1_u8];
    let near = [2_u8];
    let large = [3_u8];
    write(
        root.0.join("share/applications/named.desktop"),
        "[Desktop Entry]\nName=Fixture Named App\nExec=/usr/bin/named\nIcon=named-icon\n",
    );
    write(
        root.0.join("share/icons/hicolor/48x48/apps/named-icon.png"),
        small,
    );
    write(
        root.0
            .join("share/icons/hicolor/128x128/apps/named-icon.png"),
        large,
    );
    write(
        root.0.join("share/icons/hicolor/64x64/apps/named-icon.png"),
        near,
    );
    write(
        root.0
            .join("share/icons/hicolor/scalable/apps/named-icon.svg"),
        b"<svg/>",
    );
    let url = linux_lookup("fixture named app", &fixture_paths(&root.0)).unwrap();
    assert_eq!(url, png_data_url(&near));
}

#[test]
pub(super) fn absolute_icon_path_is_read_directly() {
    let root = Fixture::new("absolute");
    let png = [4_u8, 3, 2, 1];
    let icon = root.0.join("icons/absolute.png");
    write(icon.clone(), png);
    write(
        root.0.join("share/applications/absolute.desktop"),
        format!(
            "[Desktop Entry]\nName=Absolute\nExec=/usr/bin/absolute\nIcon={}\n",
            icon.display()
        ),
    );
    let url = linux_lookup("absolute", &fixture_paths(&root.0)).unwrap();
    assert_eq!(url, png_data_url(&png));
}

#[test]
pub(super) fn missing_icon_and_oversize_file_return_none() {
    let root = Fixture::new("missing");
    write(
        root.0.join("share/applications/missing.desktop"),
        "[Desktop Entry]\nName=Missing\nExec=/usr/bin/missing\nIcon=fixture-missing-icon\n",
    );
    assert_eq!(linux_lookup("missing", &fixture_paths(&root.0)), None);

    write(
        root.0.join("share/applications/oversize.desktop"),
        "[Desktop Entry]\nName=Oversize\nExec=/usr/bin/oversize\nIcon=oversize-icon\n",
    );
    write(
        root.0
            .join("share/icons/hicolor/64x64/apps/oversize-icon.png"),
        vec![0_u8; MAX_ICON_BYTES as usize + 1],
    );
    assert_eq!(linux_lookup("oversize", &fixture_paths(&root.0)), None);
}

#[cfg(unix)]
#[test]
pub(super) fn symlink_to_folder_is_refused() {
    let root = Fixture::new("link");
    let folder = root.0.join("folder.png");
    fs::create_dir_all(&folder).unwrap();
    let link = root.0.join("link.png");
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    write(
        root.0.join("share/applications/link.desktop"),
        format!(
            "[Desktop Entry]\nName=Link\nExec=/usr/bin/link\nIcon={}\n",
            link.display()
        ),
    );
    assert_eq!(linux_lookup("link", &fixture_paths(&root.0)), None);
}

#[test]
pub(super) fn filename_match_beats_wm_class_match() {
    let root = Fixture::new("priority");
    let png = [7_u8, 7, 7];
    write(
            root.0.join("share/applications/wm-first.desktop"),
            "[Desktop Entry]\nName=Other\nStartupWMClass=fixture-target\nExec=/usr/bin/other\nIcon=wrong\n",
        );
    write(
        root.0.join("share/applications/fixture-target.desktop"),
        "[Desktop Entry]\nName=Target\nExec=/usr/bin/target\nIcon=right\n",
    );
    write(
        root.0.join("share/icons/hicolor/64x64/apps/wrong.png"),
        [0_u8, 0, 0],
    );
    write(root.0.join("share/icons/hicolor/64x64/apps/right.png"), png);
    let url = linux_lookup("fixture-target", &fixture_paths(&root.0)).unwrap();
    assert_eq!(url, png_data_url(&png));
}

#[test]
pub(super) fn cache_round_trip_and_expiry() {
    let root = Fixture::new("cache");
    let path = root.0.join("app-icons").join(cache_file_name("app.exe"));
    assert_eq!(read_cache(&path), None);
    write_cache(&path, b"png-bytes").unwrap();
    assert_eq!(read_cache(&path), Some(b"png-bytes".to_vec()));

    let old = std::time::SystemTime::now() - ICON_CACHE_MAX_AGE - ICON_CACHE_MAX_AGE;
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(old).unwrap();
    assert_eq!(read_cache(&path), None);
    assert!(!path.exists());
}
