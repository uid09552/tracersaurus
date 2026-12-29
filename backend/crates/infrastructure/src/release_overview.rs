//! The releases overview in Postgres (REQ-REL-001 to 004). The range scan and
//! the stage histories are those of the schedule and of the version status; the
//! tags and the direct links of a page are read for all its releases at once,
//! so the number of statements does not grow with them. Every read is in one
//! tenant transaction with a statement timeout, under row-level security, with
//! the tenant also in every join.

use std::{collections::HashMap, future::Future, pin::Pin};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, BigInt, Bool, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    release_overview::{
        LINKS_MAX, LinkRow, LinkSet, ReleaseHead, ReleaseOverviewError, ReleaseOverviewRepository,
    },
    schedule::{SchedulePair, ScheduleScan},
    stage_events::Overview,
};
use tracersaurus_domain::TenantId;

use crate::{
    db::{self, Pool, TenantWork},
    dependents::RESOLVES_TO,
    schedule::scan_pairs,
    stage_events::overviews_of,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// As for the other graph reads; when it strikes the answer is a 503.
const TIMEOUT: &str = "SET LOCAL statement_timeout = '5000ms'";

/// The releases overview, from Postgres.
#[derive(Clone)]
pub struct PgReleaseOverviewRepository {
    pool: Pool,
}

impl PgReleaseOverviewRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Runs `read` in the tenant's transaction, under the statement timeout.
    async fn bounded<T, F>(&self, tenant: &TenantId, read: F) -> Result<T, ReleaseOverviewError>
    where
        T: Send + 'static,
        F: for<'c> FnOnce(
                &'c mut AsyncPgConnection,
            ) -> Pin<
                Box<dyn Future<Output = Result<T, diesel::result::Error>> + Send + 'c>,
            > + Send
            + 'static,
    {
        db::with_tenant(&self.pool, tenant, move |conn| {
            async move {
                sql_query(TIMEOUT).execute(conn).await?;
                read(conn).await
            }
            .boxed()
        })
        .await
        .map_err(|_| ReleaseOverviewError::Unavailable)
    }
}

#[derive(QueryableByName)]
struct HeadRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    service_name: String,
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    project_name: String,
    #[diesel(sql_type = Text)]
    version: String,
    #[diesel(sql_type = Text)]
    tags: String,
    #[diesel(sql_type = Bool)]
    withdrawn: bool,
}

#[derive(QueryableByName)]
struct Link {
    #[diesel(sql_type = Text)]
    of_id: String,
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    service_name: String,
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    project_name: String,
    #[diesel(sql_type = Text)]
    version: String,
    #[diesel(sql_type = Bool)]
    archived: bool,
    #[diesel(sql_type = Bool)]
    withdrawn: bool,
    #[diesel(sql_type = Bool)]
    manual: bool,
    #[diesel(sql_type = Bool)]
    sbom: bool,
}

impl Link {
    fn row(self) -> LinkRow {
        LinkRow {
            of_id: self.of_id,
            service_version_id: self.id,
            service_id: self.service_id,
            service_name: self.service_name,
            project_id: self.project_id,
            project_name: self.project_name,
            version: self.version,
            archived: self.archived,
            withdrawn: self.withdrawn,
            manual: self.manual,
            sbom: self.sbom,
        }
    }
}

/// The joins and columns of the linked version `merged.other`, and the first
/// `$2` of each release by name.
const RANKED: &str = "SELECT of_id::text AS of_id, id::text AS id, service_id::text AS service_id, service_name, \
           project_id::text AS project_id, project_name, version, archived, withdrawn, manual, sbom \
         FROM (SELECT m.of_id, v.id, s.id AS service_id, s.name AS service_name, pr.id AS project_id, \
             pr.name AS project_name, v.version, v.archived, \
             v.archived OR s.archived OR pr.archived AS withdrawn, m.manual, m.sbom, \
             row_number() OVER (PARTITION BY m.of_id \
               ORDER BY s.name, pr.name, v.sort_parseable, v.sort_key, v.id) AS nth \
           FROM merged m \
           JOIN service_versions v ON v.tenant_id = current_tenant_id() AND v.id = m.other \
           JOIN services s ON s.tenant_id = v.tenant_id AND s.id = v.service_id \
           JOIN projects pr ON pr.tenant_id = v.tenant_id AND pr.id = v.project_id) ranked \
         WHERE nth <= $2 ORDER BY of_id, nth";

/// One row per release and linked version, with where the link comes from.
const MERGED: &str = "merged AS ( \
       SELECT of_id, other, bool_or(source = 'manual') AS manual, bool_or(source = 'sbom') AS sbom \
       FROM linked WHERE other <> of_id GROUP BY of_id, other)";

/// The service versions that the releases in `$1` link to by hand, or through
/// a package that is one: the only service with its purl, and that version
/// (as the dependency reads resolve it, REQ-DEP-007).
async fn upstream(
    conn: &mut AsyncPgConnection,
    ids: &[String],
    most: i64,
) -> Result<Vec<Link>, diesel::result::Error> {
    sql_query(format!(
        "WITH deps AS MATERIALIZED ( \
           SELECT d.service_version_id AS of_id, d.source, d.target_service_version_id AS other, \
             d.target_package_id AS package \
           FROM dependencies d \
           WHERE d.tenant_id = current_tenant_id() AND d.service_version_id = ANY($1::text[]::uuid[])), \
         packaged AS MATERIALIZED ( \
           SELECT deps.of_id, deps.source, p.version, split_part(p.purl, '@', 1) AS purl \
           FROM deps JOIN packages p ON p.tenant_id = current_tenant_id() AND p.id = deps.package \
           WHERE p.purl IS NOT NULL), \
         registered AS MATERIALIZED ( \
           SELECT s.purl, min(s.id::text)::uuid AS service_id FROM services s \
           WHERE s.tenant_id = current_tenant_id() AND s.purl IN (SELECT purl FROM packaged) \
           GROUP BY s.purl HAVING count(*) = 1), \
         linked AS ( \
           SELECT of_id, source, other FROM deps WHERE other IS NOT NULL \
           UNION ALL \
           SELECT k.of_id, k.source, v.id FROM packaged k \
           JOIN registered r ON r.purl = k.purl \
           JOIN service_versions v ON v.tenant_id = current_tenant_id() \
             AND v.service_id = r.service_id AND v.version = k.version), \
         {MERGED} \
         {}",
        RANKED
    ))
    .bind::<Array<Text>, _>(ids)
    .bind::<BigInt, _>(most)
    .load(conn)
    .await
}

/// The service versions that link to the releases in `$1`, by hand or through a
/// package that is one of them. Withdrawn ones are left out.
///
/// Very many may depend on one release, so they are not sorted before they are
/// cut: per release the first `$2` distinct ones that the indexes yield are
/// read, and only those are then given their origins and ordered. A dependent
/// has at most two rows (by hand and by SBOM) for the version and two for each
/// package that is it, so that many times `$2` rows hold `$2` dependents when
/// there are as many.
async fn downstream(
    conn: &mut AsyncPgConnection,
    ids: &[String],
    most: i64,
) -> Result<Vec<Link>, diesel::result::Error> {
    sql_query(format!(
        "{RESOLVES_TO}, \
         targets AS MATERIALIZED ( \
           SELECT m.id AS of_id, p.id AS package FROM mine m \
           JOIN theirs p ON p.version = m.version AND p.purl = m.purl), \
         picked AS ( \
           SELECT asked.of_id, found.other \
           FROM unnest($1::text[]::uuid[]) AS asked(of_id) \
           CROSS JOIN LATERAL ( \
             SELECT DISTINCT read.other FROM ( \
               SELECT l.other FROM ( \
                 SELECT d.service_version_id AS other FROM dependencies d \
                 WHERE d.tenant_id = current_tenant_id() AND d.target_service_version_id = asked.of_id \
                 UNION ALL \
                 SELECT d.service_version_id FROM targets t \
                 JOIN dependencies d ON d.tenant_id = current_tenant_id() \
                   AND d.target_package_id = t.package \
                 WHERE t.of_id = asked.of_id) l \
               JOIN service_versions v ON v.tenant_id = current_tenant_id() AND v.id = l.other \
               JOIN services s ON s.tenant_id = v.tenant_id AND s.id = v.service_id \
               JOIN projects pr ON pr.tenant_id = v.tenant_id AND pr.id = v.project_id \
               WHERE l.other <> asked.of_id AND NOT (v.archived OR s.archived OR pr.archived) \
               LIMIT (SELECT $2 * 2 * (1 + count(*)) FROM targets)) read \
             LIMIT $2) found), \
         linked AS ( \
           SELECT k.of_id, k.other, d.source FROM picked k \
           JOIN dependencies d ON d.tenant_id = current_tenant_id() AND d.service_version_id = k.other \
           WHERE d.target_service_version_id = k.of_id \
             OR d.target_package_id IN (SELECT t.package FROM targets t WHERE t.of_id = k.of_id)), \
         {MERGED} \
         {}",
        RANKED
    ))
    .bind::<Array<Text>, _>(ids)
    .bind::<BigInt, _>(most)
    .load(conn)
    .await
}

impl ReleaseOverviewRepository for PgReleaseOverviewRepository {
    fn scan<'a>(
        &'a self,
        tenant: &'a TenantId,
        scan: &'a ScheduleScan,
    ) -> Fut<'a, Result<Vec<SchedulePair>, ReleaseOverviewError>> {
        let scan = scan.clone();
        Box::pin(self.bounded(tenant, move |conn| scan_pairs(conn, scan).boxed()))
    }

    fn overviews<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<HashMap<String, Overview>, ReleaseOverviewError>> {
        let ids = service_version_ids.to_vec();
        Box::pin(async move {
            if ids.is_empty() {
                return Ok(HashMap::new());
            }
            self.bounded(tenant, move |conn| {
                async move { overviews_of(conn, &ids).await }.boxed()
            })
            .await
        })
    }

    fn heads<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<Vec<ReleaseHead>, ReleaseOverviewError>> {
        let ids = service_version_ids.to_vec();
        Box::pin(async move {
            let rows: Vec<HeadRow> = self
                .bounded(tenant, move |conn| {
                    async move {
                        sql_query(
                            "SELECT v.id::text AS id, s.id::text AS service_id, s.name AS service_name, \
                               pr.id::text AS project_id, pr.name AS project_name, v.version, \
                               v.tags::text AS tags, v.archived OR s.archived OR pr.archived AS withdrawn \
                             FROM service_versions v \
                             JOIN services s ON s.tenant_id = v.tenant_id AND s.id = v.service_id \
                             JOIN projects pr ON pr.tenant_id = v.tenant_id AND pr.id = v.project_id \
                             WHERE v.tenant_id = current_tenant_id() AND v.id = ANY($1::text[]::uuid[])",
                        )
                        .bind::<Array<Text>, _>(&ids)
                        .load(conn)
                        .await
                    }
                    .boxed()
                })
                .await?;
            Ok(rows
                .into_iter()
                .map(|row| ReleaseHead {
                    service_version_id: row.id,
                    service_id: row.service_id,
                    service_name: row.service_name,
                    project_id: row.project_id,
                    project_name: row.project_name,
                    version: row.version,
                    tags: serde_json::from_str(&row.tags).unwrap_or_default(),
                    withdrawn: row.withdrawn,
                })
                .collect())
        })
    }

    fn links<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<LinkSet, ReleaseOverviewError>> {
        let ids = service_version_ids.to_vec();
        Box::pin(async move {
            // One more than is kept, to know that there are more.
            let most = i64::try_from(LINKS_MAX + 1).unwrap_or(i64::MAX);
            self.bounded(tenant, move |conn| {
                async move {
                    let upstream = upstream(conn, &ids, most).await?;
                    let downstream = downstream(conn, &ids, most).await?;
                    Ok(LinkSet {
                        upstream: upstream.into_iter().map(Link::row).collect(),
                        downstream: downstream.into_iter().map(Link::row).collect(),
                    })
                }
                .boxed()
            })
            .await
        })
    }
}
