mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use common::{add_user, credentials, exchange, fixture, http_text, options, request, Answer, Captured, PASSWORD};
use iron_domain::auth::Role;
use iron_runtime::tls::{CERT_FILE, KEY_FILE, TLS_DIR};
use iron_runtime::Error;
use serde_json::json;
use tokio::net::TcpStream;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

const TAGS: &str = "plant:\n  level: { source: \"sim://sine:0:100:4s\", type: float64, unit: \"%\", scan_rate: 100ms, range: [0, 100] }\n";
const LAN_HOST: &str = "192.0.2.40:4443";

fn connector(cert: &std::path::Path) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from_pem_file(cert).unwrap()).unwrap();
    let config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

async fn tls_request(tls: &TlsConnector, port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Answer {
    let tcp = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).await.unwrap();
    let stream = tls.connect(ServerName::try_from("localhost").unwrap(), tcp).await.unwrap();
    exchange(stream, &http_text(LAN_HOST, method, path, headers, body)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_010_016_017_021_off_loopback_the_server_speaks_tls_only_with_a_kept_self_signed_certificate() {
    let log = Captured::install(Vec::new());
    let f = fixture("auth-tls", &[("config/tags/plant.yaml", TAGS)]);
    let mut o = options(&f);
    o.sim = false;
    o.listen = "0.0.0.0:0".parse().unwrap();
    let site = iron_runtime::start(o.clone()).await.unwrap();
    let port = site.address.port();
    let fingerprint = site.fingerprint.clone().expect("a TLS listener reports its fingerprint");
    let text = log.text();
    assert!(text.contains(&format!("fingerprint_sha256={fingerprint}")), "{text}");
    let command = format!("iron user add NAME --role admin --data-dir {}`", f.data.display());
    assert!(text.contains("no user can log in yet") && text.contains(&command), "{text}");
    let cert = f.data.join(TLS_DIR).join(CERT_FILE);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(f.data.join(TLS_DIR).join(KEY_FILE)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the key is its owner's only");
    }
    let plain = request(SocketAddr::from(([127, 0, 0, 1], port)), "GET", "/api/v1/health", &[], None).await;
    assert_ne!(plain.status, 200, "no plain HTTP off loopback: {}", plain.head);

    let tls = connector(&cert);
    let health = tls_request(&tls, port, "GET", "/api/v1/health", &[], None).await;
    assert_eq!(health.status, 200, "any Host is accepted over TLS: {}", health.body);
    add_user(&f, "anna", Role::Operator);
    let json = ("Content-Type", "application/json");
    let foreign = tls_request(
        &tls,
        port,
        "POST",
        "/api/v1/login",
        &[json, ("Origin", "http://192.0.2.40:4443")],
        Some(&credentials("anna", PASSWORD)),
    )
    .await;
    assert_eq!((foreign.status, foreign.json()["error"]["code"].clone()), (403, json!("origin")), "the origin of a TLS listener is https");
    let own = tls_request(
        &tls,
        port,
        "POST",
        "/api/v1/login",
        &[json, ("Origin", "https://192.0.2.40:4443")],
        Some(&credentials("anna", PASSWORD)),
    )
    .await;
    assert_eq!(own.status, 200, "{}", own.body);
    let set = own.header("set-cookie").unwrap();
    assert!(set.starts_with("__Host-iron_session=") && set.contains("; Secure"), "{set}");
    let cookie = common::cookie_of(&own);
    let session = tls_request(&tls, port, "GET", "/api/v1/session", &[("Cookie", &cookie)], None).await;
    assert_eq!(session.json(), json!({ "identity": "anna", "role": "operator" }));
    site.shutdown().await.unwrap();

    let again = iron_runtime::start(o.clone()).await.unwrap();
    assert_eq!(again.fingerprint.as_deref(), Some(fingerprint.as_str()), "the certificate is made once and reused");
    again.shutdown().await.unwrap();

    std::fs::write(&cert, "not a certificate").unwrap();
    match iron_runtime::start(o).await {
        Err(Error::Refused(message)) => assert!(message.contains("cert.pem") && message.contains("never replaces"), "{message}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("the site started with an unreadable certificate"),
    }
    assert_eq!(std::fs::read_to_string(&cert).unwrap(), "not a certificate", "an unreadable pair is refused, never replaced");
}
