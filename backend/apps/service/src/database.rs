//! Database wiring for the composition root: settings from the configuration,
//! the `migrate` command and the readiness probe.

use std::{sync::Arc, time::Duration};

use anyhow::Context;
use tracersaurus_api::Metrics;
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

/// The database as the running service sees it.
pub struct Database {
    /// For `/readyz`. Without a database URL the service starts and stays "not ready".
    pub readiness: Arc<dyn Readiness>,
    /// The pool and its configured size, for metrics.
    pub pool: Option<(db::Pool, u32)>,
}

pub fn connect(config: &Config) -> anyhow::Result<Database> {
    Ok(match settings(config) {
        Some(settings) => {
            let pool = db::pool(&settings).context("cannot set up the database pool")?;
            Database {
                readiness: Arc::new(DatabaseReadiness::new(pool.clone())),
                pool: Some((pool, settings.pool_size)),
            }
        }
        None => {
            tracing::warn!("no database_url configured; /readyz will report not ready");
            Database {
                readiness: Arc::new(DatabaseReadiness::unconfigured()),
                pool: None,
            }
        }
    })
}

/// Exports the pool's usage as gauges, read on every scrape.
pub fn register_pool_gauges(metrics: &Metrics, pool: &db::Pool, max: u32) {
    let state = {
        let pool = pool.clone();
        move || db::pool_state(&pool, max)
    };
    let read = state.clone();
    metrics.add_gauge(
        "db_pool_connections",
        "Database connections open now.",
        move || f64::from(read().connections),
    );
    let read = state.clone();
    metrics.add_gauge(
        "db_pool_in_use",
        "Database connections handed out now.",
        move || f64::from(read().in_use),
    );
    let read = state.clone();
    metrics.add_gauge("db_pool_max", "Configured pool size.", move || {
        f64::from(read().max)
    });
    metrics.add_gauge(
        "db_pool_saturation",
        "Share of the pool in use, 0 to 1. At 1 requests wait for a connection.",
        move || state().saturation(),
    );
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
    db::set_change_log_retention(&settings.url, config.change_log_retention_days).await?;
    match config.change_log_retention_days {
        Some(days) => println!("change history is kept for {days} days"),
        None => println!("change history is kept without limit"),
    }
    Ok(())
}
