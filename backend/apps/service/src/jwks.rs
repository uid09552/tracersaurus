//! Fetching the issuer's key set over HTTP, for the composition root (an HTTP
//! client is not an infrastructure-layer dependency, `scripts/check-layers.sh`).
//!
//! The design requires HTTPS. A TLS stack is a dependency decision that is
//! not made yet (ADR 0017, proposed), so for now only loopback HTTP works,
//! which is what a local identity provider needs. Any other address is refused
//! when the source is built, so the service does not start; it never falls back
//! from HTTPS to HTTP.

use std::{future::Future, pin::Pin, time::Duration};

use http_body_util::{BodyExt, Empty, Limited};
use hyper::{Request, Uri, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use tokio::net::TcpStream;

use tracersaurus_infrastructure::jwt::{JwkSet, KeyFetchError, KeySource};

/// The largest answer accepted.
const MAX_BODY: usize = 1024 * 1024;

/// Why a key source cannot be built from an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySourceError {
    Unsupported,
    NotLoopback,
}

impl std::fmt::Display for KeySourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => {
                "the key set address must be http://host[:port]/path (https is not available yet)"
            }
            Self::NotLoopback => {
                "plain http is only allowed for localhost, 127.0.0.1 and [::1]; \
                 https is not available yet"
            }
        })
    }
}

impl std::error::Error for KeySourceError {}

#[derive(Debug, Clone)]
struct Target {
    authority: String,
    path: String,
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

fn parse(url: &str) -> Result<Target, KeySourceError> {
    let uri: Uri = url.parse().map_err(|_| KeySourceError::Unsupported)?;
    if uri.scheme_str() != Some("http") {
        return Err(KeySourceError::Unsupported);
    }
    let authority = uri.authority().ok_or(KeySourceError::Unsupported)?;
    if authority.as_str().contains('@') || authority.host().is_empty() {
        return Err(KeySourceError::Unsupported);
    }
    if !is_loopback_host(authority.host()) {
        return Err(KeySourceError::NotLoopback);
    }
    let path = uri.path_and_query().map_or("/", |p| p.as_str()).to_owned();
    Ok(Target {
        authority: authority.as_str().to_owned(),
        path,
    })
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
}

#[derive(Deserialize)]
struct Discovery {
    jwks_uri: String,
}

impl HttpKeySource {
    /// The key set is at `url`.
    pub fn direct(url: &str, timeout: Duration) -> Result<Self, KeySourceError> {
        Ok(Self {
            mode: Mode::Direct(parse(url)?),
            timeout,
        })
    }

    /// The key set is found through `<issuer>/.well-known/openid-configuration`.
    pub fn discovering(issuer: &str, timeout: Duration) -> Result<Self, KeySourceError> {
        let document = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        Ok(Self {
            mode: Mode::Discover(parse(&document)?),
            timeout,
        })
    }

    async fn get(&self, target: &Target) -> Result<Bytes, KeyFetchError> {
        let work = async {
            let stream = TcpStream::connect(connect_address(&target.authority))
                .await
                .map_err(|_| KeyFetchError)?;
            let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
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

/// `host:port` for connecting; port 80 when none is given.
fn connect_address(authority: &str) -> String {
    if authority.rsplit_once(':').is_some_and(|(_, port)| {
        port.chars().all(|c| c.is_ascii_digit()) && !authority.ends_with(']')
    }) {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    }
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

    use axum::{Router, routing::get};
    use tokio::net::TcpListener;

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
            "http://idp.example.com/certs",  // plain HTTP away from this machine
            "https://idp.example.com/certs", // needs the TLS decision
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
        ] {
            assert!(source(url, false).is_ok(), "{url:?}");
        }
    }
}
