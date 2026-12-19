//! The desktop's TLS identity: persistence, the pin it advertises and the
//! fingerprint helpers.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests fail by panicking"
)]

#[allow(
    dead_code,
    reason = "each test binary uses only part of the shared helpers"
)]
mod common;

use common::*;
use nf_remote_server::{fingerprint_of, TlsIdentity};

#[tokio::test]
async fn the_persisted_identity_is_the_one_the_server_pins() {
    let (server, _backend, dir) = start_server("tls-identity").await;
    let identity = TlsIdentity::load_or_generate(&dir, &[]).unwrap();
    assert_eq!(
        format!("sha256:{}", identity.fingerprint_hex()),
        server.pin(),
        "the advertised pin is the stored certificate's fingerprint"
    );
    assert_eq!(identity.pin(), server.pin());

    let again = TlsIdentity::load_or_generate(&dir, &[]).unwrap();
    assert_eq!(again.fingerprint_hex(), identity.fingerprint_hex());
    server.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn debug_output_shows_the_fingerprint_and_no_key_material() {
    let dir = temp_dir("tls-debug");
    let identity = TlsIdentity::load_or_generate(&dir, &[]).unwrap();
    let debug = format!("{identity:?}");
    assert!(debug.starts_with("TlsIdentity"));
    assert!(debug.contains(identity.fingerprint_hex()));
    assert!(!debug.contains("PRIVATE"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn fingerprint_of_is_the_lowercase_sha256_of_the_certificate_bytes() {
    let der = b"not really a certificate";
    assert_eq!(fingerprint_of(der), sha256_hex(der));
    assert_eq!(fingerprint_of(der).len(), 64);
    assert_ne!(fingerprint_of(der), fingerprint_of(b"another"));
}
