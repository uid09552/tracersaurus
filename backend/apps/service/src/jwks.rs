//! Fetching the issuer's key set over HTTPS, for the composition root (an HTTP
//! and TLS client is not an infrastructure-layer dependency,
//! `scripts/check-layers.sh`). ADR 0017: `rustls` with the `ring` provider and
//! the platform's trust store.
//!
//! Certificates are always verified (chain, name, validity); there is no way to
//! switch that off. Plain `http://` is accepted only for loopback, which is what
//! a local identity provider needs, and the service never falls back from HTTPS
//! to HTTP. Addresses that are neither are refused when the source is built, so
//! the service does not start.

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use http_body_util::{BodyExt, Empty, Limited};
use hyper::{Request, Uri, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use serde::Deserialize;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
};
use tokio_rustls::TlsConnector;

use tracersaurus_infrastructure::jwt::{JwkSet, KeyFetchError, KeySource};

/// The largest answer accepted.
const MAX_BODY: usize = 1024 * 1024;

/// Why a key source cannot be built from an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySourceError {
    Unsupported,
    NotLoopback,
    /// An https address, but the platform has no trusted certificate authority.
    NoTrustedRoots,
}

impl std::fmt::Display for KeySourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => {
                "the key set address must be https://host[:port]/path \
                 (or http://localhost[:port]/path)"
            }
            Self::NotLoopback => {
                "plain http is only allowed for localhost, 127.0.0.1 and [::1]; use https"
            }
            Self::NoTrustedRoots => {
                "no trusted certificate authorities found on this system \
                 (install CA certificates, or set SSL_CERT_FILE or SSL_CERT_DIR)"
            }
        })
    }
}

impl std::error::Error for KeySourceError {}

#[derive(Debug, Clone)]
struct Target {
    tls: bool,
    /// `host[:port]` as written, for the Host header.
    authority: String,
    /// The host without brackets, for the certificate name check.
    host: String,
    port: u16,
    path: String,
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

fn parse(url: &str) -> Result<Target, KeySourceError> {
    let uri: Uri = url.parse().map_err(|_| KeySourceError::Unsupported)?;
    let tls = match uri.scheme_str() {
        Some("https") => true,
        Some("http") => false,
        _ => return Err(KeySourceError::Unsupported),
    };
    let authority = uri.authority().ok_or(KeySourceError::Unsupported)?;
    if authority.as_str().contains('@') || authority.host().is_empty() {
        return Err(KeySourceError::Unsupported);
    }
    if !tls && !is_loopback_host(authority.host()) {
        return Err(KeySourceError::NotLoopback);
    }
    let path = uri.path_and_query().map_or("/", |p| p.as_str()).to_owned();
    Ok(Target {
        tls,
        authority: authority.as_str().to_owned(),
        host: authority
            .host()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned(),
        port: authority.port_u16().unwrap_or(if tls { 443 } else { 80 }),
        path,
    })
}

/// The platform's trusted certificate authorities.
fn native_roots() -> RootCertStore {
    let mut store = RootCertStore::empty();
    let found = rustls_native_certs::load_native_certs();
    store.add_parsable_certificates(found.certs);
    store
}

fn tls_config(roots: RootCertStore) -> Result<Arc<ClientConfig>, KeySourceError> {
    if roots.is_empty() {
        return Err(KeySourceError::NoTrustedRoots);
    }
    let config = ClientConfig::builder_with_provider(ring_provider())
        .with_safe_default_protocol_versions()
        .map_err(|_| KeySourceError::NoTrustedRoots)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// The `ring` crypto provider (ADR 0017, option A).
///
/// rustls 0.23.48 deprecated every way to get it ("no support for
/// post-quantum algorithms"). This is the single, approved suppression of the
/// `deprecated` lint in the repository; it goes away with a move to a
/// provider with post-quantum key exchange.
#[allow(deprecated)]
fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

enum Mode {
    Direct(Target),
    /// The issuer's OIDC discovery document names the key set.
    Discover(Target),
}

/// Fetches the key set from a URL, or from the address in the issuer's
/// discovery document.
pub struct HttpKeySource {
    mode: Mode,
    timeout: Duration,
    /// Present when the address (or, for discovery, the issuer) is https.
    tls: Option<Arc<ClientConfig>>,
}

#[derive(Deserialize)]
struct Discovery {
    jwks_uri: String,
}

impl HttpKeySource {
    /// The key set is at `url`, verified against the platform's trust store.
    pub fn direct(url: &str, timeout: Duration) -> Result<Self, KeySourceError> {
        let target = parse(url)?;
        let roots = if target.tls {
            native_roots()
        } else {
            RootCertStore::empty()
        };
        Self::build(Mode::Direct(target), timeout, roots)
    }

    /// The key set is found through `<issuer>/.well-known/openid-configuration`.
    pub fn discovering(issuer: &str, timeout: Duration) -> Result<Self, KeySourceError> {
        let target = parse(&discovery_document(issuer))?;
        let roots = if target.tls {
            native_roots()
        } else {
            RootCertStore::empty()
        };
        Self::build(Mode::Discover(target), timeout, roots)
    }

    /// Like [`Self::direct`] with an explicit set of trusted authorities (for tests; production always uses the system store).
    #[cfg(test)]
    pub fn direct_with_roots(
        url: &str,
        timeout: Duration,
        roots: RootCertStore,
    ) -> Result<Self, KeySourceError> {
        Self::build(Mode::Direct(parse(url)?), timeout, roots)
    }

    /// Like [`Self::discovering`] with an explicit set of trusted authorities (for tests; production always uses the system store).
    #[cfg(test)]
    pub fn discovering_with_roots(
        issuer: &str,
        timeout: Duration,
        roots: RootCertStore,
    ) -> Result<Self, KeySourceError> {
        Self::build(
            Mode::Discover(parse(&discovery_document(issuer))?),
            timeout,
            roots,
        )
    }

    fn build(mode: Mode, timeout: Duration, roots: RootCertStore) -> Result<Self, KeySourceError> {
        let needs_tls = match &mode {
            Mode::Direct(target) | Mode::Discover(target) => target.tls,
        };
        // Without any https address no roots are needed (loopback http only).
        let tls = if needs_tls {
            Some(tls_config(roots)?)
        } else {
            None
        };
        Ok(Self { mode, timeout, tls })
    }

    async fn get(&self, target: &Target) -> Result<Bytes, KeyFetchError> {
        let work = async {
            let stream = TcpStream::connect((target.host.as_str(), target.port))
                .await
                .map_err(|_| KeyFetchError)?;
            if target.tls {
                let config = self.tls.clone().ok_or(KeyFetchError)?;
                let name = ServerName::try_from(target.host.clone()).map_err(|_| KeyFetchError)?;
                let stream = TlsConnector::from(config)
                    .connect(name, stream)
                    .await
                    .map_err(|_| KeyFetchError)?;
                request(stream, target).await
            } else {
                request(stream, target).await
            }
        };
        tokio::time::timeout(self.timeout, work)
            .await
            .map_err(|_| KeyFetchError)?
    }

    async fn fetch_keys(&self) -> Result<JwkSet, KeyFetchError> {
        let keys = match &self.mode {
            Mode::Direct(target) => self.get(target).await?,
            Mode::Discover(document) => {
                let found: Discovery = serde_json::from_slice(&self.get(document).await?)
                    .map_err(|_| KeyFetchError)?;
                let target = parse(&found.jwks_uri).map_err(|_| KeyFetchError)?;
                self.get(&target).await?
            }
        };
        serde_json::from_slice(&keys).map_err(|_| KeyFetchError)
    }
}

fn discovery_document(issuer: &str) -> String {
    format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    )
}

/// One GET over an established connection; the answer must be 200 and small.
async fn request<I>(io: I, target: &Target) -> Result<Bytes, KeyFetchError>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, connection) = http1::handshake(TokioIo::new(io))
        .await
        .map_err(|_| KeyFetchError)?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let request = Request::get(target.path.as_str())
        .header("host", target.authority.as_str())
        .header("accept", "application/json")
        .header("connection", "close")
        .body(Empty::<Bytes>::new())
        .map_err(|_| KeyFetchError)?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|_| KeyFetchError)?;
    if response.status() != hyper::StatusCode::OK {
        return Err(KeyFetchError);
    }
    let body = Limited::new(response.into_body(), MAX_BODY)
        .collect()
        .await
        .map_err(|_| KeyFetchError)?;
    Ok(body.to_bytes())
}

impl KeySource for HttpKeySource {
    fn fetch(&self) -> Pin<Box<dyn Future<Output = Result<JwkSet, KeyFetchError>> + Send + '_>> {
        Box::pin(async move {
            self.fetch_keys().await.inspect_err(|_| {
                tracing::warn!("cannot fetch the identity provider's key set");
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use std::sync::Arc;

    use axum::{Router, routing::get};
    use rustls::{
        RootCertStore, ServerConfig,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    };
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const JWKS: &str = r#"{"keys":[{"kty":"EC","crv":"P-256","kid":"a","use":"sig","alg":"ES256",
    "x":"QtT2C_rvPSMx7Rpc_b6VfGelkz9rRshND3Bzq5eYO7U","y":"AcTuOjKPoVY1aGZPPc03ANB1-EtEY4us3UYJVhJNL4Q"}]}"#;

    async fn serve(app: Router) -> Result<SocketAddr, Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(address)
    }

    const CA: &str = include_str!("../tests/fixtures/ca.pem");
    const OTHER_CA: &str = include_str!("../tests/fixtures/other-ca.pem");
    const SERVER_CERT: &str = include_str!("../tests/fixtures/server.pem");
    const SERVER_KEY: &str = include_str!("../tests/fixtures/server.key");

    fn roots(pem: &str) -> Result<RootCertStore, Box<dyn std::error::Error>> {
        let mut store = RootCertStore::empty();
        for cert in CertificateDer::pem_slice_iter(pem.as_bytes()) {
            store.add(cert?)?;
        }
        Ok(store)
    }

    /// Accepts TLS connections for `axum::serve`; failed handshakes are skipped.
    struct TlsListener {
        tcp: TcpListener,
        acceptor: TlsAcceptor,
    }

    impl axum::serve::Listener for TlsListener {
        type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
        type Addr = SocketAddr;

        async fn accept(&mut self) -> (Self::Io, Self::Addr) {
            loop {
                if let Ok((stream, addr)) = self.tcp.accept().await
                    && let Ok(tls) = self.acceptor.accept(stream).await
                {
                    return (tls, addr);
                }
            }
        }

        fn local_addr(&self) -> std::io::Result<Self::Addr> {
            self.tcp.local_addr()
        }
    }

    async fn serve_tls(app: Router) -> Result<SocketAddr, Box<dyn std::error::Error>> {
        serve_tls_with(|_| app).await
    }

    /// Like `serve_tls`, for an app that needs to know its own port.
    async fn serve_tls_with(
        app: impl FnOnce(u16) -> Router,
    ) -> Result<SocketAddr, Box<dyn std::error::Error>> {
        let certs = CertificateDer::pem_slice_iter(SERVER_CERT.as_bytes())
            .collect::<Result<Vec<_>, _>>()?;
        let key = PrivateKeyDer::from_pem_slice(SERVER_KEY.as_bytes())?;
        let config = ServerConfig::builder_with_provider(ring_provider())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(certs, key)?;
        let tcp = TcpListener::bind("127.0.0.1:0").await?;
        let address = tcp.local_addr()?;
        let app = app(address.port());
        let listener = TlsListener {
            tcp,
            acceptor: TlsAcceptor::from(Arc::new(config)),
        };
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(address)
    }

    fn tls_source(url: &str, trusted: &str) -> Result<HttpKeySource, Box<dyn std::error::Error>> {
        Ok(HttpKeySource::direct_with_roots(
            url,
            Duration::from_millis(500),
            roots(trusted)?,
        )?)
    }

    #[tokio::test]
    async fn fetches_a_key_set_over_https_from_a_trusted_issuer() -> TestResult {
        let address = serve_tls(Router::new().route("/certs", get(|| async { JWKS }))).await?;
        let keys = tls_source(&format!("https://localhost:{}/certs", address.port()), CA)?
            .fetch()
            .await;
        assert_eq!(keys.map(|k| k.keys.len()), Ok(1));
        Ok(())
    }

    #[tokio::test]
    async fn an_untrusted_certificate_is_never_accepted() -> TestResult {
        let address = serve_tls(Router::new().route("/certs", get(|| async { JWKS }))).await?;
        let url = format!("https://localhost:{}/certs", address.port());
        let result = tls_source(&url, OTHER_CA)?.fetch().await;
        assert!(matches!(result, Err(KeyFetchError)));
        Ok(())
    }

    #[tokio::test]
    async fn a_certificate_for_another_name_is_refused() -> TestResult {
        let address = serve_tls(Router::new().route("/certs", get(|| async { JWKS }))).await?;
        // The certificate names localhost and 127.0.0.1, not this host name.
        let url = format!("https://idp.example.invalid:{}/certs", address.port());
        let source = tls_source(&url, CA)?;
        assert!(matches!(source.fetch().await, Err(KeyFetchError)));
        Ok(())
    }

    #[tokio::test]
    async fn https_discovery_reads_jwks_uri_from_the_issuer() -> TestResult {
        let address = serve_tls_with(|port| {
            let config = format!(r#"{{"issuer":"x","jwks_uri":"https://localhost:{port}/keys"}}"#);
            Router::new()
                .route(
                    "/realm/.well-known/openid-configuration",
                    get(move || async move { config }),
                )
                .route("/keys", get(|| async { JWKS }))
        })
        .await?;
        let source = HttpKeySource::discovering_with_roots(
            &format!("https://localhost:{}/realm", address.port()),
            Duration::from_millis(500),
            roots(CA)?,
        )?;
        assert_eq!(source.fetch().await.map(|k| k.keys.len()), Ok(1));
        Ok(())
    }

    #[test]
    fn https_needs_a_trusted_root_to_start() {
        assert!(
            HttpKeySource::direct_with_roots(
                "https://idp.example.com/certs",
                Duration::from_secs(1),
                RootCertStore::empty(),
            )
            .is_err()
        );
    }

    fn source(issuer_or_url: &str, discover: bool) -> Result<HttpKeySource, KeySourceError> {
        if discover {
            HttpKeySource::discovering(issuer_or_url, Duration::from_millis(500))
        } else {
            HttpKeySource::direct(issuer_or_url, Duration::from_millis(500))
        }
    }

    #[tokio::test]
    async fn fetches_a_key_set_from_a_url() -> TestResult {
        let address = serve(Router::new().route("/certs", get(|| async { JWKS }))).await?;
        let keys = source(&format!("http://{address}/certs"), false)?
            .fetch()
            .await;
        assert_eq!(keys.map(|k| k.keys.len()), Ok(1));
        Ok(())
    }

    #[tokio::test]
    async fn discovery_reads_jwks_uri_from_the_issuer() -> TestResult {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let config = format!(r#"{{"issuer":"x","jwks_uri":"http://{address}/keys"}}"#);
        let app = Router::new()
            .route(
                "/realm/.well-known/openid-configuration",
                get(move || async move { config }),
            )
            .route("/keys", get(|| async { JWKS }));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let keys = source(&format!("http://{address}/realm"), true)?
            .fetch()
            .await;
        assert_eq!(keys.map(|k| k.keys.len()), Ok(1));
        Ok(())
    }

    #[tokio::test]
    async fn bad_answers_are_fetch_errors() -> TestResult {
        let app = Router::new()
            .route("/notjson", get(|| async { "<html>" }))
            .route("/empty", get(|| async { "" }))
            .route("/big", get(|| async { "x".repeat(2 * 1024 * 1024) }))
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    JWKS
                }),
            )
            .route(
                "/missing",
                get(|| async { (axum::http::StatusCode::NOT_FOUND, "no") }),
            );
        let address = serve(app).await?;
        for path in ["notjson", "empty", "big", "slow", "missing"] {
            let result = source(&format!("http://{address}/{path}"), false)?
                .fetch()
                .await;
            assert!(matches!(result, Err(KeyFetchError)), "{path}");
        }
        // Nothing listens there.
        let result = source("http://127.0.0.1:1/certs", false)?.fetch().await;
        assert!(matches!(result, Err(KeyFetchError)));
        Ok(())
    }

    #[test]
    fn addresses_that_would_be_unsafe_or_unsupported_are_refused_up_front() {
        for url in [
            "http://idp.example.com/certs", // plain HTTP away from this machine
            "https://user:pw@idp.example.com/certs",
            "https:///certs",
            "ftp://localhost/certs",
            "localhost/certs",
            "http:///certs",
            "http://user:pw@localhost/certs",
            "",
        ] {
            assert!(source(url, false).is_err(), "{url:?}");
        }
        for url in [
            "http://localhost:8081/x",
            "http://127.0.0.1/x",
            "http://[::1]:9/x",
            "https://idp.example.com/certs",
            "https://idp.example.com:8443/realms/a/certs",
        ] {
            assert!(source(url, false).is_ok(), "{url:?}");
        }
    }
}
