use super::*;
use std::path::PathBuf;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nf-remote-tls-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_new_identity_for_a_lost_certificate_or_key_says_why() {
    let dir = temp_dir("lost");
    let first = TlsIdentity::load_or_generate(&dir, &[]).unwrap();
    assert_eq!(first.damage(), None, "a first start lost nothing");
    for lost in [KEY_FILE, CERT_FILE] {
        let before = TlsIdentity::load_or_generate(&dir, &[]).unwrap();
        fs::remove_file(dir.join(lost)).unwrap();
        let after = TlsIdentity::load_or_generate(&dir, &[]).unwrap();
        assert_ne!(after.pin(), before.pin());
        assert!(after.damage().is_some(), "without {lost}");
    }
    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_a_restored_or_replaced_key() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("rights");
    let key = dir.join(KEY_FILE);
    let widen = || fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    let rights = || fs::metadata(&key).unwrap().permissions().mode() & 0o777;
    TlsIdentity::load_or_generate(&dir, &[]).unwrap();

    // Restored from a backup that did not keep the rights.
    widen();
    TlsIdentity::load_or_generate(&dir, &[]).unwrap();
    assert_eq!(rights(), 0o600, "a key that is kept");

    widen();
    fs::remove_file(dir.join(CERT_FILE)).unwrap();
    TlsIdentity::load_or_generate(&dir, &[]).unwrap();
    assert_eq!(rights(), 0o600, "a key that is replaced");
    let _ = fs::remove_dir_all(dir);
}
