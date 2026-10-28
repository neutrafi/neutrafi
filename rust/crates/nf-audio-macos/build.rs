fn main() {
    cc::Build::new()
        .file("src/live.m")
        .flag("-fobjc-arc")
        .flag("-Wno-deprecated-declarations")
        .compile("nf_live");
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    println!("cargo:rustc-link-lib=framework=Foundation");
}
