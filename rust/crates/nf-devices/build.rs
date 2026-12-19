fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo:rerun-if-changed=src/macos/shim.m");
    println!("cargo:rerun-if-changed=src/macos/shim_volume.m");
    println!("cargo:rerun-if-changed=src/macos/shim_processes.m");
    println!("cargo:rerun-if-changed=src/macos/shim_monitor.m");
    println!("cargo:rerun-if-changed=src/macos/shim_format.m");
    println!("cargo:rerun-if-changed=src/macos/shim_private.h");
    println!("cargo:rerun-if-changed=src/macos/usb.c");
    println!("cargo:rerun-if-changed=src/macos/midi.c");
    println!("cargo:rerun-if-changed=build.rs");

    if target_os != "macos" {
        return;
    }

    cc::Build::new()
        .file("src/macos/shim.m")
        .file("src/macos/shim_volume.m")
        .file("src/macos/shim_processes.m")
        .file("src/macos/shim_monitor.m")
        .file("src/macos/shim_format.m")
        .flag("-fobjc-arc")
        .flag("-Wno-deprecated-declarations")
        .compile("nf_devices");
    // Legacy IOUSBLib (non-seize); deprecated but the only non-exclusive path.
    cc::Build::new()
        .file("src/macos/usb.c")
        .flag("-Wno-deprecated-declarations")
        .compile("nf_usb");
    // CoreMIDI transport for MIDI-controlled hardware volume (midi_volume.rs).
    cc::Build::new()
        .file("src/macos/midi.c")
        .flag("-Wno-deprecated-declarations")
        .compile("nf_midi");

    link_clang_runtime();
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=IOKit");
    println!("cargo:rustc-link-lib=framework=CoreMIDI");
    println!("cargo:rustc-link-lib=framework=CoreFoundation");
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
