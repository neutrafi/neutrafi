fn main() {
    // The crate is empty on other systems; the shim needs Apple's SDK.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    cc::Build::new()
        .file("src/aggregate.m")
        .file("src/live.m")
        .file("src/live_listeners.m")
        .file("src/app_taps.m")
        .file("src/measurement.m")
        .file("src/measurement_devices.m")
        .file("src/measurement_playback.m")
        .file("src/group.m")
        .file("src/mute.m")
        .flag("-fobjc-arc")
        .flag("-Wno-deprecated-declarations")
        .compile("nf_live");
    link_clang_runtime();
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rerun-if-changed=src/aggregate.m");
    println!("cargo:rerun-if-changed=src/aggregate.h");
    println!("cargo:rerun-if-changed=src/live.m");
    println!("cargo:rerun-if-changed=src/live_listeners.m");
    println!("cargo:rerun-if-changed=src/live_private.h");
    println!("cargo:rerun-if-changed=src/app_taps.m");
    println!("cargo:rerun-if-changed=src/app_taps.h");
    println!("cargo:rerun-if-changed=src/measurement.m");
    println!("cargo:rerun-if-changed=src/measurement_devices.m");
    println!("cargo:rerun-if-changed=src/measurement_playback.m");
    println!("cargo:rerun-if-changed=src/measurement_private.h");
    println!("cargo:rerun-if-changed=src/group.m");
    println!("cargo:rerun-if-changed=src/mute.m");
}

/// `@available` checks compile to `__isPlatformVersionAtLeast` when the
/// deployment target is older than the SDK (Tauri bundles set 14.2). That
/// symbol lives in clang's runtime, which rustc does not link by default.
fn link_clang_runtime() {
    let compiler = cc::Build::new().get_compiler();
    let Ok(output) = std::process::Command::new(compiler.path())
        .arg("--print-resource-dir")
        .output()
    else {
        return;
    };
    let resource_dir = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let darwin = std::path::Path::new(&resource_dir).join("lib/darwin");
    if darwin.join("libclang_rt.osx.a").exists() {
        println!("cargo:rustc-link-search=native={}", darwin.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
}
