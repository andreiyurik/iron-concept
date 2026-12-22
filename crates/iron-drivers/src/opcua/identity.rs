use std::path::{Path, PathBuf};

use opcua_crypto::{ApplicationCertificateKind, CertificateStore, PrivateKey, X509Data, X509};
use opcua_types::ApplicationDescription;

pub const APPLICATION_NAME: &str = "IRON";
pub const APPLICATION_URI: &str = "urn:iron:client";
pub const DIRECTORY: &str = "opcua";
pub const CERTIFICATE_FILE: &str = "client.der";
pub const KEY_FILE: &str = "client.key.pem";
const VALID_DAYS: u32 = 20 * 365;

#[derive(Clone)]
pub struct Identity {
    pub certificate: X509,
    pub key: PrivateKey,
    pub path: PathBuf,
}

pub fn load_or_create(data_dir: &Path) -> Result<Identity, String> {
    let path = data_dir.join(DIRECTORY).join(CERTIFICATE_FILE);
    let key_path = data_dir.join(DIRECTORY).join(KEY_FILE);
    if !path.exists() && !key_path.exists() {
        let application = ApplicationDescription {
            application_uri: APPLICATION_URI.into(),
            application_name: APPLICATION_NAME.into(),
            ..Default::default()
        };
        let mut data = X509Data::from((application, None));
        data.certificate_duration_days = VALID_DAYS;
        CertificateStore::create_certificate_and_key(ApplicationCertificateKind::RSA, &data, false, &path, &key_path)?;
    }
    let unusable = |path: &Path, e: String| {
        format!("{}: {e}; IRON never replaces a certificate it cannot read: restore the pair or remove both files", path.display())
    };
    let bytes = |path: &Path| std::fs::read(path).map_err(|e| unusable(path, e.to_string()));
    let certificate = X509::from_der(&bytes(&path)?).map_err(|e| unusable(&path, e.to_string()))?;
    let key = PrivateKey::from_pem(&bytes(&key_path)?).map_err(|_| unusable(&key_path, "not a private key".to_string()))?;
    Ok(Identity { certificate, key, path })
}
