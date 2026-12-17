fn main() {
    println!("cargo:rerun-if-changed=src/app_icons/macos.m");
    println!("cargo:rerun-if-changed=src/window_chrome.m");
    println!("cargo:rerun-if-changed=src/media_keys/macos.m");
    println!("cargo:rerun-if-changed=src/osd/macos.m");
    println!("cargo:rerun-if-changed=src/panel.m");
    println!("cargo:rerun-if-changed=src/tray/appearance.m");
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
    tauri_build::build()
}
