//! Packages (task T6.1, REQ-PURL-001 and REQ-PURL-002): one row per package
//! version per tenant, found or created by its package key. The SBOM worker
//! (T7) and manual dependencies (T6.2) register packages through this use case.

use std::{future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::{PackageIdentity, TenantId, package_identity};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A stored package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRecord {
    pub id: String,
    pub identity: PackageIdentity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageError {
    Unavailable,
}

impl std::fmt::Display for PackageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the package store is unavailable")
    }
}

impl std::error::Error for PackageError {}

pub trait PackageRepository: Send + Sync {
    /// The package with this key in this tenant, created if there is none.
    /// The same key twice gives the same package; two requests at once too.
    fn find_or_create<'a>(
        &'a self,
        tenant: &'a TenantId,
        identity: &'a PackageIdentity,
    ) -> Fut<'a, Result<PackageRecord, PackageError>>;
}

#[derive(Clone)]
pub struct Packages {
    repo: Arc<dyn PackageRepository>,
}

impl Packages {
    pub fn new(repo: Arc<dyn PackageRepository>) -> Self {
        Self { repo }
    }

    /// Registers a component: with its purl if it has a usable one, else with
    /// the fallback key (REQ-PURL-002). A rejected purl never fails the call.
    pub async fn register(
        &self,
        tenant: &TenantId,
        purl: Option<&str>,
        kind: &str,
        name: &str,
        version: &str,
    ) -> Result<PackageRecord, PackageError> {
        let identity = package_identity(purl, kind, name, version);
        self.repo.find_or_create(tenant, &identity).await
    }
}
