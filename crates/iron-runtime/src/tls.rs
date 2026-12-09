use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::{version, ServerConfig};
use tokio_rustls::TlsAcceptor;

use crate::{restrict, Error, OWNER_ONLY_DIRECTORY};

pub const TLS_DIR: &str = "tls";
pub const CERT_FILE: &str = "cert.pem";
pub const KEY_FILE: &str = "key.pem";
pub const OWNER_ONLY_FILE: u32 = 0o600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Given,
    Made,
    Reused,
}

impl Origin {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Origin::Given => "given",
            Origin::Made => "self-signed, made now",
            Origin::Reused => "self-signed",
        }
    }
}

pub struct Tls {
    pub acceptor: TlsAcceptor,
    pub fingerprint: String,
    pub origin: Origin,
    pub pair: Pair,
}

fn refused(what: &Path, e: &dyn std::fmt::Display) -> Error {
    Error::Refused(format!("{}: {e}", what.display()))
}

fn write_owner_only(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(OWNER_ONLY_FILE);
    }
    options.open(path)?.write_all(bytes)
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    let name = nix::unistd::gethostname().ok()?.into_string().ok()?;
    let usable = !name.is_empty() && name != "localhost" && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    usable.then_some(name)
}

#[cfg(not(unix))]
fn host_name() -> Option<String> {
    None
}

fn names(listen: IpAddr, host: Option<String>) -> Vec<String> {
    let mut names = vec!["localhost".to_string()];
    if !listen.is_unspecified() {
        names.push(listen.to_string());
    }
    if let Some(host) = host {
        if !host.contains('.') {
            names.push(format!("{host}.local"));
        }
        names.push(host);
    }
    names
}

fn make_self_signed(dir: &Path, pair: &Pair, listen: IpAddr) -> Result<(), Error> {
    let made = rcgen::generate_simple_self_signed(names(listen, host_name())).map_err(|e| refused(&pair.cert, &e))?;
    std::fs::create_dir_all(dir).map_err(|e| refused(dir, &e))?;
    restrict(dir, OWNER_ONLY_DIRECTORY).map_err(|e| refused(dir, &e))?;
    write_owner_only(&pair.key, made.signing_key.serialize_pem().as_bytes()).map_err(|e| refused(&pair.key, &e))?;
    std::fs::write(&pair.cert, made.cert.pem()).map_err(|e| {
        let _ = std::fs::remove_file(&pair.key);
        refused(&pair.cert, &e)
    })
}

fn fingerprint(cert: &CertificateDer<'_>) -> String {
    Sha256::digest(cert.as_ref()).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

fn load(pair: &Pair) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), Error> {
    let hint = "IRON never replaces a certificate it cannot read; fix or remove the pair";
    let certs = CertificateDer::pem_file_iter(&pair.cert)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|e| refused(&pair.cert, &format!("{e}; {hint}")))?;
    if certs.is_empty() {
        return Err(refused(&pair.cert, &format!("no certificate in the file; {hint}")));
    }
    let key = PrivateKeyDer::from_pem_file(&pair.key).map_err(|e| refused(&pair.key, &format!("{e}; {hint}")))?;
    Ok((certs, key))
}

pub fn prepare(given: Option<Pair>, data_dir: &Path, listen: IpAddr) -> Result<Tls, Error> {
    let dir = data_dir.join(TLS_DIR);
    let (pair, origin) = match given {
        Some(pair) => (pair, Origin::Given),
        None => {
            let pair = Pair { cert: dir.join(CERT_FILE), key: dir.join(KEY_FILE) };
            if pair.cert.exists() || pair.key.exists() {
                (pair, Origin::Reused)
            } else {
                make_self_signed(&dir, &pair, listen)?;
                (pair, Origin::Made)
            }
        }
    };
    let (certs, key) = load(&pair)?;
    let fingerprint = fingerprint(&certs[0]);
    let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_protocol_versions(&[&version::TLS13, &version::TLS12])
        .and_then(|b| b.with_no_client_auth().with_single_cert(certs, key))
        .map_err(|e| refused(&pair.cert, &e))?;
    Ok(Tls { acceptor: TlsAcceptor::from(Arc::new(config)), fingerprint, origin, pair })
}

#[cfg(test)]
mod tests {
    use iron_testkit::dir::TempDir;

    use super::*;

    #[test]
    fn req_sec_017_the_self_signed_certificate_names_the_listen_address_and_the_host() {
        let lan: IpAddr = "192.0.2.40".parse().unwrap();
        assert_eq!(names(lan, Some("barn".into())), ["localhost", "192.0.2.40", "barn.local", "barn"]);
        assert_eq!(names("0.0.0.0".parse().unwrap(), None), ["localhost"]);
        assert_eq!(names("::".parse().unwrap(), Some("barn.farm.lan".into())), ["localhost", "barn.farm.lan"]);
    }

    #[cfg(unix)]
    #[test]
    fn req_sec_017_a_certificate_that_cannot_be_written_leaves_no_lone_key() {
        let data = TempDir::new("tls-lone-key");
        let dir = data.join(TLS_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(data.join("missing").join(CERT_FILE), dir.join(CERT_FILE)).unwrap();
        assert!(prepare(None, data.path(), "0.0.0.0".parse().unwrap()).is_err());
        assert!(!dir.join(KEY_FILE).exists(), "a later start would reuse a pair with no certificate");
    }
}
