//! Authentication wiring for the composition root.

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use anyhow::Context;
use serde_json::Value;
use tracersaurus_api::Authentication;
use tracersaurus_application::{
    api_keys::{KEY_OWNER_MAX_STALENESS, KeyAuthenticator},
    auth::{AuthError, Authenticator, ClaimSettings, Principal, UserDirectory, dev_context},
    ports::TokenVerifier,
};
use tracersaurus_domain::{Role, TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgApiKeyRepository, PgUserDirectory, SystemClock,
    db::Pool,
    jwt::{JwtSettings, JwtVerifier, KeySource},
};

use crate::{config::Config, jwks::HttpKeySource};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Used when no identity provider is configured: no token is valid, so every
/// protected request is 401 (REQ-DEV-010).
struct RejectAll;

impl TokenVerifier for RejectAll {
    fn verify<'a>(&'a self, _: &'a str) -> Fut<'a, Result<Value, AuthError>> {
        Box::pin(async { Err(AuthError::Unauthorized) })
    }
}

/// Behind [`RejectAll`]: never reached, and never grants anything.
struct NoDirectory;

impl UserDirectory for NoDirectory {
    fn tenant_id<'a>(&'a self, _: &'a TenantName) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
        Box::pin(async { Err(AuthError::Unavailable) })
    }

    fn record_login<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a Principal,
    ) -> Fut<'a, Result<String, AuthError>> {
        Box::pin(async { Err(AuthError::Unavailable) })
    }
}

/// Who is let in: in dev mode the user `dev` of tenant `demo` (the tenant
/// exists by now), otherwise the configured identity provider's tokens.
pub async fn authentication(
    config: &Config,
    pool: Option<&Pool>,
    dev: Option<Role>,
) -> anyhow::Result<Authentication> {
    if let Some(role) = dev {
        let pool = pool.context("dev mode needs a database: set database_url")?;
        let directory = PgUserDirectory::new(pool.clone());
        let context = dev_context(&directory, role).await.map_err(|_| {
            anyhow::anyhow!("cannot create the dev user; has `tracersaurus migrate` run?")
        })?;
        return Ok(Authentication::Dev(Box::new(context)));
    }
    let tokens = authenticator(config, pool)?;
    Ok(match pool {
        Some(pool) => Authentication::with_keys(
            tokens,
            Arc::new(KeyAuthenticator::new(
                Arc::new(PgApiKeyRepository::new(pool.clone())),
                Arc::new(SystemClock),
                KEY_OWNER_MAX_STALENESS,
            )),
        ),
        None => Authentication::Tokens(tokens),
    })
}

/// The authenticator for the configured identity provider, or one that
/// rejects everything when none is configured.
fn authenticator(config: &Config, pool: Option<&Pool>) -> anyhow::Result<Arc<Authenticator>> {
    let claims = ClaimSettings {
        tenant_claim: config.tenant_claim.clone(),
        role_claim: config.role_claim.clone(),
        ..ClaimSettings::default()
    };
    let (Some(issuer), Some(audience)) = (&config.oidc_issuer, &config.oidc_audience) else {
        tracing::warn!("no oidc_issuer configured: every request to the API is answered with 401");
        return Ok(Arc::new(Authenticator::new(
            Arc::new(RejectAll),
            Arc::new(NoDirectory),
            claims,
        )));
    };
    let pool = pool.context("oidc_issuer needs a database: set database_url")?;
    let timeout = Duration::from_secs(5);
    let source: Arc<dyn KeySource> = Arc::new(
        match &config.jwks_url {
            Some(url) => HttpKeySource::direct(url, timeout),
            None => HttpKeySource::discovering(issuer, timeout),
        }
        .context("cannot use the identity provider's address")?,
    );
    let verifier = JwtVerifier::new(
        JwtSettings {
            issuer: issuer.clone(),
            audience: audience.clone(),
            max_lifetime: Duration::from_secs(config.token_max_lifetime_secs),
        },
        source,
        Arc::new(SystemClock),
    );
    Ok(Arc::new(Authenticator::new(
        Arc::new(verifier),
        Arc::new(PgUserDirectory::new(pool.clone())),
        claims,
    )))
}
