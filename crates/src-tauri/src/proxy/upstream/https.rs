use std::sync::{Arc, OnceLock};

use gilvave_core::proxy::ProxyFailure;
use rustls::{
    ClientConfig,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
#[cfg(not(target_os = "android"))]
use rustls_platform_verifier::Verifier;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::{BoxedStream, ResolvedUpstream, http};

static EXTRA_CA_PEM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/extra_ca.pem"));
static TLS_CONNECTOR: OnceLock<Result<TlsConnector, String>> = OnceLock::new();

pub async fn connect_https_proxy(
    tcp: TcpStream,
    upstream: &ResolvedUpstream,
    target_host: &str,
    target_port: u16,
) -> Result<BoxedStream, ProxyFailure> {
    let connector = get_tls_connector().map_err(|detail| ProxyFailure::TlsError { detail })?;
    let host_owned = upstream.endpoint.host.as_str().to_string();
    let server_name = ServerName::try_from(host_owned).map_err(|_| ProxyFailure::TlsError {
        detail: "Invalid HTTPS proxy host for TLS SNI".to_string(),
    })?;

    let tls_stream = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        connector.connect(server_name, tcp),
    )
    .await
    .map_err(|_| ProxyFailure::Timeout)?
    .map_err(|e| ProxyFailure::TlsError {
        detail: format!("TLS handshake with HTTPS proxy failed: {e}"),
    })?;

    http::handshake_http_connect(tls_stream, upstream, target_host, target_port).await
}

pub async fn verify_tls_handshake(
    stream: BoxedStream,
    server_host: &str,
) -> Result<(), ProxyFailure> {
    let connector = get_tls_connector().map_err(|detail| ProxyFailure::TlsError { detail })?;
    let host_bare = server_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(server_host)
        .to_string();
    let server_name = ServerName::try_from(host_bare).map_err(|_| ProxyFailure::TlsError {
        detail: "Invalid server host for TLS SNI verification".to_string(),
    })?;

    let _tls = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        connector.connect(server_name, stream),
    )
    .await
    .map_err(|_| ProxyFailure::Timeout)?
    .map_err(|e| ProxyFailure::TlsError {
        detail: format!("Server TLS handshake through proxy failed: {e}"),
    })?;

    Ok(())
}

fn get_tls_connector() -> Result<TlsConnector, String> {
    match TLS_CONNECTOR.get_or_init(build_tls_connector) {
        Ok(c) => Ok(c.clone()),
        Err(e) => Err(e.clone()),
    }
}

fn build_tls_connector() -> Result<TlsConnector, String> {
    build_client_config(vec![b"http/1.1".to_vec()])
        .map(|config| TlsConnector::from(Arc::new(config)))
}

pub fn build_client_config(alpn_protocols: Vec<Vec<u8>>) -> Result<ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let extra_roots = parse_extra_ca_certs();

    let verifier = build_verifier(extra_roots, Arc::clone(&provider))?;
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("Failed configuring TLS versions: {e}"))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();

    config.alpn_protocols = alpn_protocols;
    Ok(config)
}

fn parse_extra_ca_certs() -> Vec<CertificateDer<'static>> {
    if EXTRA_CA_PEM.is_empty() {
        return Vec::new();
    }
    CertificateDer::pem_slice_iter(EXTRA_CA_PEM)
        .filter_map(Result::ok)
        .collect()
}

#[cfg(not(target_os = "android"))]
fn build_verifier(
    extra_roots: Vec<CertificateDer<'static>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
) -> Result<Arc<dyn rustls::client::danger::ServerCertVerifier>, String> {
    let verifier = if extra_roots.is_empty() {
        Verifier::new(provider)
    } else {
        Verifier::new_with_extra_roots(extra_roots.clone(), provider)
    }
    .map_err(|e| format!("Failed building platform TLS verifier: {e}"))?;
    let inner: Arc<dyn rustls::client::danger::ServerCertVerifier> = Arc::new(verifier);
    #[cfg(debug_assertions)]
    if !extra_roots.is_empty() {
        return Ok(Arc::new(PinnedExtraCaVerifier {
            inner,
            pinned_extra_ders: extra_roots,
        }));
    }
    let _ = extra_roots;
    Ok(inner)
}

#[cfg(target_os = "android")]
fn build_verifier(
    extra_roots: Vec<CertificateDer<'static>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
) -> Result<Arc<dyn rustls::client::danger::ServerCertVerifier>, String> {
    let mut store = rustls::RootCertStore::empty();
    store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for cert in &extra_roots {
        let _ = store.add(cert.clone());
    }
    let webpki =
        rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(store), provider)
            .build()
            .map_err(|e| format!("Failed building Android WebPKI TLS verifier: {e}"))?;

    #[cfg(debug_assertions)]
    if !extra_roots.is_empty() {
        return Ok(Arc::new(PinnedExtraCaVerifier {
            inner: webpki,
            pinned_extra_ders: extra_roots,
        }));
    }

    let _ = extra_roots;
    Ok(webpki)
}

#[cfg(debug_assertions)]
#[derive(Debug)]
struct PinnedExtraCaVerifier {
    inner: Arc<dyn rustls::client::danger::ServerCertVerifier>,
    pinned_extra_ders: Vec<CertificateDer<'static>>,
}

#[cfg(debug_assertions)]
impl rustls::client::danger::ServerCertVerifier for PinnedExtraCaVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        match self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Ok(verified) => Ok(verified),
            Err(err) => {
                // Bundled self-signed dev certs with CA:TRUE trigger CaUsedAsEndEntity in webpki;
                // accept only an exact DER match against a build-time pinned extra certificate.
                if self
                    .pinned_extra_ders
                    .iter()
                    .any(|pinned| pinned.as_ref() == end_entity.as_ref())
                {
                    Ok(rustls::client::danger::ServerCertVerified::assertion())
                } else {
                    Err(err)
                }
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}
