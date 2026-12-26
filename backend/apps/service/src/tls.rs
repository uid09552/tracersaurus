//! The TLS client setup of every outbound HTTPS call (ADR 0017): `rustls` with
//! the `ring` provider and the platform's trust store. Certificates are always
//! verified; there is no way to switch that off.

use std::sync::Arc;

use rustls::{ClientConfig, RootCertStore};

/// The platform's trusted certificate authorities.
pub fn native_roots() -> RootCertStore {
    let mut store = RootCertStore::empty();
    let found = rustls_native_certs::load_native_certs();
    store.add_parsable_certificates(found.certs);
    store
}

/// `None` when `roots` holds no trusted authority.
pub fn client_config(roots: RootCertStore) -> Option<Arc<ClientConfig>> {
    if roots.is_empty() {
        return None;
    }
    let config = ClientConfig::builder_with_provider(ring_provider())
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Some(Arc::new(config))
}

/// The `ring` crypto provider (ADR 0017, option A).
///
/// rustls 0.23.48 deprecated every way to get it ("no support for
/// post-quantum algorithms"). This is the single, approved suppression of the
/// `deprecated` lint in the repository; it goes away with a move to a
/// provider with post-quantum key exchange.
#[allow(deprecated)]
pub fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
