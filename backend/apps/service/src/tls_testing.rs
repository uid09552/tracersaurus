//! A local TLS server with the certificates of `tests/fixtures`: they name
//! `localhost` and `127.0.0.1`.

use std::{net::SocketAddr, sync::Arc};

use axum::Router;
use rustls::{
    RootCertStore, ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::tls::ring_provider;

type Boxed = Box<dyn std::error::Error>;

pub const CA: &str = include_str!("../tests/fixtures/ca.pem");
pub const OTHER_CA: &str = include_str!("../tests/fixtures/other-ca.pem");
const SERVER_CERT: &str = include_str!("../tests/fixtures/server.pem");
const SERVER_KEY: &str = include_str!("../tests/fixtures/server.key");

pub fn roots(pem: &str) -> Result<RootCertStore, Boxed> {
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

pub async fn serve_tls(app: Router) -> Result<SocketAddr, Boxed> {
    serve_tls_with(|_| app).await
}

/// Like `serve_tls`, for an app that needs to know its own port.
pub async fn serve_tls_with(app: impl FnOnce(u16) -> Router) -> Result<SocketAddr, Boxed> {
    let certs =
        CertificateDer::pem_slice_iter(SERVER_CERT.as_bytes()).collect::<Result<Vec<_>, _>>()?;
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
