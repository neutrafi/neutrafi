fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo:rerun-if-changed=src/macos/shim.m");
    println!("cargo:rerun-if-changed=build.rs");

    if target_os != "macos" {
        return;
    }

    cc::Build::new()
        .file("src/macos/shim.m")
        .flag("-fobjc-arc")
        .flag("-Wno-deprecated-declarations")
        .compile("nf_devices");

    println!("cargo:rustc-link-lib=framework=CoreAudio");
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=AppKit");
}
