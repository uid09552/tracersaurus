//! The HTTPS request of a webhook delivery (ADR 0028, REQ-WHK-005 and 007), in
//! the composition root like the key set fetcher: an HTTP and TLS client is not
//! an inner layer's dependency.
//!
//! The address is checked against the operator's policy, the name resolved
//! once, every address checked (one refusal means no connection) and a checked
//! address connected to, so a changed DNS answer cannot redirect the request.
//! No redirect is followed, no proxy used, certificates are always verified
//! (ADR 0017) and the answer's body is never read. Nothing here logs the
//! address, the secret or the key.

use std::{
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use http_body_util::Full;
use hyper::{Request, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use tokio::{net::TcpStream, task::JoinSet};
use tokio_rustls::TlsConnector;
use tracersaurus_application::{
    webhook_delivery::{OutgoingWebhook, SendResult, WebhookSender},
    webhooks::SigningSecrets,
};
use tracersaurus_domain::{DeliveryFailure, WebhookPolicy, unix_micros};

use crate::{
    tls,
    webhooks::{DerivedSecrets, signature},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How long one attempt may take, from resolving to the status of the answer.
pub const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);

/// Name resolution and connecting, so that tests can stand in for the network.
pub trait Network: Send + Sync {
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> Fut<'a, io::Result<Vec<SocketAddr>>>;
    fn connect(&self, address: SocketAddr) -> Fut<'_, io::Result<TcpStream>>;
}

/// The system's resolver and sockets.
pub struct SystemNetwork;

impl Network for SystemNetwork {
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> Fut<'a, io::Result<Vec<SocketAddr>>> {
        Box::pin(async move { Ok(tokio::net::lookup_host((host, port)).await?.collect()) })
    }

    fn connect(&self, address: SocketAddr) -> Fut<'_, io::Result<TcpStream>> {
        Box::pin(TcpStream::connect(address))
    }
}

/// Signs and posts deliveries.
pub struct HttpWebhookSender {
    policy: WebhookPolicy,
    secrets: DerivedSecrets,
    /// Present when the policy allows a host.
    tls: Option<Arc<ClientConfig>>,
    network: Arc<dyn Network>,
    timeout: Duration,
}

impl HttpWebhookSender {
    /// `None` when hosts are allowed and `roots` holds no trusted authority.
    pub fn new(
        policy: WebhookPolicy,
        secrets: DerivedSecrets,
        roots: RootCertStore,
        network: Arc<dyn Network>,
        timeout: Duration,
    ) -> Option<Self> {
        let tls = tls::client_config(roots);
        if tls.is_none() && policy.enabled() {
            return None;
        }
        Some(Self {
            policy,
            secrets,
            tls,
            network,
            timeout,
        })
    }
}

impl HttpWebhookSender {
    /// The status of the receiver's answer, or why there is none.
    async fn post(&self, request: OutgoingWebhook<'_>) -> Result<u16, DeliveryFailure> {
        let address = self
            .policy
            .check(request.url)
            .map_err(|_| DeliveryFailure::AddressNotAllowed)?;
        let timestamp = unix_micros(SystemTime::now()) / 1_000_000;
        // Startup refuses allowed hosts without a key, so both are there.
        let signature = self
            .secrets
            .secret(request.tenant, request.webhook_id)
            .and_then(|secret| signature(&secret, request.delivery_id, timestamp, request.body))
            .ok_or(DeliveryFailure::ConnectionFailed)?;
        let tls = self
            .tls
            .clone()
            .ok_or(DeliveryFailure::CertificateNotTrusted)?;

        let found = self
            .network
            .resolve(address.host(), address.port())
            .await
            .map_err(|_| DeliveryFailure::ConnectionFailed)?;
        if !found
            .iter()
            .all(|a| self.policy.may_connect(address.host(), a.ip()))
        {
            return Err(DeliveryFailure::AddressNotAllowed);
        }
        let stream = self.connect(&found).await?;
        let name = ServerName::try_from(address.host().to_owned())
            .map_err(|_| DeliveryFailure::ConnectionFailed)?;
        let stream = TlsConnector::from(tls)
            .connect(name, stream)
            .await
            .map_err(|error| handshake_failure(&error))?;

        let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|_| DeliveryFailure::ConnectionFailed)?;
        // Dropped, and with it aborted, when this attempt ends or times out.
        let mut driver = JoinSet::new();
        driver.spawn(connection);
        let post = Request::post(address.path_and_query())
            .header("host", address.host_and_port())
            .header("content-type", "application/json")
            .header("webhook-id", request.delivery_id)
            .header("webhook-timestamp", timestamp)
            .header("webhook-signature", signature)
            .header("connection", "close")
            .body(Full::new(Bytes::copy_from_slice(request.body)))
            .map_err(|_| DeliveryFailure::ConnectionFailed)?;
        let response = sender
            .send_request(post)
            .await
            .map_err(|_| DeliveryFailure::ConnectionFailed)?;
        // The body is never read.
        Ok(response.status().as_u16())
    }

    /// The first of the checked addresses that answers.
    async fn connect(&self, checked: &[SocketAddr]) -> Result<TcpStream, DeliveryFailure> {
        for address in checked {
            if let Ok(stream) = self.network.connect(*address).await {
                return Ok(stream);
            }
        }
        Err(DeliveryFailure::ConnectionFailed)
    }
}

fn handshake_failure(error: &io::Error) -> DeliveryFailure {
    match error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>())
    {
        Some(rustls::Error::InvalidCertificate(_)) => DeliveryFailure::CertificateNotTrusted,
        _ => DeliveryFailure::ConnectionFailed,
    }
}

impl WebhookSender for HttpWebhookSender {
    fn send<'a>(&'a self, request: OutgoingWebhook<'a>) -> Fut<'a, SendResult> {
        Box::pin(async move {
            let failed = |status, failure| SendResult::Failed { status, failure };
            match tokio::time::timeout(self.timeout, self.post(request)).await {
                Err(_) => failed(None, DeliveryFailure::Timeout),
                Ok(Err(failure)) => failed(None, failure),
                Ok(Ok(status @ 200..=299)) => SendResult::Delivered { status },
                Ok(Ok(status @ 300..=399)) => failed(Some(status), DeliveryFailure::Redirect),
                Ok(Ok(status)) => failed(Some(status), DeliveryFailure::Status),
            }
        })
    }
}
