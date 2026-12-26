//! Removes what is past its retention period: change history (ADR 0027,
//! REQ-AUD-008) and webhook deliveries with their jobs (REQ-WHK-008). The worker
//! runs this. The periods are in the database, so nothing here can shorten them;
//! the change history has one only when the owner wrote it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Integer},
};
use diesel_async::RunQueryDsl;

use crate::db::{DbError, Pool};

/// How often and how much is removed.
#[derive(Debug, Clone, Copy)]
pub struct RetentionSchedule {
    /// Most rows removed in one transaction (1 to 10,000).
    pub batch: i32,
    /// Between two batches of one round.
    pub pause: Duration,
    /// From the end of a round to the next.
    pub every: Duration,
    /// After a failure.
    pub retry: Duration,
}

impl Default for RetentionSchedule {
    fn default() -> Self {
        Self {
            batch: 10_000,
            pause: Duration::from_millis(200),
            every: Duration::from_secs(24 * 60 * 60),
            retry: Duration::from_secs(5 * 60),
        }
    }
}

/// Counts since the start, for metrics.
#[derive(Debug, Default)]
pub struct RetentionStats {
    purged: AtomicU64,
    failures: AtomicU64,
}

impl RetentionStats {
    /// Entries removed.
    pub fn purged(&self) -> u64 {
        self.purged.load(Ordering::Relaxed)
    }

    /// Batches that failed.
    pub fn failures(&self) -> u64 {
        self.failures.load(Ordering::Relaxed)
    }
}

#[derive(QueryableByName)]
struct Removed {
    #[diesel(sql_type = BigInt)]
    removed: i64,
}

#[derive(Clone)]
pub struct Retention {
    pool: Pool,
    stats: Arc<RetentionStats>,
    /// Calls the database function that removes one batch.
    statement: &'static str,
    what: &'static str,
}

impl Retention {
    pub fn change_log(pool: Pool) -> Self {
        Self {
            pool,
            stats: Arc::default(),
            statement: "SELECT purge_change_log($1) AS removed",
            what: "change history",
        }
    }

    pub fn webhook_deliveries(pool: Pool) -> Self {
        Self {
            pool,
            stats: Arc::default(),
            statement: "SELECT purge_webhook_deliveries($1) AS removed",
            what: "webhook deliveries",
        }
    }

    pub fn stats(&self) -> Arc<RetentionStats> {
        self.stats.clone()
    }

    /// One batch of at most `max` entries; how many were removed. It crosses
    /// tenants, so it does not go through the tenant wrapper.
    pub async fn remove_batch(&self, max: i32) -> Result<u64, DbError> {
        let mut conn = self.pool.get().await.map_err(|_| DbError::Unavailable)?;
        let done: Removed = sql_query(self.statement)
            .bind::<Integer, _>(max)
            .get_result(&mut conn)
            .await
            .map_err(|error| {
                tracing::warn!(%error, what = self.what, "removing old rows failed");
                DbError::Query
            })?;
        Ok(u64::try_from(done.removed).unwrap_or(0))
    }

    /// A round at once and then again and again, until the task is dropped.
    pub async fn run(&self, schedule: RetentionSchedule) {
        loop {
            let mut removed = 0;
            let wait = loop {
                match self.remove_batch(schedule.batch).await {
                    Ok(0) => break schedule.every,
                    Ok(n) => {
                        removed += n;
                        self.stats.purged.fetch_add(n, Ordering::Relaxed);
                        tokio::time::sleep(schedule.pause).await;
                    }
                    Err(_) => {
                        self.stats.failures.fetch_add(1, Ordering::Relaxed);
                        break schedule.retry;
                    }
                }
            };
            if removed > 0 {
                tracing::info!(
                    removed,
                    what = self.what,
                    "removed rows past their retention period"
                );
            }
            tokio::time::sleep(wait).await;
        }
    }
}
