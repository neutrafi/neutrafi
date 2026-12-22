//! `cargo xtask` entry point.
//!
//! nice-plug-xtask's bundler always writes `com.nice-plug.<package>` as the
//! macOS CLAP bundle identifier and a `1.0.0` version (it has no `bundler.toml`
//! field for either yet). We fix both after bundling so the shipped bundle
//! carries the Neutrafi identifier and the crate version, then re-sign it.

#[cfg(target_os = "macos")]
const BUNDLE_NAME: &str = "Neutrafi Monitor Correction";
#[cfg(target_os = "macos")]
const BUNDLE_IDENTIFIER: &str = "com.neutrafi.monitor-correction";

fn main() -> nice_plug_xtask::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    nice_plug_xtask::main_with_args("cargo xtask", args)?;
    fix_macos_bundle_metadata()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn fix_macos_bundle_metadata() -> nice_plug_xtask::Result<()> {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    let bundle = Path::new("target/bundled").join(format!("{BUNDLE_NAME}.clap"));
    let plist = bundle.join("Contents/Info.plist");
    if !plist.is_file() {
        return Ok(());
    }

    let version = env!("CARGO_PKG_VERSION");
    let contents = fs::read_to_string(&plist)?;
    let contents = contents
        .replace("com.nice-plug.nf-plugin", BUNDLE_IDENTIFIER)
        .replace(
            "<string>1.0.0</string>",
            &format!("<string>{version}</string>"),
        );
    fs::write(&plist, contents)?;

    // Editing Info.plist invalidates the linker signature.
    let status = Command::new("codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(&bundle)
        .status()?;
    if !status.success() {
        let message = format!("could not re-sign '{}'", bundle.display());
        return Err(std::io::Error::other(message).into());
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn fix_macos_bundle_metadata() -> nice_plug_xtask::Result<()> {
    Ok(())
}
