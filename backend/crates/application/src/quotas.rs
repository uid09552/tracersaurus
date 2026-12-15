//! Per-tenant quotas (task T1.15): how many projects, services, SBOMs and
//! stored SBOM bytes a tenant may have (the keys per user are limited in the
//! API key use case itself). The counts come from a port; a limit of `0` switches that limit off.
//!
//! The check is made before the write and is not atomic with it: two
//! concurrent writers can overshoot a count limit by the number of writers.
//! The limits protect the service from runaway pipelines, not billing.

use std::{future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::TenantId;

use crate::auth::AuthContext;

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Projects,
    Services,
    Sboms,
    SbomBytes,
}

impl Resource {
    /// The name a problem detail and the configuration use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Projects => "projects",
            Self::Services => "services",
            Self::Sboms => "sboms",
            Self::SbomBytes => "sbom-bytes",
        }
    }
}

/// The configured limits. `0` means no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaLimits {
    pub projects: u64,
    pub services: u64,
    pub sboms: u64,
    pub sbom_bytes: u64,
}

impl Default for QuotaLimits {
    fn default() -> Self {
        Self {
            projects: 1_000,
            services: 10_000,
            sboms: 100_000,
            sbom_bytes: 10 * 1024 * 1024 * 1024,
        }
    }
}

impl QuotaLimits {
    fn of(&self, resource: Resource) -> u64 {
        match resource {
            Resource::Projects => self.projects,
            Resource::Services => self.services,
            Resource::Sboms => self.sboms,
            Resource::SbomBytes => self.sbom_bytes,
        }
    }
}

/// A limit that a write would break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaExceeded {
    pub resource: Resource,
    pub limit: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotaError {
    Exceeded(QuotaExceeded),
    /// The counts could not be read (503).
    Unavailable,
}

/// How much of a resource is in use.
pub trait QuotaUsage: Send + Sync {
    /// The tenant's use of `resource`.
    fn used<'a>(
        &'a self,
        tenant: &'a TenantId,
        resource: Resource,
    ) -> Fut<'a, Result<u64, QuotaError>>;
}

pub struct Quotas {
    usage: Arc<dyn QuotaUsage>,
    limits: QuotaLimits,
}

impl Quotas {
    pub fn new(usage: Arc<dyn QuotaUsage>, limits: QuotaLimits) -> Self {
        Self { usage, limits }
    }

    /// Fails if `adding` more of `resource` would pass its limit.
    pub async fn check(
        &self,
        context: &AuthContext,
        resource: Resource,
        adding: u64,
    ) -> Result<(), QuotaError> {
        let limit = self.limits.of(resource);
        if limit == 0 {
            return Ok(());
        }
        let used = self.usage.used(&context.tenant_id, resource).await?;
        if used.saturating_add(adding) > limit {
            return Err(QuotaError::Exceeded(QuotaExceeded { resource, limit }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::AuthMethod;
    use tracersaurus_domain::{Role, TenantName};

    struct Fixed(u64);

    impl QuotaUsage for Fixed {
        fn used<'a>(&'a self, _: &'a TenantId, _: Resource) -> Fut<'a, Result<u64, QuotaError>> {
            Box::pin(async move { Ok(self.0) })
        }
    }

    fn context() -> Result<AuthContext, Box<dyn std::error::Error>> {
        Ok(AuthContext {
            method: AuthMethod::Dev,
            tenant_id: TenantId::new("0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f")?,
            tenant: TenantName::new("acme")?,
            user_id: "u".to_owned(),
            subject: "s".to_owned(),
            display_name: "n".to_owned(),
            role: Role::User,
            api_key_id: None,
        })
    }

    fn quotas(used: u64, projects: u64) -> Quotas {
        Quotas::new(
            Arc::new(Fixed(used)),
            QuotaLimits {
                projects,
                ..QuotaLimits::default()
            },
        )
    }

    #[tokio::test]
    async fn the_last_allowed_write_passes_and_the_next_fails()
    -> Result<(), Box<dyn std::error::Error>> {
        let context = context()?;
        assert_eq!(
            quotas(2, 3).check(&context, Resource::Projects, 1).await,
            Ok(())
        );
        assert_eq!(
            quotas(3, 3).check(&context, Resource::Projects, 1).await,
            Err(QuotaError::Exceeded(QuotaExceeded {
                resource: Resource::Projects,
                limit: 3
            }))
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_limit_of_zero_switches_the_check_off() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            quotas(u64::MAX, 0)
                .check(&context()?, Resource::Projects, 1)
                .await,
            Ok(())
        );
        Ok(())
    }
}
