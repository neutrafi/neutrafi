fn main() {
    cc::Build::new()
        .file("src/live.m")
        .file("src/measurement.m")
        .flag("-fobjc-arc")
        .flag("-Wno-deprecated-declarations")
        .compile("nf_live");
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rerun-if-changed=src/live.m");
    println!("cargo:rerun-if-changed=src/measurement.m");
}
