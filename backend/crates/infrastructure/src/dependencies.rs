//! Dependencies in Postgres (task T6.2). Tenant-scoped with row-level security
//! (migration `dependencies`); every call goes through [`db::with_tenant`].
//!
//! A manual link is one `INSERT .. ON CONFLICT DO NOTHING` against the partial
//! unique indexes, then a select of the existing row, so two requests at once
//! end in one row.

use std::{
    future::Future,
    pin::Pin,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use diesel::{
    QueryableByName,
    sql_types::{BigInt, Bool, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    dependencies::{
        AddOutcome, DependencyError, DependencyItem, DependencyQuery, DependencyRepository,
        NewTarget, Source, Target,
    },
    projects::{Actor, ActorKind},
};
use tracersaurus_domain::TenantId;

use crate::{
    db::{self, DbError, Pool, TenantWork},
    dependency_graph::{RESOLVE, RESOLVED, UNRESOLVED},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type Done<T> = Result<Result<T, DependencyError>, diesel::result::Error>;

/// Dependencies, kept in Postgres.
#[derive(Clone)]
pub struct PgDependencyRepository {
    pub(crate) pool: Pool,
}

impl PgDependencyRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn micros(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_micros()).ok())
        .unwrap_or(0)
}

fn error(_: DbError) -> DependencyError {
    DependencyError::Unavailable
}

/// A row with its target, from the SELECT in [`select_item`].
#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_version_id: String,
    #[diesel(sql_type = Text)]
    source: String,
    #[diesel(sql_type = Nullable<Text>)]
    sbom_id: Option<String>,
    #[diesel(sql_type = BigInt)]
    created_micros: i64,
    #[diesel(sql_type = Text)]
    created_by_kind: String,
    #[diesel(sql_type = Text)]
    created_by_id: String,
    #[diesel(sql_type = Text)]
    created_by_name: String,
    #[diesel(sql_type = Bool)]
    has_children: bool,
    #[diesel(sql_type = Nullable<Text>)]
    p_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    p_key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    p_purl: Option<String>,
    #[diesel(sql_type = Nullable<Bool>)]
    p_missing: Option<bool>,
    #[diesel(sql_type = Nullable<Text>)]
    p_name: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    p_version: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    t_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    t_service_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    t_service_name: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    t_project_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    t_version: Option<String>,
    #[diesel(sql_type = Nullable<Bool>)]
    t_archived: Option<bool>,
    #[diesel(sql_type = Nullable<Text>)]
    resolved: Option<String>,
    #[diesel(sql_type = Bool)]
    unresolved: bool,
}

/// The select of one dependency with its target and the cross-product resolution of a package.
///
/// `has_children` uses `(SELECT true .. LIMIT 1)` and not `EXISTS`: PostgreSQL may
/// answer an `EXISTS` from a hash of the whole table, so that one page read every
/// dependency of the tenant (#264). `(SELECT r.sv::uuid)` is for the same reason
/// as in [`RESOLVE`]: a cast is not leakproof, so it would rule out the index.
fn select_item() -> String {
    format!(
        "SELECT d.id::text AS id, d.service_version_id::text AS service_version_id, \
     d.source, d.sbom_id::text AS sbom_id, \
     (extract(epoch FROM d.created_at) * 1000000)::bigint AS created_micros, d.created_by_kind, d.created_by_id, d.created_by_name, \
     (COALESCE((SELECT true FROM dependencies c WHERE c.service_version_id = d.target_service_version_id LIMIT 1), false) \
      OR COALESCE((SELECT true FROM dependencies c WHERE c.service_version_id = (SELECT r.sv::uuid) AND r.n = 1 LIMIT 1), false) \
      OR COALESCE((SELECT true FROM package_edges e WHERE e.service_version_id = d.service_version_id \
                   AND e.parent_package_id = d.target_package_id LIMIT 1), false)) AS has_children, \
     p.id::text AS p_id, p.key AS p_key, p.purl AS p_purl, p.purl_missing AS p_missing, p.name AS p_name, p.version AS p_version, \
     t.id::text AS t_id, t.service_id::text AS t_service_id, s.name AS t_service_name, \
     t.project_id::text AS t_project_id, t.version AS t_version, t.archived AS t_archived, \
     {RESOLVED}, {UNRESOLVED} \
     FROM dependencies d \
     LEFT JOIN packages p ON p.id = d.target_package_id \
     {RESOLVE} \
     LEFT JOIN service_versions t ON t.id = d.target_service_version_id \
     LEFT JOIN services s ON s.id = t.service_id"
    )
}

fn item(row: Row) -> Option<DependencyItem> {
    let target = match (row.p_id, row.t_id) {
        (Some(id), None) => Target::Package {
            id,
            key: row.p_key?,
            purl: row.p_purl,
            purl_missing: row.p_missing?,
            name: row.p_name?,
            version: row.p_version.filter(|v| !v.is_empty()),
            resolved_service_version_id: row.resolved,
            unresolved: row.unresolved,
        },
        (None, Some(id)) => Target::ServiceVersion {
            id,
            service_id: row.t_service_id?,
            service_name: row.t_service_name?,
            project_id: row.t_project_id?,
            version: row.t_version?,
            archived: row.t_archived?,
        },
        _ => return None,
    };
    Some(DependencyItem {
        id: row.id,
        service_version_id: row.service_version_id,
        target,
        source: Source::parse(&row.source)?,
        sbom_id: row.sbom_id,
        has_children: row.has_children,
        created_at: UNIX_EPOCH
            + Duration::from_micros(u64::try_from(row.created_micros).unwrap_or(0)),
        created_by: Actor {
            kind: if row.created_by_kind == "apiKey" {
                ActorKind::ApiKey
            } else {
                ActorKind::User
            },
            id: row.created_by_id,
            display_name: row.created_by_name,
        },
    })
}

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

#[derive(QueryableByName)]
struct Resolved {
    #[diesel(sql_type = Nullable<Text>)]
    sv: Option<String>,
}

#[derive(QueryableByName)]
struct SourceOnly {
    #[diesel(sql_type = Text)]
    source: String,
}

async fn exists(
    conn: &mut AsyncPgConnection,
    table: &str,
    id: &str,
) -> Result<bool, diesel::result::Error> {
    let rows: Vec<Id> = diesel::sql_query(format!(
        "SELECT id::text AS id FROM {table} WHERE id = $1::uuid"
    ))
    .bind::<Text, _>(id)
    .load(conn)
    .await?;
    Ok(!rows.is_empty())
}

async fn load(
    conn: &mut AsyncPgConnection,
    id: &str,
) -> Result<Option<DependencyItem>, diesel::result::Error> {
    let rows: Vec<Row> = diesel::sql_query(format!("{} WHERE d.id = $1::uuid", select_item()))
        .bind::<Text, _>(id)
        .load(conn)
        .await?;
    Ok(rows.into_iter().next().and_then(item))
}

/// `%`, `_` and `\` in the text are text, not wildcards.
fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

impl DependencyRepository for PgDependencyRepository {
    fn version_exists<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<bool, DependencyError>> {
        Box::pin(async move {
            let id = service_version_id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { exists(conn, "service_versions", &id).await }.boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn add<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        target: NewTarget,
        actor: Actor,
        at: SystemTime,
    ) -> Fut<'a, Result<(DependencyItem, AddOutcome), DependencyError>> {
        Box::pin(async move {
            let version = service_version_id.to_owned();
            let done: Result<(DependencyItem, AddOutcome), DependencyError> =
                db::with_tenant(&self.pool, tenant, move |conn| {
                    async move { add(conn, &version, target, actor, at).await }.boxed()
                })
                .await
                .map_err(error)?;
            done
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        query: &'a DependencyQuery,
    ) -> Fut<'a, Result<Vec<DependencyItem>, DependencyError>> {
        Box::pin(async move {
            let version = service_version_id.to_owned();
            let query = query.clone();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { list(conn, &version, &query).await }.boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn remove<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        dependency_id: &'a str,
    ) -> Fut<'a, Result<(), DependencyError>> {
        Box::pin(async move {
            let (version, id) = (service_version_id.to_owned(), dependency_id.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { remove(conn, &version, &id).await }.boxed()
            })
            .await
            .map_err(error)?
        })
    }
}

async fn add(
    conn: &mut AsyncPgConnection,
    version: &str,
    target: NewTarget,
    actor: Actor,
    at: SystemTime,
) -> Done<(DependencyItem, AddOutcome)> {
    if !exists(conn, "service_versions", version).await? {
        return Ok(Err(DependencyError::NotFound));
    }
    let (package, service) = match &target {
        NewTarget::PackageId(id) => (Some(id.clone()), None),
        NewTarget::ServiceVersionId(id) => (None, Some(id.clone())),
    };
    let found = match (&package, &service) {
        (Some(id), _) => exists(conn, "packages", id).await?,
        (_, Some(id)) => exists(conn, "service_versions", id).await?,
        _ => false,
    };
    if !found {
        return Ok(Err(DependencyError::NotFound));
    }
    let inserted: Vec<Id> = diesel::sql_query(
        "INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, \
         target_service_version_id, source, created_at, created_by_kind, created_by_id, created_by_name) \
         VALUES (current_tenant_id(), $1::uuid, $2::uuid, $3::uuid, 'manual', timestamptz 'epoch' + $4 * interval '1 microsecond', $5, $6, $7) \
         ON CONFLICT DO NOTHING RETURNING id::text AS id",
    )
    .bind::<Text, _>(version)
    .bind::<Nullable<Text>, _>(&package)
    .bind::<Nullable<Text>, _>(&service)
    .bind::<BigInt, _>(micros(at))
    .bind::<Text, _>(actor.kind.as_str())
    .bind::<Text, _>(&actor.id)
    .bind::<Text, _>(&actor.display_name)
    .load(conn)
    .await?;
    let (id, outcome) = if let Some(row) = inserted.into_iter().next() {
        (row.id, AddOutcome::Added)
    } else {
        let existing: Vec<Id> = diesel::sql_query(
            "SELECT id::text AS id FROM dependencies WHERE service_version_id = $1::uuid \
             AND source = 'manual' AND target_package_id IS NOT DISTINCT FROM $2::uuid \
             AND target_service_version_id IS NOT DISTINCT FROM $3::uuid",
        )
        .bind::<Text, _>(version)
        .bind::<Nullable<Text>, _>(&package)
        .bind::<Nullable<Text>, _>(&service)
        .load(conn)
        .await?;
        match existing.into_iter().next() {
            Some(row) => (row.id, AddOutcome::Already),
            None => return Ok(Err(DependencyError::Unavailable)),
        }
    };
    Ok(match load(conn, &id).await? {
        Some(item) => Ok((item, outcome)),
        None => Err(DependencyError::Unavailable),
    })
}

async fn list(
    conn: &mut AsyncPgConnection,
    version: &str,
    query: &DependencyQuery,
) -> Done<Vec<DependencyItem>> {
    if !exists(conn, "service_versions", version).await? {
        return Ok(Err(DependencyError::NotFound));
    }
    let mut version = version;
    let resolved_to: String;
    if let Some(parent) = &query.parent_package_id {
        // The packages below a package are the edges of this version's SBOM. A
        // package is a valid parent if it is a direct target or on an edge.
        let known: Vec<Id> = diesel::sql_query(
            "SELECT id::text AS id FROM dependencies WHERE service_version_id = $1::uuid \
               AND target_package_id = $2::uuid \
             UNION ALL SELECT $2::text AS id FROM package_edges WHERE service_version_id = $1::uuid \
               AND (parent_package_id = $2::uuid OR child_package_id = $2::uuid) LIMIT 1",
        )
        .bind::<Text, _>(version)
        .bind::<Text, _>(parent)
        .load(conn)
        .await?;
        if known.is_empty() {
            return Ok(Err(DependencyError::NotFound));
        }
        // A package that resolves to a service version has that version's dependencies below it.
        let found: Vec<Resolved> = diesel::sql_query(format!(
            "SELECT CASE WHEN r.n = 1 THEN r.sv END AS sv FROM packages p {RESOLVE} WHERE p.id = $1::uuid"
        ))
        .bind::<Text, _>(parent)
        .load(conn)
        .await?;
        if let Some(sv) = found.into_iter().find_map(|r| r.sv) {
            resolved_to = sv;
            version = &resolved_to;
        } else {
            // An edge has no row ID of its own: a stable UUID is derived from it.
            let rows: Vec<Row> = diesel::sql_query(format!(
            "SELECT * FROM (SELECT md5(e.sbom_id::text || e.parent_package_id::text || e.child_package_id::text)::uuid::text AS id, \
               e.service_version_id::text AS service_version_id, 'sbom'::text AS source, e.sbom_id::text AS sbom_id, \
               (extract(epoch FROM s.uploaded_at) * 1000000)::bigint AS created_micros, \
               s.uploaded_by_kind AS created_by_kind, s.uploaded_by_id AS created_by_id, s.uploaded_by_name AS created_by_name, \
               (COALESCE((SELECT true FROM package_edges g WHERE g.service_version_id = e.service_version_id \
                          AND g.parent_package_id = e.child_package_id LIMIT 1), false) \
                OR COALESCE((SELECT true FROM dependencies c WHERE c.service_version_id = (SELECT r.sv::uuid) AND r.n = 1 LIMIT 1), false)) AS has_children, \
               p.id::text AS p_id, p.key AS p_key, p.purl AS p_purl, p.purl_missing AS p_missing, p.name AS p_name, p.version AS p_version, \
               NULL::text AS t_id, NULL::text AS t_service_id, NULL::text AS t_service_name, \
               NULL::text AS t_project_id, NULL::text AS t_version, NULL::boolean AS t_archived, \
               {RESOLVED}, {UNRESOLVED} \
             FROM package_edges e \
             JOIN sboms s ON s.tenant_id = e.tenant_id AND s.id = e.sbom_id \
             JOIN packages p ON p.tenant_id = e.tenant_id AND p.id = e.child_package_id \
             {RESOLVE} \
             WHERE e.service_version_id = $1::uuid AND e.parent_package_id = $2::uuid) t \
             WHERE ($3::text IS NULL OR t.id > $3) ORDER BY t.id LIMIT $4"
        ))
        .bind::<Text, _>(version)
        .bind::<Text, _>(parent)
        .bind::<Nullable<Text>, _>(&query.after)
        .bind::<BigInt, _>(i64::from(query.limit) + 1)
        .load(conn)
        .await?;
            return Ok(Ok(rows.into_iter().filter_map(item).collect()));
        }
    }
    let pattern = query.q.as_deref().map(like_escape);
    let rows: Vec<Row> = diesel::sql_query(format!(
        "{} WHERE d.service_version_id = $1::uuid \
         AND ($2::text IS NULL OR d.source = $2) \
         AND ($3::text IS NULL OR d.id > $3::uuid) \
         AND ($4::text IS NULL OR p.name ILIKE '%' || $4 || '%' OR p.purl ILIKE '%' || $4 || '%' \
              OR s.name ILIKE '%' || $4 || '%' OR t.version ILIKE '%' || $4 || '%') \
         ORDER BY d.id LIMIT $5",
        select_item()
    ))
    .bind::<Text, _>(version)
    .bind::<Nullable<Text>, _>(query.source.map(|s| s.as_str().to_owned()))
    .bind::<Nullable<Text>, _>(&query.after)
    .bind::<Nullable<Text>, _>(&pattern)
    .bind::<BigInt, _>(i64::from(query.limit) + 1)
    .load(conn)
    .await?;
    Ok(Ok(rows.into_iter().filter_map(item).collect()))
}

async fn remove(conn: &mut AsyncPgConnection, version: &str, id: &str) -> Done<()> {
    let found: Vec<SourceOnly> = diesel::sql_query(
        "SELECT source FROM dependencies WHERE id = $1::uuid AND service_version_id = $2::uuid",
    )
    .bind::<Text, _>(id)
    .bind::<Text, _>(version)
    .load(conn)
    .await?;
    let Some(row) = found.into_iter().next() else {
        return Ok(Err(DependencyError::NotFound));
    };
    if row.source != "manual" {
        return Ok(Err(DependencyError::SbomLink));
    }
    diesel::sql_query("DELETE FROM dependencies WHERE id = $1::uuid")
        .bind::<Text, _>(id)
        .execute(conn)
        .await?;
    Ok(Ok(()))
}
