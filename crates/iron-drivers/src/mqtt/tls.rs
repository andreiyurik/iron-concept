use std::sync::{Arc, Mutex, PoisonError};

use iron_config::protocol::opcua::Fingerprint;
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::client::WebPkiServerVerifier;
use tokio_rustls::rustls::crypto::{aws_lc_rs, verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use tokio_rustls::{client::TlsStream, TlsConnector};

#[derive(Debug)]
enum Trust {
    Only(Fingerprint),
    PublicAuthorities(Arc<WebPkiServerVerifier>),
}

#[derive(Debug)]
struct Verifier {
    trust: Trust,
    provider: Arc<CryptoProvider>,
    rejected: Mutex<Option<(Fingerprint, String)>>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let seen = Fingerprint(Sha256::digest(certificate).into());
        let verdict = match &self.trust {
            Trust::Only(pinned) if *pinned == seen => Ok(ServerCertVerified::assertion()),
            Trust::Only(_) => Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)),
            Trust::PublicAuthorities(verifier) => verifier.verify_server_cert(certificate, intermediates, name, ocsp, now),
        };
        if let Err(e) = &verdict {
            let cause = match self.trust {
                Trust::Only(_) => "not the certificate named in config/connections.yaml".to_string(),
                Trust::PublicAuthorities(_) => e.to_string(),
            };
            *self.rejected.lock().unwrap_or_else(PoisonError::into_inner) = Some((seen, cause));
        }
        verdict
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, certificate, signed, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, certificate, signed, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

pub enum Failed {
    Untrusted(Fingerprint, String),
    Handshake(String),
}

pub struct Tls {
    connector: TlsConnector,
    verifier: Arc<Verifier>,
    name: ServerName<'static>,
}

impl Tls {
    pub fn to(host: &str, pinned: Option<Fingerprint>) -> Result<Tls, String> {
        let name = ServerName::try_from(host.to_string()).map_err(|_| format!("'{host}' is not a name a certificate can be for"))?;
        let provider = Arc::new(aws_lc_rs::default_provider());
        let trust = match pinned {
            Some(fingerprint) => Trust::Only(fingerprint),
            None => {
                let roots = Arc::new(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() });
                let verifier = WebPkiServerVerifier::builder_with_provider(roots, Arc::clone(&provider)).build();
                Trust::PublicAuthorities(verifier.map_err(|e| e.to_string())?)
            }
        };
        let verifier = Arc::new(Verifier { trust, provider: Arc::clone(&provider), rejected: Mutex::new(None) });
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(Arc::clone(&verifier) as Arc<dyn ServerCertVerifier>)
            .with_no_client_auth();
        Ok(Tls { connector: TlsConnector::from(Arc::new(config)), verifier, name })
    }

    pub async fn handshake(&self, tcp: TcpStream) -> Result<TlsStream<TcpStream>, Failed> {
        self.connector.connect(self.name.clone(), tcp).await.map_err(|e| {
            let rejected = self.verifier.rejected.lock().unwrap_or_else(PoisonError::into_inner).take();
            rejected.map_or_else(|| Failed::Handshake(e.to_string()), |(seen, cause)| Failed::Untrusted(seen, cause))
        })
    }
}
