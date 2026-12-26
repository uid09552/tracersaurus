//! The delivery jobs in Postgres and the loop that sends them (ADR 0006 and
//! ADR 0028, REQ-WHK-005 to 007).
//!
//! * Claiming reads across tenants (policy `worker_claim` on `jobs`), so the
//!   connection must belong to a member of `tracersaurus_worker`. Everything
//!   else runs in the tenant transaction of the job ([`db::with_tenant`]).
//! * A worker has [`DELIVERIES_AT_ONCE`] on their way. A tenant has at most
//!   [`PER_TENANT`] in all workers together: claims run one at a time and count
//!   the leases. A webhook has one: loading locks the webhook, and a job that
//!   finds another one of it running is put back, with its other due jobs.
//! * No transaction is open while a request is on its way.

use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Bool, Integer, Nullable, Text},
};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use tokio::task::JoinSet;
use tracersaurus_application::webhook_delivery::{
    Deliveries, DeliveryJob, DeliveryQueue, FAILURES_BEFORE_PAUSE, Finish, Handled, Loaded, Named,
    PendingDelivery, QueueUnavailable, ReleaseNotice, WebhookSender,
};
use tracersaurus_domain::{DeliveryFailure, EventKind, TenantId, WebhookEventType};

use crate::{
    db::{self, Pool, TenantWork},
    sqltime::from_micros,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Deliveries one worker sends at a time.
const DELIVERIES_AT_ONCE: usize = 8;
/// Deliveries of one tenant on their way at a time.
const PER_TENANT: i64 = 2;
/// Longer than an attempt takes; a crashed worker's job is free again after it.
const LEASE_SECONDS: i64 = 60;
/// Key of the advisory lock that makes counting and claiming one step.
const CLAIM_LOCK: i64 = 0x7472_6163_7768_6b63;
const POLL: Duration = Duration::from_secs(1);

#[derive(QueryableByName)]
struct JobRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    tenant_id: String,
    #[diesel(sql_type = Text)]
    delivery_id: String,
    #[diesel(sql_type = Integer)]
    claims: i32,
    #[diesel(sql_type = Integer)]
    max_claims: i32,
}

#[derive(QueryableByName)]
struct HookRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Bool)]
    active: bool,
    #[diesel(sql_type = Text)]
    url: String,
    #[diesel(sql_type = Integer)]
    attempts: i32,
    #[diesel(sql_type = Text)]
    state: String,
}

#[derive(QueryableByName)]
struct NoticeRow {
    #[diesel(sql_type = Text)]
    event_type: String,
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    project: String,
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    service: String,
    #[diesel(sql_type = Text)]
    version_id: String,
    #[diesel(sql_type = Text)]
    version: String,
    #[diesel(sql_type = Text)]
    stage_id: String,
    #[diesel(sql_type = Text)]
    stage: String,
    #[diesel(sql_type = Text)]
    event_id: String,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    actual_at: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    planned_date: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    reason: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    supersedes: Option<String>,
    #[diesel(sql_type = Text)]
    source: String,
    #[diesel(sql_type = BigInt)]
    recorded_at: i64,
}

impl NoticeRow {
    /// `None` for a word the columns do not allow.
    fn notice(self) -> Option<ReleaseNotice> {
        let named = |id, name| Named { id, name };
        Some(ReleaseNotice {
            event_type: WebhookEventType::parse(&self.event_type)?,
            project: named(self.project_id, self.project),
            service: named(self.service_id, self.service),
            service_version: named(self.version_id, self.version),
            stage: named(self.stage_id, self.stage),
            event_id: self.event_id,
            kind: EventKind::parse(&self.kind)?,
            actual_at: self.actual_at.map(from_micros),
            planned_date: self.planned_date,
            reason: self.reason,
            supersedes: self.supersedes,
            source: self.source,
            recorded_at: from_micros(self.recorded_at),
        })
    }
}

#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    flag: bool,
}

/// The webhook of a delivery, locked until the transaction ends: the same lock,
/// in the same order, as recording a stage event and deleting the webhook take.
async fn lock_webhook(
    conn: &mut AsyncPgConnection,
    delivery_id: &str,
) -> Result<Option<HookRow>, diesel::result::Error> {
    let rows: Vec<HookRow> = sql_query(
        "SELECT w.id::text AS id, w.active AS active, w.url AS url, d.attempts AS attempts, \
           d.state AS state \
         FROM webhook_deliveries d JOIN webhooks w ON w.id = d.webhook_id \
         WHERE d.id = as_uuid($1) FOR NO KEY UPDATE OF w",
    )
    .bind::<Text, _>(delivery_id.to_owned())
    .load(conn)
    .await?;
    Ok(rows.into_iter().next())
}

/// Puts `job` back, without counting the claim, and with it every due job of
/// the webhook, so that they are not claimed one by one while it is busy.
async fn defer(
    conn: &mut AsyncPgConnection,
    webhook_id: &str,
    job_id: &str,
) -> Result<(), diesel::result::Error> {
    sql_query(
        "UPDATE jobs j SET status = 'queued', locked_until = NULL, \
           attempts = CASE WHEN j.id = $2::uuid THEN j.attempts - 1 ELSE j.attempts END, \
           run_after = now() + INTERVAL '1 second', updated_at = now() \
         FROM webhook_deliveries d \
         WHERE d.id = as_uuid(j.payload ->> 'deliveryId') AND d.webhook_id = $1::uuid \
           AND j.kind = 'deliver_webhook' \
           AND (j.id = $2::uuid OR (j.status = 'queued' AND j.run_after <= now()))",
    )
    .bind::<Text, _>(webhook_id.to_owned())
    .bind::<Text, _>(job_id.to_owned())
    .execute(conn)
    .await?;
    Ok(())
}

async fn load(
    conn: &mut AsyncPgConnection,
    job_id: String,
    delivery_id: String,
) -> Result<Loaded, diesel::result::Error> {
    let Some(hook) = lock_webhook(conn, &delivery_id).await? else {
        return Ok(Loaded::Gone);
    };
    if hook.state != "waiting" {
        return Ok(Loaded::Gone);
    }
    if !hook.active {
        return Ok(Loaded::SwitchedOff);
    }
    // A new statement after the lock: it sees every job that went ahead.
    let busy: Flag = sql_query(
        "SELECT EXISTS (SELECT 1 FROM jobs j \
           JOIN webhook_deliveries d ON d.id = as_uuid(j.payload ->> 'deliveryId') \
           WHERE j.kind = 'deliver_webhook' AND j.status = 'running' \
             AND j.locked_until >= now() AND j.id <> $2::uuid AND d.webhook_id = $1::uuid) AS flag",
    )
    .bind::<Text, _>(hook.id.clone())
    .bind::<Text, _>(job_id.clone())
    .get_result(conn)
    .await?;
    if busy.flag {
        defer(conn, &hook.id, &job_id).await?;
        return Ok(Loaded::Busy);
    }
    let rows: Vec<NoticeRow> = sql_query(
        "SELECT d.type AS event_type, p.id::text AS project_id, p.name AS project, \
           sv.id::text AS service_id, sv.name AS service, v.id::text AS version_id, \
           v.version AS version, s.id::text AS stage_id, s.name AS stage, \
           e.id::text AS event_id, e.kind AS kind, \
           (extract(epoch from e.actual_at) * 1000000)::bigint AS actual_at, \
           e.planned_date::text AS planned_date, e.reason AS reason, \
           e.supersedes::text AS supersedes, e.source AS source, \
           (extract(epoch from e.recorded_at) * 1000000)::bigint AS recorded_at \
         FROM webhook_deliveries d \
         JOIN stage_events e ON e.id = d.stage_event_id \
         JOIN projects p ON p.id = e.project_id \
         JOIN service_versions v ON v.id = e.service_version_id \
         JOIN services sv ON sv.id = v.service_id \
         JOIN stages s ON s.id = e.stage_id \
         WHERE d.id = as_uuid($1)",
    )
    .bind::<Text, _>(delivery_id)
    .load(conn)
    .await?;
    let Some(notice) = rows.into_iter().next().and_then(NoticeRow::notice) else {
        return Ok(Loaded::Gone);
    };
    Ok(Loaded::Send(Box::new(PendingDelivery {
        webhook_id: hook.id,
        attempts: u32::try_from(hook.attempts).unwrap_or_default(),
        url: hook.url,
        notice,
    })))
}

/// What the delivery and the job become.
struct Stored {
    delivery: &'static str,
    attempted: bool,
    status: Option<u16>,
    failure: Option<DeliveryFailure>,
    job: &'static str,
    wait: Duration,
}

impl Stored {
    fn of(finish: Finish) -> Option<Self> {
        let stored = |delivery, attempted, status, failure, job| Stored {
            delivery,
            attempted,
            status,
            failure,
            job,
            wait: Duration::ZERO,
        };
        Some(match finish {
            Finish::Done => return None,
            Finish::SwitchedOff => stored(
                "failed",
                false,
                None,
                Some(DeliveryFailure::SwitchedOff),
                "done",
            ),
            Finish::Succeeded { status } => stored("succeeded", true, Some(status), None, "done"),
            Finish::Retry {
                status,
                failure,
                after,
            } => Stored {
                wait: after,
                ..stored("waiting", true, status, Some(failure), "queued")
            },
            Finish::Failed { status, failure } => {
                stored("failed", true, status, Some(failure), "failed")
            }
        })
    }
}

async fn finish(
    conn: &mut AsyncPgConnection,
    job_id: String,
    delivery_id: String,
    finish: Finish,
) -> Result<(), diesel::result::Error> {
    let stored = Stored::of(finish);
    if let Some(stored) = &stored {
        let hook = lock_webhook(conn, &delivery_id).await?;
        // A switched-off delivery keeps the status of its last attempt.
        let changed = sql_query(
            "UPDATE webhook_deliveries SET state = $2, \
               attempts = attempts + CASE WHEN $3 THEN 1 ELSE 0 END, \
               last_status_code = CASE WHEN $3 THEN $4 ELSE last_status_code END, \
               last_error = $5, \
               finished_at = CASE WHEN $2 <> 'waiting' THEN now() END \
             WHERE id = as_uuid($1) AND state = 'waiting'",
        )
        .bind::<Text, _>(delivery_id)
        .bind::<Text, _>(stored.delivery.to_owned())
        .bind::<Bool, _>(stored.attempted)
        .bind::<Nullable<Integer>, _>(stored.status.map(i32::from))
        .bind::<Nullable<Text>, _>(stored.failure.map(|f| f.as_str().to_owned()))
        .execute(conn)
        .await?;
        if let Some(hook) = hook.filter(|_| changed == 1) {
            match finish {
                Finish::Succeeded { .. } => {
                    sql_query(
                        "UPDATE webhooks SET failures_in_a_row = 0 \
                         WHERE id = $1::uuid AND failures_in_a_row <> 0",
                    )
                    .bind::<Text, _>(hook.id)
                    .execute(conn)
                    .await?;
                }
                Finish::Failed { .. } => count_failure(conn, hook.id).await?,
                Finish::Done | Finish::SwitchedOff | Finish::Retry { .. } => {}
            }
        }
    }
    let (status, failure, wait) = stored.map_or(("done", None, Duration::ZERO), |s| {
        (s.job, s.failure, s.wait)
    });
    sql_query(
        "UPDATE jobs SET status = $2, locked_until = NULL, last_error = $3, \
           run_after = CASE WHEN $2 = 'queued' THEN now() + make_interval(secs => $4) \
             ELSE run_after END, \
           updated_at = now() \
         WHERE id = $1::uuid",
    )
    .bind::<Text, _>(job_id)
    .bind::<Text, _>(status.to_owned())
    .bind::<Nullable<Text>, _>(failure.map(|f| f.as_str().to_owned()))
    .bind::<BigInt, _>(i64::try_from(wait.as_secs()).unwrap_or(i64::MAX))
    .execute(conn)
    .await?;
    Ok(())
}

/// One more delivery in a row is lost; at the limit the webhook switches itself
/// off. Switching off moves `updated_at`, and with it the ETag. No actor is
/// set, so the history says the system did it.
async fn count_failure(
    conn: &mut AsyncPgConnection,
    webhook_id: String,
) -> Result<(), diesel::result::Error> {
    sql_query("UPDATE webhooks SET failures_in_a_row = failures_in_a_row + 1 WHERE id = $1::uuid")
        .bind::<Text, _>(webhook_id.clone())
        .execute(conn)
        .await?;
    sql_query(
        "UPDATE webhooks SET active = false, paused_at = now(), \
           updated_at = greatest(now(), coalesce(updated_at, created_at) + INTERVAL '1 microsecond') \
         WHERE id = $1::uuid AND active AND failures_in_a_row >= $2",
    )
    .bind::<Text, _>(webhook_id)
    .bind::<Integer, _>(FAILURES_BEFORE_PAUSE)
    .execute(conn)
    .await?;
    Ok(())
}

/// The delivery jobs, in Postgres.
#[derive(Clone)]
struct PgDeliveryQueue {
    pool: Pool,
}

impl PgDeliveryQueue {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

impl DeliveryQueue for PgDeliveryQueue {
    fn claim(&self) -> Fut<'_, Result<Option<DeliveryJob>, QueueUnavailable>> {
        Box::pin(async move {
            let mut conn = self.pool.get().await.map_err(|_| QueueUnavailable)?;
            let claimed: Result<Vec<JobRow>, diesel::result::Error> = conn
                .transaction(async |conn| {
                    sql_query("SELECT pg_advisory_xact_lock($1)")
                        .bind::<BigInt, _>(CLAIM_LOCK)
                        .execute(conn)
                        .await?;
                    sql_query(
                        "WITH full_tenants AS ( \
                           SELECT tenant_id FROM jobs \
                           WHERE kind = 'deliver_webhook' AND status = 'running' \
                             AND locked_until >= now() \
                           GROUP BY tenant_id HAVING count(*) >= $2), \
                         next AS ( \
                           SELECT id FROM jobs \
                           WHERE kind = 'deliver_webhook' \
                             AND ((status = 'queued' AND run_after <= now()) \
                               OR (status = 'running' AND locked_until < now())) \
                             AND tenant_id NOT IN (SELECT tenant_id FROM full_tenants) \
                           ORDER BY run_after, created_at FOR UPDATE SKIP LOCKED LIMIT 1) \
                         UPDATE jobs j SET status = 'running', attempts = j.attempts + 1, \
                           locked_until = now() + make_interval(secs => $1), updated_at = now() \
                         FROM next WHERE j.id = next.id \
                         RETURNING j.id::text AS id, j.tenant_id::text AS tenant_id, \
                           coalesce(j.payload ->> 'deliveryId', '') AS delivery_id, \
                           j.attempts AS claims, j.max_attempts AS max_claims",
                    )
                    .bind::<BigInt, _>(LEASE_SECONDS)
                    .bind::<BigInt, _>(PER_TENANT)
                    .load(conn)
                    .await
                })
                .await;
            let claimed = claimed.map_err(|error| {
                tracing::error!(%error, "claiming a delivery job failed");
                QueueUnavailable
            })?;
            Ok(claimed.into_iter().next().and_then(|row| {
                Some(DeliveryJob {
                    id: row.id,
                    tenant: TenantId::new(&row.tenant_id).ok()?,
                    delivery_id: row.delivery_id,
                    claims: row.claims,
                    max_claims: row.max_claims,
                })
            }))
        })
    }

    fn load<'a>(&'a self, job: &'a DeliveryJob) -> Fut<'a, Result<Loaded, QueueUnavailable>> {
        Box::pin(async move {
            let (id, delivery) = (job.id.clone(), job.delivery_id.clone());
            db::with_tenant(&self.pool, &job.tenant, move |conn| {
                async move { load(conn, id, delivery).await }.boxed()
            })
            .await
            .map_err(|_| QueueUnavailable)
        })
    }

    fn finish<'a>(
        &'a self,
        job: &'a DeliveryJob,
        outcome: Finish,
    ) -> Fut<'a, Result<(), QueueUnavailable>> {
        Box::pin(async move {
            let (id, delivery) = (job.id.clone(), job.delivery_id.clone());
            db::with_tenant(&self.pool, &job.tenant, move |conn| {
                async move { finish(conn, id, delivery, outcome).await }.boxed()
            })
            .await
            .map_err(|_| QueueUnavailable)
        })
    }
}

/// Counts since the start, for metrics.
#[derive(Debug, Default)]
pub struct DeliveryStats {
    succeeded: AtomicU64,
    retried: AtomicU64,
    failed: AtomicU64,
}

impl DeliveryStats {
    /// Deliveries answered with success.
    pub fn succeeded(&self) -> u64 {
        self.succeeded.load(Ordering::Relaxed)
    }

    /// Failed attempts that were queued again.
    pub fn retried(&self) -> u64 {
        self.retried.load(Ordering::Relaxed)
    }

    /// Deliveries given up, those of switched-off webhooks included.
    pub fn failed(&self) -> u64 {
        self.failed.load(Ordering::Relaxed)
    }
}

/// Claims and sends deliveries.
#[derive(Clone)]
pub struct DeliveryWorker {
    deliveries: Arc<Deliveries>,
    stats: Arc<DeliveryStats>,
}

impl DeliveryWorker {
    pub fn new(pool: Pool, sender: Arc<dyn WebhookSender>) -> Self {
        Self {
            deliveries: Arc::new(Deliveries::new(
                Arc::new(PgDeliveryQueue::new(pool)),
                sender,
            )),
            stats: Arc::default(),
        }
    }

    /// The counters of this worker (shared by its clones).
    pub fn stats(&self) -> Arc<DeliveryStats> {
        self.stats.clone()
    }

    /// Claims and handles one job. `false` when nothing could be claimed.
    pub async fn run_once(&self) -> Result<bool, QueueUnavailable> {
        let Some(job) = self.deliveries.claim().await? else {
            return Ok(false);
        };
        self.handle(&job).await;
        Ok(true)
    }

    async fn handle(&self, job: &DeliveryJob) {
        // A job that could not be read or stored is claimed again when its
        // lease has expired; the cause is in the log.
        let Ok(handled) = self.deliveries.deliver(job).await else {
            return;
        };
        let counter = match handled {
            Handled::Succeeded => &self.stats.succeeded,
            Handled::Retried(failure) => {
                tracing::info!(job = %job.id, reason = failure.as_str(), "delivery attempt failed");
                &self.stats.retried
            }
            Handled::Failed(failure) => {
                tracing::warn!(job = %job.id, reason = failure.as_str(), "delivery failed");
                &self.stats.failed
            }
            Handled::Dropped | Handled::Deferred => return,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    /// Sends until `shutdown` resolves, then returns when the requests on their
    /// way have ended.
    pub async fn run(&self, shutdown: impl Future<Output = ()>) {
        tokio::pin!(shutdown);
        let mut sending = JoinSet::new();
        loop {
            while sending.len() < DELIVERIES_AT_ONCE {
                let Ok(Some(job)) = self.deliveries.claim().await else {
                    break;
                };
                let worker = self.clone();
                sending.spawn(async move { worker.handle(&job).await });
            }
            tokio::select! {
                () = &mut shutdown => break,
                Some(ended) = sending.join_next() => {
                    if let Err(error) = ended {
                        tracing::error!(%error, "a delivery task ended early");
                    }
                }
                () = tokio::time::sleep(POLL) => {}
            }
        }
        while sending.join_next().await.is_some() {}
    }
}
