//! Self-signed TLS identity and a fingerprint-pinned client config.
//!
//! The desktop generates one ECDSA P-256 key pair on first use and persists
//! the DER-encoded certificate and PKCS#8 key under the app-data directory
//! with owner-only permissions. The phone receives the SHA-256 of the DER leaf
//! certificate through the QR/mDNS and pins it; the self-signed chain is never
//! trusted on its own.
//!
//! The private key is file-protected here. A future hardening step is to move
//! it to the OS keychain/Keystore (protocol §12.2); that is an OS integration
//! task, not a protocol change.

#[cfg(unix)]
use crate::store::make_private;
use crate::store::{constant_time_eq, hex_lower, sha256_hex, write_private_file};
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose, SanType,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as RustlsError, ServerConfig, SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::{Arc, Once};

const CERT_FILE: &str = "remote-cert.der";
const KEY_FILE: &str = "remote-key.der";

static INSTALL_PROVIDER: Once = Once::new();

fn crypto_provider() -> CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

/// Install the aws-lc-rs crypto provider once per process.
pub(crate) fn install_crypto_provider() {
    INSTALL_PROVIDER.call_once(|| {
        let _ = crypto_provider().install_default();
    });
}

/// A persisted leaf certificate plus its private key.
#[derive(Clone)]
pub struct TlsIdentity {
    cert_der: Vec<u8>,
    key_der: Vec<u8>,
    fingerprint: String,
    /// Why the files on disk could not be used, when this replaced them.
    damage: Option<String>,
}

impl std::fmt::Debug for TlsIdentity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TlsIdentity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

impl TlsIdentity {
    /// Load the persisted identity, or generate one for this install. Damaged
    /// files are copied to `*.der.bad` and replaced: Remote starts again, and
    /// phones have to pair again because the pin changes.
    ///
    /// `additional_ips` are written into the IP SANs so the advertised LAN
    /// addresses verify if a client also performs hostname validation.
    pub fn load_or_generate(
        data_dir: impl AsRef<Path>,
        additional_ips: &[Ipv4Addr],
    ) -> Result<Self, TlsError> {
        install_crypto_provider();
        let data_dir = data_dir.as_ref();
        fs::create_dir_all(data_dir)?;
        let cert_path = data_dir.join(CERT_FILE);
        let key_path = data_dir.join(KEY_FILE);
        let found = (read_if_present(&cert_path)?, read_if_present(&key_path)?);
        let mut damage = (found.0.is_some() != found.1.is_some())
            .then(|| "the certificate or its key is missing".to_string());
        if let (Some(cert_der), Some(key_der)) = found {
            let identity = Self {
                fingerprint: sha256_hex(&cert_der),
                cert_der,
                key_der,
                damage: None,
            };
            let Err(error) = identity.server_config() else {
                // It works either way, so a failure must not stop Remote.
                #[cfg(unix)]
                let _ = make_private(&key_path);
                return Ok(identity);
            };
            write_private_file(&cert_path.with_extension("der.bad"), &identity.cert_der)?;
            write_private_file(&key_path.with_extension("der.bad"), &identity.key_der)?;
            damage = Some(error.to_string());
        }
        let identity = Self {
            damage,
            ..Self::generate(additional_ips)?
        };
        write_private_file(&cert_path, &identity.cert_der)?;
        write_private_file(&key_path, &identity.key_der)?;
        Ok(identity)
    }

    /// Why the identity on disk could not be used, if it could not.
    pub(crate) fn damage(&self) -> Option<&str> {
        self.damage.as_deref()
    }

    fn generate(additional_ips: &[Ipv4Addr]) -> Result<Self, TlsError> {
        let mut params = CertificateParams::new(vec!["localhost".to_string()])?;
        let mut names = DistinguishedName::new();
        names.push(DnType::CommonName, "Neutrafi Remote");
        names.push(DnType::OrganizationName, "Neutrafi");
        params.distinguished_name = names;
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params
            .subject_alt_names
            .push(SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        for ip in additional_ips {
            if !params.subject_alt_names.iter().any(
                |san| matches!(san, SanType::IpAddress(existing) if existing == &IpAddr::V4(*ip)),
            ) {
                params
                    .subject_alt_names
                    .push(SanType::IpAddress(IpAddr::V4(*ip)));
            }
        }

        let key = KeyPair::generate()?;
        let certificate = params.self_signed(&key)?;
        let cert_der = certificate.der().to_vec();
        let key_der = key.serialize_der();
        Ok(Self {
            fingerprint: sha256_hex(&cert_der),
            cert_der,
            key_der,
            damage: None,
        })
    }

    /// `sha256:<64 lowercase hex>` of the DER leaf certificate.
    pub fn pin(&self) -> String {
        format!("sha256:{}", self.fingerprint)
    }

    /// Bare lowercase hex fingerprint, for the mDNS `fp` value.
    pub fn fingerprint_hex(&self) -> &str {
        &self.fingerprint
    }

    /// rustls server configuration for this identity.
    pub fn server_config(&self) -> Result<Arc<ServerConfig>, TlsError> {
        install_crypto_provider();
        let certificates = vec![CertificateDer::from(self.cert_der.clone())];
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_der.clone()));
        let config = ServerConfig::builder_with_provider(Arc::new(crypto_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(certificates, key)
            .map_err(TlsError::Rustls)?;
        Ok(Arc::new(config))
    }
}

/// A file's bytes, or `None` when it does not exist. Any other failure is an
/// error: replacing an identity that cannot be read now would unpair every
/// phone for good.
fn read_if_present(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Client configuration that accepts exactly one leaf fingerprint.
///
/// Protocol §12.2 says hostname validation still applies. This verifier is
/// deliberately pin-first: the QR and mDNS carry the fingerprint, and a pin
/// mismatch is fatal. The certificate's SANs include the advertised local IPs,
/// so a future revision can add hostname checking without changing the wire
/// contract.
pub fn pinned_client_config(pin: &str) -> Result<ClientConfig, TlsError> {
    install_crypto_provider();
    let fingerprint = parse_pin(pin)?;
    let provider = Arc::new(crypto_provider());
    let verifier = Arc::new(PinnedCertVerifier {
        fingerprint,
        provider: provider.clone(),
    });
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth())
}

/// Parse `sha256:<64 lowercase hex>` into raw bytes.
pub fn parse_pin(pin: &str) -> Result<[u8; 32], TlsError> {
    let raw = pin
        .strip_prefix("sha256:")
        .ok_or_else(|| TlsError::InvalidPin(pin.to_string()))?;
    if raw.len() != 64
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(TlsError::InvalidPin(pin.to_string()));
    }
    let mut bytes = [0_u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        let text = &raw[index * 2..index * 2 + 2];
        *byte = u8::from_str_radix(text, 16).map_err(|_| TlsError::InvalidPin(pin.to_string()))?;
    }
    Ok(bytes)
}

#[derive(Debug)]
struct PinnedCertVerifier {
    fingerprint: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        let digest = Sha256::digest(end_entity.as_ref());
        if constant_time_eq(&digest, &self.fingerprint) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(RustlsError::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// TLS setup or pin-parsing failure.
#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    /// Certificate generation failed.
    #[error("certificate generation: {0}")]
    Rcgen(#[from] rcgen::Error),
    /// rustls rejected the certificate or key.
    #[error("TLS configuration: {0}")]
    Rustls(#[from] RustlsError),
    /// Filesystem failure while persisting the identity.
    #[error("TLS identity I/O: {0}")]
    Io(#[from] io::Error),
    /// The pin was not `sha256:<64 lowercase hex>`.
    #[error("invalid certificate pin `{0}`")]
    InvalidPin(String),
}

/// Convenience for tests and diagnostics: the fingerprint of a DER leaf.
pub fn fingerprint_of(cert_der: &[u8]) -> String {
    hex_lower(&Sha256::digest(cert_der))
}

#[cfg(test)]
mod tests;
