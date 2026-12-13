//! `serve --dev-mode` (design section 6): no authorization, for a developer's
//! own machine. Dev mode turns the main security control off, so the checks
//! here run before anything is bound or opened, and there is no override.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, bail};
use tracersaurus_application::tenants::{TenantRepository, ensure_dev_tenant};
use tracersaurus_infrastructure::PgTenantRepository;

use crate::config::Config;

/// The warning, at startup and every [`WARNING_INTERVAL`].
pub const WARNING: &str = "DEV MODE: authorization is disabled";
pub const WARNING_INTERVAL: Duration = Duration::from_secs(60);

/// Refuses a configuration that must not run in dev mode: an address that is
/// not loopback (the public listener or the metrics listener), or an OIDC
/// issuer. No flag overrides this.
pub fn check_safeguards(config: &Config) -> anyhow::Result<()> {
    for (name, address) in [
        ("bind", Some(config.bind)),
        ("metrics_bind", config.metrics_bind),
    ] {
        if let Some(address) = address
            && !address.ip().is_loopback()
        {
            bail!(
                "dev mode refuses to start: {name} {address} is not a loopback address \
                 (use 127.0.0.1 or [::1]); there is no override"
            );
        }
    }
    if config.oidc_issuer.is_some() {
        bail!(
            "dev mode refuses to start: oidc_issuer is configured; \
             dev mode and an identity provider are never mixed"
        );
    }
    if config.database_url.is_none() {
        bail!(
            "dev mode needs a database: set database_url in the file or \
             TRACERSAURUS_DATABASE_URL"
        );
    }
    Ok(())
}

/// Logs the warning now and then every [`WARNING_INTERVAL`], until the process ends.
pub fn spawn_warnings() -> tokio::task::JoinHandle<()> {
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(WARNING_INTERVAL);
        loop {
            // The first tick is immediate: the startup warning.
            ticker.tick().await;
            tracing::warn!("{WARNING}");
        }
    })
}

/// Creates the tenant `demo` if it is missing. Starting again changes nothing.
pub async fn ensure_demo_tenant(repository: Arc<dyn TenantRepository>) -> anyhow::Result<()> {
    match ensure_dev_tenant(repository.as_ref()).await {
        Ok(Some(created)) => tracing::info!(id = %created.id, "dev mode created the tenant demo"),
        Ok(None) => {}
        Err(_) => {
            return Err(anyhow::anyhow!("the database is not available"))
                .context("cannot create the tenant demo; has `tracersaurus migrate` run?");
        }
    }
    Ok(())
}

/// The repository for the demo tenant, from the configured database.
pub fn repository(config: &Config) -> anyhow::Result<Arc<PgTenantRepository>> {
    use tracersaurus_infrastructure::db::{self, DbSettings};
    let url = config
        .database_url
        .as_ref()
        .context("database_url is not set")?;
    let pool = db::pool(&DbSettings {
        url: url.expose().to_owned(),
        pool_size: 1,
        connect_timeout: Duration::from_secs(config.db_connect_timeout_secs),
    })
    .context("cannot set up the database pool")?;
    Ok(Arc::new(PgTenantRepository::new(pool)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Sources, load};

    fn config(pairs: &[(&str, &str)]) -> Config {
        let mut env: std::collections::BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (format!("TRACERSAURUS_{k}"), (*v).to_owned()))
            .collect();
        env.entry("TRACERSAURUS_DATABASE_URL".into())
            .or_insert_with(|| "postgres://u:p@localhost/db".into());
        load(Sources {
            file: None,
            env,
            flags: Default::default(),
        })
        .unwrap()
    }

    fn message(config: &Config) -> String {
        check_safeguards(config).unwrap_err().to_string()
    }

    #[test]
    fn loopback_addresses_pass() {
        for bind in ["127.0.0.1:8080", "[::1]:8080", "127.0.0.2:8080"] {
            assert!(
                check_safeguards(&config(&[("BIND", bind)])).is_ok(),
                "{bind}"
            );
        }
    }

    #[test]
    fn any_other_address_is_refused_for_both_listeners() {
        for bind in ["0.0.0.0:8080", "[::]:8080", "10.0.0.5:8080", "192.0.2.1:80"] {
            assert!(
                message(&config(&[("BIND", bind)])).contains("bind"),
                "{bind}"
            );
            let c = config(&[("BIND", "127.0.0.1:8080"), ("METRICS_BIND", bind)]);
            assert!(message(&c).contains("metrics_bind"), "{bind}");
        }
    }

    #[test]
    fn an_issuer_is_refused() {
        let c = config(&[
            ("OIDC_ISSUER", "https://idp.example.test"),
            ("OIDC_AUDIENCE", "x"),
        ]);
        assert!(message(&c).contains("oidc_issuer"));
    }

    #[test]
    fn a_database_is_required() {
        let c = load(Sources {
            file: None,
            env: Default::default(),
            flags: Default::default(),
        })
        .unwrap();
        assert!(message(&c).contains("database_url"));
    }

    #[test]
    fn the_warning_text_and_interval_are_fixed() {
        assert_eq!(WARNING, "DEV MODE: authorization is disabled");
        assert_eq!(WARNING_INTERVAL, Duration::from_secs(60));
    }
}
