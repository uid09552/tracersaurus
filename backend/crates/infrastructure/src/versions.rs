//! Service versions in Postgres (task T4.1). Tenant-scoped with row-level
//! security (migration `service_versions`); every call goes through
//! [`db::with_tenant`], so another tenant's rows are never visible, by ID or
//! through a service.
//!
//! The sort key is computed by the domain and stored with the row. Ascending
//! and descending order both put unparseable versions last, so the order is
//! `sort_parseable` descending, then the key in the wanted direction.

use std::{collections::BTreeMap, future::Future, pin::Pin};

use diesel::{
    dsl::sql,
    prelude::*,
    sql_query,
    sql_types::{Array, BigInt, Bool, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind},
    services::TagFilter,
    versions::{
        Lookup, VersionChange, VersionError, VersionItem, VersionQuery, VersionRecord,
        VersionRepository, VersionSort, change_time, rule_problem,
    },
};
use tracersaurus_domain::{FieldProblem, TenantId};

use crate::{
    db::{self, DbError, Pool, TenantWork},
    services::rule_of,
    sqltime::{from_micros, micros, ts, ts_opt},
};

diesel::table! {
    service_versions (id) {
        id -> Uuid,
        tenant_id -> Uuid,
        project_id -> Uuid,
        service_id -> Uuid,
        version -> Text,
        sort_parseable -> Bool,
        sort_key -> Text,
        release_notes -> Nullable<Text>,
        tags -> Text,
        archived -> Bool,
        created_at -> Timestamptz,
        created_by_kind -> Text,
        created_by_id -> Text,
        created_by_name -> Text,
        updated_at -> Nullable<Timestamptz>,
    }
}

diesel::table! {
    /// The archive audit columns of the same table (diesel tuples stop at 16 columns).
    #[sql_name = "service_versions"]
    archive_audit (id) {
        id -> Uuid,
        archive_changed_at -> Nullable<Timestamptz>,
        archive_changed_by_kind -> Nullable<Text>,
        archive_changed_by_id -> Nullable<Text>,
        archive_changed_by_name -> Nullable<Text>,
    }
}

diesel::table! {
    services (id) {
        id -> Uuid,
        project_id -> Uuid,
    }
}

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the tenants migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a row of `service_versions` is read as. Ids are text, so no `uuid` crate is needed.
type Row = (
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    bool,
    i64,
    String,
    String,
    String,
    Option<i64>,
    String,
);

macro_rules! columns {
    () => {
        (
            sql::<Text>("service_versions.id::text"),
            sql::<Text>("service_versions.service_id::text"),
            sql::<Text>("service_versions.project_id::text"),
            service_versions::version,
            service_versions::release_notes,
            sql::<Text>("service_versions.tags::text"),
            service_versions::archived,
            sql::<BigInt>("(extract(epoch from service_versions.created_at) * 1000000)::bigint"),
            service_versions::created_by_kind,
            service_versions::created_by_id,
            service_versions::created_by_name,
            sql::<Nullable<BigInt>>(
                "(extract(epoch from service_versions.updated_at) * 1000000)::bigint",
            ),
            sql::<Text>("(SELECT s.name FROM services s WHERE s.id = service_versions.service_id)"),
        )
    };
}

fn error(error: DbError) -> VersionError {
    match error {
        DbError::Conflict => VersionError::Conflict,
        _ => VersionError::Unavailable,
    }
}

fn json(tags: &BTreeMap<String, String>) -> String {
    serde_json::to_string(tags).unwrap_or_else(|_| "{}".to_owned())
}

fn item_from(row: Row) -> VersionItem {
    let kind = if row.8 == "apiKey" {
        ActorKind::ApiKey
    } else {
        ActorKind::User
    };
    VersionItem {
        id: row.0,
        service_id: row.1,
        project_id: row.2,
        service_name: row.12,
        version: row.3,
        release_notes: row.4,
        tags: serde_json::from_str(&row.5).unwrap_or_default(),
        archived: row.6,
        created_at: from_micros(row.7),
        created_by: Actor {
            kind,
            id: row.9,
            display_name: row.10,
        },
        updated_at: row.11.map(from_micros),
    }
}

#[derive(AsChangeset)]
#[diesel(table_name = service_versions)]
struct Changes {
    release_notes: Option<String>,
    archived: Option<bool>,
}

/// Service versions, kept in Postgres.
#[derive(Clone)]
pub struct PgVersionRepository {
    pub(crate) pool: Pool,
}

impl PgVersionRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

/// The project of a service, if the service is visible to the current tenant.
async fn project_of(
    conn: &mut diesel_async::AsyncPgConnection,
    service_id: &str,
) -> Result<Option<String>, diesel::result::Error> {
    services::table
        .filter(
            sql::<Bool>("services.id = as_uuid(")
                .bind::<Text, _>(service_id.to_owned())
                .sql(")"),
        )
        .select(sql::<Text>("services.project_id::text"))
        .first::<String>(conn)
        .await
        .optional()
}

/// Stores a version. The service was found in this transaction.
pub(crate) async fn insert(
    conn: &mut diesel_async::AsyncPgConnection,
    project_id: &str,
    record: &VersionRecord,
) -> Result<VersionItem, diesel::result::Error> {
    let uuid = |text: &str| {
        sql::<diesel::sql_types::Uuid>("CAST(")
            .bind::<Text, _>(text.to_owned())
            .sql(" AS uuid)")
    };
    let row: Row = diesel::insert_into(service_versions::table)
        .values((
            service_versions::tenant_id.eq(current_tenant_id()),
            service_versions::project_id.eq(uuid(project_id)),
            service_versions::service_id.eq(uuid(&record.service_id)),
            service_versions::version.eq(&record.version),
            service_versions::sort_parseable.eq(record.sort.parseable),
            service_versions::sort_key.eq(&record.sort.key),
            service_versions::release_notes.eq(&record.release_notes),
            service_versions::tags.eq(sql::<Text>("CAST(")
                .bind::<Text, _>(json(&record.tags))
                .sql(" AS jsonb)")),
            service_versions::created_at.eq(ts!(record.at)),
            service_versions::created_by_kind.eq(record.actor.kind.as_str()),
            service_versions::created_by_id.eq(&record.actor.id),
            service_versions::created_by_name.eq(&record.actor.display_name),
        ))
        .returning(columns!())
        .get_result(conn)
        .await?;
    Ok(item_from(row))
}

/// Why `version` may not be created for the service: its rule (REQ-VER-012),
/// read in the transaction that would insert the version.
pub(crate) async fn refusal(
    conn: &mut diesel_async::AsyncPgConnection,
    service_id: &str,
    pointer: &str,
    version: &str,
) -> Result<Option<FieldProblem>, diesel::result::Error> {
    #[derive(QueryableByName)]
    struct Stored {
        #[diesel(sql_type = Nullable<Text>)]
        format: Option<String>,
        #[diesel(sql_type = Nullable<Text>)]
        pattern: Option<String>,
    }
    let stored: Option<Stored> = sql_query(
        "SELECT version_format AS format, version_pattern AS pattern \
         FROM services WHERE id = as_uuid($1)",
    )
    .bind::<Text, _>(service_id.to_owned())
    .get_result(conn)
    .await
    .optional()?;
    let rule = stored.and_then(|s| rule_of(s.format.as_deref(), s.pattern.as_deref()));
    Ok(rule_problem(rule.as_ref(), pointer, version))
}

/// The version with this string, locked until the transaction ends.
pub(crate) async fn locked(
    conn: &mut diesel_async::AsyncPgConnection,
    service_id: &str,
    version: &str,
) -> Result<Option<VersionItem>, diesel::result::Error> {
    let row: Option<Row> = service_versions::table
        .filter(
            sql::<Bool>("service_versions.service_id = as_uuid(")
                .bind::<Text, _>(service_id.to_owned())
                .sql(")"),
        )
        .filter(service_versions::version.eq(version.to_owned()))
        .select(columns!())
        .for_update()
        .first(conn)
        .await
        .optional()?;
    Ok(row.map(item_from))
}

/// Changes a version if its last change was at `expected`, else gives `None`.
pub(crate) async fn change(
    conn: &mut diesel_async::AsyncPgConnection,
    id: &str,
    expected: std::time::SystemTime,
    change: &VersionChange,
) -> Result<Option<VersionItem>, diesel::result::Error> {
    let tags = change.patch.tags.as_ref().map(json);
    let changes = Changes {
        release_notes: change.patch.release_notes.clone(),
        archived: change.patch.archived,
    };
    // The ETag is compared in the UPDATE itself, so two writers
    // holding the same ETag cannot both succeed.
    let row: Option<Row> = diesel::update(
        service_versions::table
            .filter(
                sql::<Bool>("service_versions.id = as_uuid(")
                    .bind::<Text, _>(id)
                    .sql(")"),
            )
            .filter(
                sql::<Bool>(
                    "coalesce(service_versions.updated_at, service_versions.created_at) = ",
                )
                .bind::<BigInt, _>(micros(expected))
                .sql(" * INTERVAL '1 microsecond' + TIMESTAMPTZ 'epoch'"),
            ),
    )
    .set((
        &changes,
        service_versions::tags.eq(sql::<Text>("COALESCE(CAST(")
            .bind::<Nullable<Text>, _>(tags)
            .sql(" AS jsonb), service_versions.tags)")),
        service_versions::updated_at.eq(ts_opt!(change.at)),
    ))
    .returning(columns!())
    .get_result(conn)
    .await
    .optional()?;
    Ok(row.map(item_from))
}

enum Outcome<T> {
    Done(T),
    NoService,
    Stale,
    /// The version does not follow the rule of the service.
    Refused(FieldProblem),
}

impl VersionRepository for PgVersionRepository {
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        version: &'a str,
    ) -> Fut<'a, Result<Lookup, VersionError>> {
        Box::pin(async move {
            let (service_id, version) = (service_id.to_owned(), version.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    if project_of(conn, &service_id).await?.is_none() {
                        return Ok(Lookup::NoService);
                    }
                    let row: Option<Row> = service_versions::table
                        .filter(
                            sql::<Bool>("service_versions.service_id = as_uuid(")
                                .bind::<Text, _>(service_id)
                                .sql(")"),
                        )
                        .filter(service_versions::version.eq(version))
                        .select(columns!())
                        .first(conn)
                        .await
                        .optional()?;
                    Ok(row.map_or(Lookup::Missing, |r| Lookup::Found(Box::new(item_from(r)))))
                }
                .boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: VersionRecord,
    ) -> Fut<'a, Result<VersionItem, VersionError>> {
        Box::pin(async move {
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let Some(project_id) = project_of(conn, &record.service_id).await? else {
                        return Ok(Outcome::NoService);
                    };
                    if let Some(problem) =
                        refusal(conn, &record.service_id, "#/path/version", &record.version).await?
                    {
                        return Ok(Outcome::Refused(problem));
                    }
                    Ok(Outcome::Done(insert(conn, &project_id, &record).await?))
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            match outcome {
                Outcome::Done(item) => Ok(item),
                Outcome::Refused(problem) => Err(VersionError::Invalid(vec![problem])),
                _ => Err(VersionError::NotFound),
            }
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<VersionItem>, VersionError>> {
        Box::pin(async move {
            let id = id.to_owned();
            let row: Option<Row> = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    service_versions::table
                        .filter(
                            sql::<Bool>("service_versions.id = as_uuid(")
                                .bind::<Text, _>(id)
                                .sql(")"),
                        )
                        .select(columns!())
                        .first(conn)
                        .await
                        .optional()
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            Ok(row.map(item_from))
        })
    }

    fn get_many<'a>(
        &'a self,
        tenant: &'a TenantId,
        ids: &'a [String],
    ) -> Fut<'a, Result<Vec<VersionItem>, VersionError>> {
        Box::pin(async move {
            let ids = ids.to_vec();
            let rows: Vec<Row> = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    service_versions::table
                        .filter(
                            sql::<Bool>("service_versions.id = ANY(")
                                .bind::<Array<Text>, _>(ids)
                                .sql("::uuid[])"),
                        )
                        .select(columns!())
                        .load(conn)
                        .await
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            Ok(rows.into_iter().map(item_from).collect())
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        query: &'a VersionQuery,
    ) -> Fut<'a, Result<Vec<VersionItem>, VersionError>> {
        Box::pin(async move {
            let (query, service_id) = (query.clone(), service_id.to_owned());
            let rows: Option<Vec<Row>> = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    if project_of(conn, &service_id).await?.is_none() {
                        return Ok(None);
                    }
                    let base = || {
                        let mut select = service_versions::table
                            .select(columns!())
                            .filter(
                                sql::<Bool>("service_versions.service_id = as_uuid(").bind::<Text, _>(service_id.clone()).sql(")"),
                            )
                            .into_boxed();
                        if !query.include_archived {
                            select = select.filter(service_versions::archived.eq(false));
                        }
                        for TagFilter { key, value } in query.filters() {
                            select = match value {
                                None => select.filter(
                                    sql::<Bool>("jsonb_exists(service_versions.tags, ")
                                        .bind::<Text, _>(key)
                                        .sql(")"),
                                ),
                                Some(value) => select.filter(
                                    sql::<Bool>("service_versions.tags @> CAST(")
                                        .bind::<Text, _>(json(&BTreeMap::from([(key, value)])))
                                        .sql(" AS jsonb)"),
                                ),
                            };
                        }
                        select
                    };
                    let (cmp, direction) = if query.descending {
                        ("<", "DESC")
                    } else {
                        (">", "ASC")
                    };
                    let wanted = i64::from(query.limit) + 1;
                    let rows = match (query.sort, &query.after) {
                        // Parseable versions come first in both directions. The
                        // two classes are read apart, so that each read starts
                        // at the cursor in the index instead of skipping rows.
                        (VersionSort::Version, after) => {
                            let order = format!(
                                "service_versions.sort_parseable DESC, \
                                 service_versions.sort_key {direction}, service_versions.id {direction}"
                            );
                            let Some((key, id)) = after else {
                                let first = base().order(sql::<Text>(&order));
                                return Ok(Some(first.limit(wanted).load(conn).await?));
                            };
                            let parseable = !key.starts_with('B');
                            let next = base()
                                .filter(service_versions::sort_parseable.eq(parseable))
                                .filter(
                                    sql::<Bool>(&format!(
                                        "(service_versions.sort_key, service_versions.id) {cmp} (CAST("
                                    ))
                                    .bind::<Text, _>(key.clone())
                                    .sql(" AS text) COLLATE \"C\", CAST(")
                                    .bind::<Text, _>(id.clone())
                                    .sql(" AS uuid))"),
                                )
                                .order(sql::<Text>(&order));
                            let mut rows: Vec<Row> = next.limit(wanted).load(conn).await?;
                            let missing = wanted - i64::try_from(rows.len()).unwrap_or(wanted);
                            if parseable && missing > 0 {
                                let rest = base()
                                    .filter(service_versions::sort_parseable.eq(false))
                                    .order(sql::<Text>(&order));
                                rows.extend(rest.limit(missing).load::<Row>(conn).await?);
                            }
                            rows
                        }
                        (VersionSort::CreatedAt, after) => {
                            let mut select = base();
                            if let Some((key, id)) = after {
                                select = select.filter(
                                    sql::<Bool>(&format!(
                                        "(service_versions.created_at, service_versions.id) {cmp} \
                                         (TIMESTAMPTZ 'epoch' + CAST("
                                    ))
                                    .bind::<Text, _>(key.clone())
                                    .sql(" AS bigint) * INTERVAL '1 microsecond', CAST(")
                                    .bind::<Text, _>(id.clone())
                                    .sql(" AS uuid))"),
                                );
                            }
                            select
                                .order(sql::<Text>(&format!(
                                    "service_versions.created_at {direction}, service_versions.id {direction}"
                                )))
                                .limit(wanted)
                                .load(conn)
                                .await?
                        }
                    };
                    Ok(Some(rows))
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            rows.map(|rows| rows.into_iter().map(item_from).collect())
                .ok_or(VersionError::NotFound)
        })
    }

    fn overwrite<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        mut change: VersionChange,
    ) -> Fut<'a, Result<(VersionItem, bool), VersionError>> {
        Box::pin(async move {
            let id = id.to_owned();
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    // Writers of this version queue here, one after the other.
                    let row: Option<Row> = service_versions::table
                        .filter(
                            sql::<Bool>("service_versions.id = as_uuid(")
                                .bind::<Text, _>(&id)
                                .sql(")"),
                        )
                        .select(columns!())
                        .for_no_key_update()
                        .first(conn)
                        .await
                        .optional()?;
                    let Some(current) = row.map(item_from) else {
                        return Ok(Outcome::NoService);
                    };
                    if current.archived {
                        return Ok(Outcome::Done(Err(())));
                    }
                    if !change.patch.changes(&current) {
                        return Ok(Outcome::Done(Ok((current, false))));
                    }
                    change.at = change_time(change.at, &current);
                    let last = current.updated_at.unwrap_or(current.created_at);
                    Ok(match self::change(conn, &id, last, &change).await? {
                        Some(item) => Outcome::Done(Ok((item, true))),
                        None => Outcome::Stale,
                    })
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            match outcome {
                Outcome::Done(Ok(written)) => Ok(written),
                Outcome::Done(Err(())) => Err(VersionError::Archived),
                Outcome::Stale => Err(VersionError::Conflict),
                Outcome::NoService => Err(VersionError::NotFound),
                Outcome::Refused(problem) => Err(VersionError::Invalid(vec![problem])),
            }
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: VersionChange,
    ) -> Fut<'a, Result<VersionItem, VersionError>> {
        Box::pin(async move {
            let Some(expected) = etag_time(expected_etag) else {
                return Err(VersionError::PreconditionFailed);
            };
            let id = id.to_owned();
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let archive_change = change.patch.archived.is_some();
                    let changed = self::change(conn, &id, expected, &change).await?;
                    if let Some(item) = changed {
                        if archive_change {
                            // Who and when archived or restored, in the same transaction.
                            diesel::update(
                                archive_audit::table.filter(
                                    sql::<Bool>("service_versions.id = as_uuid(")
                                        .bind::<Text, _>(&id)
                                        .sql(")"),
                                ),
                            )
                            .set((
                                archive_audit::archive_changed_at.eq(ts_opt!(change.at)),
                                archive_audit::archive_changed_by_kind
                                    .eq(change.actor.kind.as_str()),
                                archive_audit::archive_changed_by_id.eq(&change.actor.id),
                                archive_audit::archive_changed_by_name
                                    .eq(&change.actor.display_name),
                            ))
                            .execute(conn)
                            .await?;
                        }
                        return Ok(Outcome::Done(item));
                    }
                    // No row changed: the version is missing, or its ETag moved.
                    let exists: Option<String> = service_versions::table
                        .filter(
                            sql::<Bool>("service_versions.id = as_uuid(")
                                .bind::<Text, _>(&id)
                                .sql(")"),
                        )
                        .select(sql::<Text>("service_versions.id::text"))
                        .first(conn)
                        .await
                        .optional()?;
                    Ok(if exists.is_some() {
                        Outcome::Stale
                    } else {
                        Outcome::NoService
                    })
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            match outcome {
                Outcome::Done(item) => Ok(item),
                Outcome::Stale => Err(VersionError::PreconditionFailed),
                Outcome::NoService => Err(VersionError::NotFound),
                Outcome::Refused(problem) => Err(VersionError::Invalid(vec![problem])),
            }
        })
    }
}

/// The time an ETag stands for, `"<microseconds since the epoch>"`.
fn etag_time(etag: &str) -> Option<std::time::SystemTime> {
    let micros: u64 = etag.strip_prefix('"')?.strip_suffix('"')?.parse().ok()?;
    std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_micros(micros))
}
