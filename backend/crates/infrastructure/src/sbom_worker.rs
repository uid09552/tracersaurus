//! The SBOM worker (tasks T7.2 and T7.3, ADR 0006 and ADR 0005): claims
//! `parse_sbom` jobs from the Postgres queue, parses the stored file and
//! replaces the version's SBOM dependencies and package edges with the result.
//!
//! * Claiming reads across tenants, so the connection must belong to a member of
//!   the group role `tracersaurus_worker` (policy `worker_claim` on `jobs`).
//! * Each job runs in the tenant transaction of its tenant ([`db::with_tenant`]).
//! * A document that cannot be parsed is a permanent failure: the revision
//!   becomes `failed` with the reason and the job is done. A database failure
//!   is retried with exponential backoff (30 s, doubling, capped at one hour)
//!   up to `max_attempts`, then the job is `failed` and so is the revision.
//! * Jobs are idempotent: a revision that is no longer `pending` is skipped.

use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, BigInt, Binary, Bool, Integer, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_domain::{PackageIdentity, TenantId, package_identity};

use crate::{
    db::{self, DbError, Pool, TenantWork},
    sbom_cyclonedx::{ParseError, ParsedSbom, parse_cyclonedx},
    sbom_spdx::parse_spdx,
};

const LEASE_SECONDS: i64 = 300;
const POLL: Duration = Duration::from_secs(1);

/// A job a worker holds the lease of.
#[derive(Debug, Clone, QueryableByName)]
pub struct ClaimedJob {
    #[diesel(sql_type = Text)]
    pub id: String,
    #[diesel(sql_type = Text)]
    pub tenant_id: String,
    #[diesel(sql_type = Text)]
    pub sbom_id: String,
    #[diesel(sql_type = Integer)]
    pub attempts: i32,
    #[diesel(sql_type = Integer)]
    pub max_attempts: i32,
}

/// What happened to one claimed job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Parsed,
    /// The document is invalid or unsupported; the revision is `failed`.
    Rejected,
    /// Not pending any more (processed before): nothing to do.
    Skipped,
    /// A database failure; the job is queued again, or failed after the last attempt.
    Retry,
}

/// What a worker has done since it started, for metrics.
#[derive(Debug, Default)]
pub struct WorkerStats {
    parsed: AtomicU64,
    rejected: AtomicU64,
    skipped: AtomicU64,
    retried: AtomicU64,
    failed: AtomicU64,
}

impl WorkerStats {
    /// Revisions parsed and stored.
    pub fn parsed(&self) -> u64 {
        self.parsed.load(Ordering::Relaxed)
    }

    /// Revisions refused as invalid, unsupported or over a limit.
    pub fn rejected(&self) -> u64 {
        self.rejected.load(Ordering::Relaxed)
    }

    /// Jobs whose revision was not pending any more.
    pub fn skipped(&self) -> u64 {
        self.skipped.load(Ordering::Relaxed)
    }

    /// Attempts that failed and were queued again.
    pub fn retried(&self) -> u64 {
        self.retried.load(Ordering::Relaxed)
    }

    /// Jobs that ran out of attempts.
    pub fn failed(&self) -> u64 {
        self.failed.load(Ordering::Relaxed)
    }
}

#[derive(Clone)]
pub struct SbomWorker {
    pool: Pool,
    stats: Arc<WorkerStats>,
}

impl SbomWorker {
    pub fn new(pool: Pool) -> Self {
        Self {
            pool,
            stats: Arc::default(),
        }
    }

    /// The counters of this worker (shared by its clones).
    pub fn stats(&self) -> Arc<WorkerStats> {
        self.stats.clone()
    }

    /// Claims the oldest due job, or a running one whose lease has expired.
    pub async fn claim(&self) -> Result<Option<ClaimedJob>, DbError> {
        let mut conn = self.pool.get().await.map_err(|_| DbError::Unavailable)?;
        let claimed: Vec<ClaimedJob> = sql_query(
            "WITH next AS ( \
               SELECT id FROM jobs \
               WHERE kind = 'parse_sbom' AND ((status = 'queued' AND run_after <= now()) \
                  OR (status = 'running' AND locked_until < now())) \
               ORDER BY run_after, created_at FOR UPDATE SKIP LOCKED LIMIT 1) \
             UPDATE jobs j SET status = 'running', attempts = j.attempts + 1, \
               locked_until = now() + make_interval(secs => $1), updated_at = now() \
             FROM next WHERE j.id = next.id \
             RETURNING j.id::text AS id, j.tenant_id::text AS tenant_id, \
               j.payload->>'sbomId' AS sbom_id, j.attempts, j.max_attempts",
        )
        .bind::<BigInt, _>(LEASE_SECONDS)
        .load(&mut *conn)
        .await
        .map_err(|error| {
            tracing::error!(%error, "claiming a job failed");
            DbError::Query
        })?;
        Ok(claimed.into_iter().next())
    }

    /// Claims and handles one job. `false` when the queue had nothing due.
    pub async fn run_once(&self) -> Result<bool, DbError> {
        let Some(job) = self.claim().await? else {
            return Ok(false);
        };
        let outcome = self.process(&job).await;
        self.finish(&job, outcome).await?;
        Ok(true)
    }

    /// Polls until `shutdown` resolves, then returns after the current job.
    pub async fn run(&self, shutdown: impl Future<Output = ()>) {
        tokio::pin!(shutdown);
        loop {
            let busy = tokio::select! {
                () = &mut shutdown => return,
                result = self.run_once() => match result {
                    Ok(busy) => busy,
                    Err(error) => {
                        tracing::warn!(%error, "the worker could not reach the queue");
                        false
                    }
                },
            };
            if !busy {
                tokio::select! {
                    () = &mut shutdown => return,
                    () = tokio::time::sleep(POLL) => {}
                }
            }
        }
    }

    async fn process(&self, job: &ClaimedJob) -> Outcome {
        let Ok(tenant) = TenantId::new(&job.tenant_id) else {
            return Outcome::Rejected;
        };
        match self.handle(&tenant, &job.sbom_id).await {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!(job = %job.id, %error, "parsing an SBOM failed, will retry");
                Outcome::Retry
            }
        }
    }

    async fn handle(&self, tenant: &TenantId, sbom_id: &str) -> Result<Outcome, DbError> {
        let id = sbom_id.to_owned();
        let loaded = db::with_tenant(&self.pool, tenant, move |conn| {
            async move {
                let rows: Vec<Revision> = sql_query(
                    "SELECT s.status, s.format, s.service_version_id::text AS service_version_id, \
                            f.content, s.uploaded_by_kind, s.uploaded_by_id, s.uploaded_by_name \
                     FROM sboms s JOIN sbom_files f ON f.tenant_id = s.tenant_id AND f.sha256 = s.file_sha256 \
                     WHERE s.id = $1::uuid",
                )
                .bind::<Text, _>(id)
                .load(conn)
                .await?;
                Ok(rows)
            }
            .boxed()
        })
        .await?;
        let Some(revision) = loaded.into_iter().next() else {
            return Ok(Outcome::Skipped);
        };
        if revision.status != "pending" {
            return Ok(Outcome::Skipped);
        }
        let parsed = match revision.format.as_str() {
            "cyclonedx" => parse_cyclonedx(&revision.content),
            _ => parse_spdx(&revision.content),
        };
        match parsed {
            Ok(sbom) => {
                self.store(tenant, sbom_id, &revision, sbom).await?;
                Ok(Outcome::Parsed)
            }
            Err(error) => {
                let title = match &error {
                    ParseError::Invalid(_) => "The SBOM is not valid",
                    ParseError::Unsupported(_) => "The SBOM is not supported",
                    ParseError::Limit(_) => "The SBOM exceeds a limit",
                };
                self.reject(tenant, sbom_id, title, &error.to_string())
                    .await?;
                Ok(Outcome::Rejected)
            }
        }
    }

    async fn reject(
        &self,
        tenant: &TenantId,
        sbom_id: &str,
        title: &str,
        detail: &str,
    ) -> Result<(), DbError> {
        let (id, title, detail) = (
            sbom_id.to_owned(),
            title.to_owned(),
            detail.chars().take(1000).collect::<String>(),
        );
        db::with_tenant(&self.pool, tenant, move |conn| {
            async move {
                sql_query(
                    "UPDATE sboms SET status = 'failed', \
                       error = jsonb_build_object('title', $2::text, 'detail', $3::text) \
                     WHERE id = $1::uuid AND status = 'pending'",
                )
                .bind::<Text, _>(id)
                .bind::<Text, _>(title)
                .bind::<Text, _>(detail)
                .execute(conn)
                .await?;
                Ok(())
            }
            .boxed()
        })
        .await
    }

    /// Writes the result of a parse and makes the revision current.
    async fn store(
        &self,
        tenant: &TenantId,
        sbom_id: &str,
        revision: &Revision,
        sbom: ParsedSbom,
    ) -> Result<(), DbError> {
        let (id, version) = (sbom_id.to_owned(), revision.service_version_id.clone());
        let uploader = Uploader {
            kind: revision.uploaded_by_kind.clone(),
            id: revision.uploaded_by_id.clone(),
            name: revision.uploaded_by_name.clone(),
        };
        db::with_tenant(&self.pool, tenant, move |conn| {
            async move { write_parsed(conn, id, version, uploader, sbom).await }.boxed()
        })
        .await
    }

    async fn finish(&self, job: &ClaimedJob, outcome: Outcome) -> Result<(), DbError> {
        let counter = match outcome {
            Outcome::Parsed => &self.stats.parsed,
            Outcome::Rejected => &self.stats.rejected,
            Outcome::Skipped => &self.stats.skipped,
            Outcome::Retry if job.attempts >= job.max_attempts => &self.stats.failed,
            Outcome::Retry => &self.stats.retried,
        };
        counter.fetch_add(1, Ordering::Relaxed);
        let mut conn = self.pool.get().await.map_err(|_| DbError::Unavailable)?;
        let result = match outcome {
            Outcome::Parsed | Outcome::Rejected | Outcome::Skipped => {
                sql_query(
                    "UPDATE jobs SET status = 'done', locked_until = NULL, last_error = NULL, updated_at = now() \
                     WHERE id = $1::uuid",
                )
                .bind::<Text, _>(job.id.clone())
                .execute(&mut *conn)
                .await
            }
            Outcome::Retry if job.attempts >= job.max_attempts => {
                // Out of attempts: the revision fails (within its tenant), then the job.
                if let Ok(tenant) = TenantId::new(&job.tenant_id) {
                    let _ = self
                        .reject(
                            &tenant,
                            &job.sbom_id,
                            "The SBOM could not be processed",
                            "Processing failed after repeated attempts",
                        )
                        .await;
                }
                sql_query(
                    "UPDATE jobs SET status = 'failed', locked_until = NULL, \
                       last_error = 'database error', updated_at = now() WHERE id = $1::uuid",
                )
                .bind::<Text, _>(job.id.clone())
                .execute(&mut *conn)
                .await
            }
            Outcome::Retry => {
                let wait = 30_i64
                    .saturating_mul(1_i64 << (job.attempts.clamp(1, 12) - 1))
                    .min(3600);
                sql_query(
                    "UPDATE jobs SET status = 'queued', locked_until = NULL, last_error = 'database error', \
                       run_after = now() + make_interval(secs => $2), updated_at = now() WHERE id = $1::uuid",
                )
                .bind::<Text, _>(job.id.clone())
                .bind::<BigInt, _>(wait)
                .execute(&mut *conn)
                .await
            }
        };
        result.map(|_| ()).map_err(|error| {
            tracing::error!(%error, "finishing a job failed");
            DbError::Query
        })
    }
}

/// Who uploaded a revision, copied onto the dependencies it creates.
pub(crate) struct Uploader {
    pub kind: String,
    pub id: String,
    pub name: String,
}

/// The IDs of the packages by key, inserting those that are new. Known packages
/// are only read. New ones are inserted in key order, so that imports running at
/// the same time wait for each other instead of deadlocking.
async fn store_packages(
    conn: &mut diesel_async::AsyncPgConnection,
    identities: &[PackageIdentity],
) -> Result<HashMap<String, String>, diesel::result::Error> {
    let wanted: BTreeMap<&str, &PackageIdentity> =
        identities.iter().map(|i| (i.key.as_str(), i)).collect();
    let keys: Vec<String> = wanted.keys().map(|&k| k.to_owned()).collect();
    let mut found = read_packages(conn, keys).await?;
    let new: Vec<&PackageIdentity> = wanted
        .values()
        .filter(|i| !found.contains_key(&i.key))
        .copied()
        .collect();
    if new.is_empty() {
        return Ok(found);
    }
    sql_query(
        "INSERT INTO packages \
         (tenant_id, key, purl, purl_missing, type, namespace, name, version) \
         SELECT current_tenant_id(), p.key, p.purl, p.purl_missing, p.type, p.namespace, \
           p.name, p.version \
         FROM unnest($1::text[], $2::text[], $3::boolean[], $4::text[], $5::text[], \
           $6::text[], $7::text[]) WITH ORDINALITY \
           AS p(key, purl, purl_missing, type, namespace, name, version, at) \
         ORDER BY p.at \
         ON CONFLICT (tenant_id, key_hash) DO NOTHING",
    )
    .bind::<Array<Text>, _>(new.iter().map(|i| i.key.clone()).collect::<Vec<_>>())
    .bind::<Array<Nullable<Text>>, _>(new.iter().map(|i| i.purl.clone()).collect::<Vec<_>>())
    .bind::<Array<Bool>, _>(new.iter().map(|i| i.purl_missing).collect::<Vec<_>>())
    .bind::<Array<Text>, _>(new.iter().map(|i| i.kind.clone()).collect::<Vec<_>>())
    .bind::<Array<Nullable<Text>>, _>(new.iter().map(|i| i.namespace.clone()).collect::<Vec<_>>())
    .bind::<Array<Text>, _>(new.iter().map(|i| i.name.clone()).collect::<Vec<_>>())
    .bind::<Array<Text>, _>(new.iter().map(|i| i.version.clone()).collect::<Vec<_>>())
    .execute(conn)
    .await?;
    // Read again: a parallel import may have inserted some of them.
    let missing: Vec<String> = new.iter().map(|i| i.key.clone()).collect();
    found.extend(read_packages(conn, missing).await?);
    Ok(found)
}

async fn read_packages(
    conn: &mut diesel_async::AsyncPgConnection,
    keys: Vec<String>,
) -> Result<HashMap<String, String>, diesel::result::Error> {
    let rows: Vec<Package> = sql_query(
        "SELECT id::text AS id, key FROM packages \
         WHERE tenant_id = current_tenant_id() \
           AND key_hash = ANY(ARRAY(SELECT package_key_hash(k) FROM unnest($1::text[]) AS k))",
    )
    .bind::<Array<Text>, _>(keys)
    .load(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.key, r.id)).collect())
}

/// Writes packages, direct dependencies and package edges of a parsed SBOM and
/// makes the revision current (within the caller's tenant transaction). The
/// previous SBOM result of the version goes; the new one replaces it.
pub(crate) async fn write_parsed(
    conn: &mut diesel_async::AsyncPgConnection,
    id: String,
    version: String,
    uploader: Uploader,
    sbom: ParsedSbom,
) -> Result<(), diesel::result::Error> {
    let Uploader {
        kind,
        id: by_id,
        name: by_name,
    } = uploader;
    let spec = sbom.spec_version.clone();
    let mut licenses: Vec<String> = sbom
        .components
        .iter()
        .flat_map(|c| c.licenses.iter().cloned())
        .collect();
    licenses.sort();
    licenses.dedup();
    licenses.truncate(200);
    // One package per distinct key; a component index maps to its package.
    let identities: Vec<PackageIdentity> = sbom
        .components
        .iter()
        .map(|c| package_identity(c.purl.as_deref(), &c.kind, &c.name, &c.version))
        .collect();
    let package_of = store_packages(conn, &identities).await?;
    let ids = identities
        .iter()
        .map(|i| package_of.get(&i.key).cloned())
        .collect::<Option<Vec<String>>>()
        .ok_or(diesel::result::Error::NotFound)?;

    // The previous SBOM result of this version goes; the new one replaces it.
    sql_query("DELETE FROM package_edges WHERE service_version_id = $1::uuid")
        .bind::<Text, _>(version.clone())
        .execute(conn)
        .await?;
    sql_query("DELETE FROM dependencies WHERE service_version_id = $1::uuid AND source = 'sbom'")
        .bind::<Text, _>(version.clone())
        .execute(conn)
        .await?;
    sql_query("UPDATE sboms SET current = false WHERE service_version_id = $1::uuid AND current")
        .bind::<Text, _>(version.clone())
        .execute(conn)
        .await?;

    let mut direct: Vec<String> = sbom.direct.iter().map(|&i| ids[i].clone()).collect();
    direct.sort();
    direct.dedup();
    sql_query(
        "INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, sbom_id, \
           created_by_kind, created_by_id, created_by_name) \
         SELECT current_tenant_id(), $1::uuid, p::uuid, 'sbom', $2::uuid, $4, $5, $6 \
         FROM unnest($3::text[]) AS p",
    )
    .bind::<Text, _>(version.clone())
    .bind::<Text, _>(id.clone())
    .bind::<Array<Text>, _>(direct)
    .bind::<Text, _>(kind)
    .bind::<Text, _>(by_id)
    .bind::<Text, _>(by_name)
    .execute(conn)
    .await?;

    let mut edges: Vec<(String, String)> = sbom
        .edges
        .iter()
        .map(|&(p, c)| (ids[p].clone(), ids[c].clone()))
        .filter(|(p, c)| p != c)
        .collect();
    edges.sort();
    edges.dedup();
    let (parents, children): (Vec<String>, Vec<String>) = edges.into_iter().unzip();
    sql_query(
        "INSERT INTO package_edges (tenant_id, service_version_id, sbom_id, parent_package_id, child_package_id) \
         SELECT current_tenant_id(), $1::uuid, $2::uuid, e.p::uuid, e.c::uuid \
         FROM unnest($3::text[], $4::text[]) AS e(p, c)",
    )
    .bind::<Text, _>(version)
    .bind::<Text, _>(id.clone())
    .bind::<Array<Text>, _>(parents)
    .bind::<Array<Text>, _>(children)
    .execute(conn)
    .await?;

    sql_query(
        "UPDATE sboms SET status = 'parsed', current = true, spec_version = $2, \
           component_count = $3, licenses = $4, error = NULL WHERE id = $1::uuid",
    )
    .bind::<Text, _>(id)
    .bind::<Text, _>(spec)
    .bind::<Integer, _>(i32::try_from(sbom.components.len()).unwrap_or(i32::MAX))
    .bind::<Array<Text>, _>(licenses)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(QueryableByName)]
struct Package {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    key: String,
}

#[derive(QueryableByName)]
struct Revision {
    #[diesel(sql_type = Text)]
    status: String,
    #[diesel(sql_type = Text)]
    format: String,
    #[diesel(sql_type = Text)]
    service_version_id: String,
    #[diesel(sql_type = Binary)]
    content: Vec<u8>,
    #[diesel(sql_type = Text)]
    uploaded_by_kind: String,
    #[diesel(sql_type = Text)]
    uploaded_by_id: String,
    #[diesel(sql_type = Text)]
    uploaded_by_name: String,
}
