//! Database wiring for the composition root: settings from the configuration,
//! the `migrate` command and the readiness probe.

use std::{sync::Arc, time::Duration};

use anyhow::Context;
use tracersaurus_application::ports::Readiness;
use tracersaurus_infrastructure::db::{self, DatabaseReadiness, DbSettings};

use crate::config::Config;

/// Database settings, or `None` when no `database_url` is configured.
fn settings(config: &Config) -> Option<DbSettings> {
    config.database_url.as_ref().map(|url| DbSettings {
        url: url.expose().to_owned(),
        pool_size: config.db_pool_size,
        connect_timeout: Duration::from_secs(config.db_connect_timeout_secs),
    })
}

/// The readiness probe for `/readyz`. Without a database URL the service
/// starts and stays "not ready".
pub fn readiness(config: &Config) -> anyhow::Result<Arc<dyn Readiness>> {
    Ok(match settings(config) {
        Some(settings) => {
            let pool = db::pool(&settings).context("cannot set up the database pool")?;
            Arc::new(DatabaseReadiness::new(pool))
        }
        None => {
            tracing::warn!("no database_url configured; /readyz will report not ready");
            Arc::new(DatabaseReadiness::unconfigured())
        }
    })
}

/// `tracersaurus migrate`: applies pending migrations once and exits. It runs
/// as a separate step (a Helm pre-upgrade Job), never at service startup.
pub async fn migrate(config: &Config) -> anyhow::Result<()> {
    let settings = settings(config)
        .context("database_url is not set; set it in the file or TRACERSAURUS_DATABASE_URL")?;
    let applied = db::migrate(&settings.url).await?;
    if applied.is_empty() {
        println!("database is up to date");
    } else {
        println!(
            "applied {} migration(s): {}",
            applied.len(),
            applied.join(", ")
        );
    }
    Ok(())
}
