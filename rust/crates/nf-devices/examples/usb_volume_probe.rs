//! Read-only USB volume probe (macOS). Prints USB devices, matched CoreAudio
//! outputs and the selected control's GET_CUR value. Never sends SET_CUR.
//! Run: `cargo run -p nf-devices --example usb_volume_probe`

#[cfg(target_os = "macos")]
fn main() {
    match nf_devices::usb_probe_report() {
        Ok(report) => print!("{report}"),
        Err(error) => eprintln!("probe failed: {error}"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("usb_volume_probe runs on macOS only");
}
