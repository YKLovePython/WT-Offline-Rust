//! TLS for the local server: the network hook sends the game's https connections here, and
//! they are answered with a self-signed certificate made on first start.
//!
//! The certificate is only ever presented to the game; it is never installed in the system's
//! certificate store. Files live in `<data folder>/tls/server.crt` and `server.key` (PEM).

use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;

use crate::error::{Result, ServerError};

const FOLDER: &str = "tls";
const KEY_FILE: &str = "server.key";
const CERTIFICATE_FILE: &str = "server.crt";
const COMMON_NAME: &str = "WTOffline local server";

/// Load the server certificate and key, creating them on first start.
pub fn load_or_create_credentials(data_folder: &Path) -> Result<Arc<ServerConfig>> {
    let folder = data_folder.join(FOLDER);
    let key_path = folder.join(KEY_FILE);
    let certificate_path = folder.join(CERTIFICATE_FILE);
    if !key_path.exists() || !certificate_path.exists() {
        create(&folder, &key_path, &certificate_path)?;
    }

    let certificates: Vec<CertificateDer<'static>> =
        rustls_pemfile::certs(&mut BufReader::new(fs::File::open(&certificate_path)?))
            .collect::<std::result::Result<_, _>>()
            .map_err(|error| {
                ServerError::Message(format!(
                    "{}: {error}; delete the tls folder to make a new certificate",
                    certificate_path.display()
                ))
            })?;
    if certificates.is_empty() {
        return Err(ServerError::Message(format!(
            "{}: no certificate; delete the tls folder to make a new one",
            certificate_path.display()
        )));
    }
    let key = rustls_pemfile::private_key(&mut BufReader::new(fs::File::open(&key_path)?))
        .map_err(|error| {
            ServerError::Message(format!(
                "{}: {error}; delete the tls folder to make a new key",
                key_path.display()
            ))
        })?
        .ok_or_else(|| {
            ServerError::Message(format!(
                "{}: no private key; delete the tls folder to make a new one",
                key_path.display()
            ))
        })?;

    server_config(certificates, key)
}

fn server_config(
    certificates: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<ServerConfig>> {
    #[allow(deprecated)] // ring is the provider that builds with the Windows GNU toolchain
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certificates, key)?;
    Ok(Arc::new(config))
}

fn create(folder: &Path, key_path: &Path, certificate_path: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    let key_pair = rcgen::KeyPair::generate()?;
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new())?;
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, COMMON_NAME);
    params.not_before = rcgen::date_time_ymd(2020, 1, 1);
    params.not_after = rcgen::date_time_ymd(2046, 1, 1);
    let certificate = params.self_signed(&key_pair)?;
    fs::write(key_path, key_pair.serialize_pem())?;
    fs::write(certificate_path, certificate.pem())?;
    Ok(())
}

/// The PEM files of the server certificate, for tests and diagnostics.
pub fn credential_paths(data_folder: &Path) -> (PathBuf, PathBuf) {
    let folder = data_folder.join(FOLDER);
    (folder.join(CERTIFICATE_FILE), folder.join(KEY_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_is_made_once_and_reused() {
        let folder = tempfile::tempdir().unwrap();
        let (certificate_path, key_path) = credential_paths(folder.path());
        assert!(!certificate_path.exists());

        let first = load_or_create_credentials(folder.path()).unwrap();
        assert!(certificate_path.exists());
        assert!(key_path.exists());
        let certificate = fs::read(&certificate_path).unwrap();

        let second = load_or_create_credentials(folder.path()).unwrap();
        assert_eq!(certificate, fs::read(&certificate_path).unwrap());
        assert_eq!(first.alpn_protocols, second.alpn_protocols);
    }
}
