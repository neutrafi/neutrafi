fn main() {
    println!("cargo:rerun-if-changed=src/app_icons/macos.m");
    println!("cargo:rerun-if-changed=src/window_chrome.m");
    println!("cargo:rerun-if-changed=src/media_keys/macos.m");
    println!("cargo:rerun-if-changed=src/osd/macos.m");
    println!("cargo:rerun-if-changed=src/panel.m");
    println!("cargo:rerun-if-changed=src/tray/appearance.m");
    println!("cargo:rerun-if-changed=windows-app-manifest.xml");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/app_icons/macos.m")
            .file("src/window_chrome.m")
            .file("src/media_keys/macos.m")
            .file("src/osd/macos.m")
            .file("src/panel.m")
            .file("src/tray/appearance.m")
            .flag("-fobjc-arc")
            .compile("neutrafi_desktop_native");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=ApplicationServices");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let windows = tauri_build::WindowsAttributes::new()
            .app_manifest(include_str!("windows-app-manifest.xml"));
        tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
            .expect("failed to run tauri-build");
    } else {
        tauri_build::build();
    }
}
