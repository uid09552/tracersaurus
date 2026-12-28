//! Services in Postgres (task T3.2). Tenant-scoped with row-level security
//! (migration `services`); every call goes through [`db::with_tenant`], so
//! another tenant's rows are never visible, by ID or through a project.
//!
//! Tags are `jsonb`. They are written as `CAST(<text> AS jsonb)` and read as
//! text, so no diesel `serde_json` feature is needed.

use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use diesel::{
    dsl::sql,
    prelude::*,
    sql_types::{BigInt, Bool, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind, SortField},
    services::{
        ServiceChange, ServiceError, ServiceItem, ServiceQuery, ServiceRecord, ServiceRepository,
        TagFilter,
    },
};
use tracersaurus_domain::{TenantId, VersionRule};

use crate::{
    db::{self, DbError, Pool, TenantWork},
    sqltime::{from_micros, micros, ts, ts_opt},
};

diesel::table! {
    services (id) {
        id -> Uuid,
        tenant_id -> Uuid,
        project_id -> Uuid,
        name -> Text,
        description -> Nullable<Text>,
        purl -> Nullable<Text>,
        tags -> Text,
        archived -> Bool,
        created_at -> Timestamptz,
        created_by_kind -> Text,
        created_by_id -> Text,
        created_by_name -> Text,
        updated_at -> Nullable<Timestamptz>,
        version_format -> Nullable<Text>,
        version_pattern -> Nullable<Text>,
    }
}

diesel::table! {
    projects (id) {
        id -> Uuid,
    }
}

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the tenants migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a row of `services` is read as. Ids are text, so no `uuid` crate is needed.
type Row = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    bool,
    i64,
    String,
    String,
    String,
    Option<i64>,
    Option<String>,
    Option<String>,
    Option<String>,
);

macro_rules! columns {
    () => {
        (
            sql::<Text>("services.id::text"),
            sql::<Text>("services.project_id::text"),
            services::name,
            services::description,
            services::purl,
            sql::<Text>("services.tags::text"),
            services::archived,
            sql::<BigInt>("(extract(epoch from services.created_at) * 1000000)::bigint"),
            services::created_by_kind,
            services::created_by_id,
            services::created_by_name,
            sql::<Nullable<BigInt>>("(extract(epoch from services.updated_at) * 1000000)::bigint"),
            // The newest version that is not archived: parseable first, then the highest key.
            sql::<Nullable<Text>>(
                "(SELECT sv.version FROM service_versions sv WHERE sv.service_id = services.id \
                 AND NOT sv.archived ORDER BY sv.sort_parseable DESC, sv.sort_key DESC LIMIT 1)",
            ),
            services::version_format,
            services::version_pattern,
        )
    };
}

/// The time an ETag stands for, `"<microseconds since the epoch>"`.
fn etag_time(etag: &str) -> Option<SystemTime> {
    let micros: u64 = etag.strip_prefix('"')?.strip_suffix('"')?.parse().ok()?;
    UNIX_EPOCH.checked_add(Duration::from_micros(micros))
}

fn error(error: DbError) -> ServiceError {
    match error {
        DbError::Conflict => ServiceError::Conflict,
        _ => ServiceError::Unavailable,
    }
}

fn json(tags: &BTreeMap<String, String>) -> String {
    serde_json::to_string(tags).unwrap_or_else(|_| "{}".to_owned())
}

/// The stored rule; the table's check keeps format and pattern consistent.
pub(crate) fn rule_of(format: Option<&str>, pattern: Option<&str>) -> Option<VersionRule> {
    match format? {
        "semver" => Some(VersionRule::SemVer),
        _ => Some(VersionRule::Pattern(pattern?.to_owned())),
    }
}

fn item_from(row: Row) -> ServiceItem {
    let kind = if row.8 == "apiKey" {
        ActorKind::ApiKey
    } else {
        ActorKind::User
    };
    ServiceItem {
        id: row.0,
        project_id: row.1,
        name: row.2,
        description: row.3,
        purl: row.4,
        tags: serde_json::from_str(&row.5).unwrap_or_default(),
        archived: row.6,
        created_at: from_micros(row.7),
        created_by: Actor {
            kind,
            id: row.9,
            display_name: row.10,
        },
        updated_at: row.11.map(from_micros),
        latest_version: row.12,
        version_rule: rule_of(row.13.as_deref(), row.14.as_deref()),
    }
}

#[derive(AsChangeset)]
#[diesel(table_name = services)]
struct Changes {
    description: Option<String>,
    purl: Option<String>,
    archived: Option<bool>,
    /// The outer `None` leaves the rule alone, the inner one writes NULL.
    version_format: Option<Option<&'static str>>,
    version_pattern: Option<Option<String>>,
}

/// Services, kept in Postgres.
#[derive(Clone)]
pub struct PgServiceRepository {
    pub(crate) pool: Pool,
}

impl PgServiceRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

/// Whether the project is visible to the current tenant.
async fn project_visible(
    conn: &mut diesel_async::AsyncPgConnection,
    id: &str,
) -> Result<bool, diesel::result::Error> {
    Ok(projects::table
        .filter(
            sql::<Bool>("projects.id = as_uuid(")
                .bind::<Text, _>(id.to_owned())
                .sql(")"),
        )
        .select(sql::<Text>("projects.id::text"))
        .first::<String>(conn)
        .await
        .optional()?
        .is_some())
}

/// Stores a service. The project was found in this transaction.
pub(crate) async fn insert(
    conn: &mut diesel_async::AsyncPgConnection,
    record: &ServiceRecord,
) -> Result<ServiceItem, diesel::result::Error> {
    let row: Row = diesel::insert_into(services::table)
        .values((
            services::tenant_id.eq(current_tenant_id()),
            services::project_id.eq(sql::<diesel::sql_types::Uuid>("CAST(")
                .bind::<Text, _>(&record.project_id)
                .sql(" AS uuid)")),
            services::name.eq(&record.name),
            services::description.eq(&record.description),
            services::purl.eq(&record.purl),
            services::tags.eq(sql::<Text>("CAST(")
                .bind::<Text, _>(json(&record.tags))
                .sql(" AS jsonb)")),
            services::version_format.eq(record.version_rule.as_ref().map(VersionRule::format)),
            services::version_pattern.eq(record.version_rule.as_ref().and_then(VersionRule::text)),
            services::created_at.eq(ts!(record.at)),
            services::created_by_kind.eq(record.actor.kind.as_str()),
            services::created_by_id.eq(&record.actor.id),
            services::created_by_name.eq(&record.actor.display_name),
        ))
        .returning(columns!())
        .get_result(conn)
        .await?;
    Ok(item_from(row))
}

enum Outcome<T> {
    Done(T),
    NoProject,
    Stale,
}

impl ServiceRepository for PgServiceRepository {
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ServiceRecord,
    ) -> Fut<'a, Result<ServiceItem, ServiceError>> {
        Box::pin(async move {
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    if !project_visible(conn, &record.project_id).await? {
                        return Ok(Outcome::NoProject);
                    }
                    Ok(Outcome::Done(insert(conn, &record).await?))
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            match outcome {
                Outcome::Done(item) => Ok(item),
                _ => Err(ServiceError::NotFound),
            }
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<ServiceItem>, ServiceError>> {
        Box::pin(async move {
            let id = id.to_owned();
            let row: Option<Row> = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    services::table
                        .filter(
                            sql::<Bool>("services.id = as_uuid(")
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

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a ServiceQuery,
    ) -> Fut<'a, Result<Vec<ServiceItem>, ServiceError>> {
        Box::pin(async move {
            let (query, project_id) = (query.clone(), project_id.to_owned());
            let rows: Option<Vec<Row>> = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    if !project_visible(conn, &project_id).await? {
                        return Ok(None);
                    }
                    let mut select = services::table
                        .select(columns!())
                        .filter(
                            sql::<Bool>("services.project_id = as_uuid(")
                                .bind::<Text, _>(project_id)
                                .sql(")"),
                        )
                        .filter(services::archived.eq(false))
                        .into_boxed();
                    if let Some(q) = &query.q {
                        let escaped = q
                            .replace('\\', "\\\\")
                            .replace('%', "\\%")
                            .replace('_', "\\_");
                        select = select.filter(
                            sql::<Bool>("services.name ILIKE '%' || ")
                                .bind::<Text, _>(escaped)
                                .sql(" || '%' ESCAPE '\\'"),
                        );
                    }
                    if let Some(name) = &query.name {
                        select = select.filter(services::name.eq(name.clone()));
                    }
                    for TagFilter { key, value } in query.filters() {
                        select = match value {
                            None => select.filter(
                                sql::<Bool>("jsonb_exists(services.tags, ")
                                    .bind::<Text, _>(key)
                                    .sql(")"),
                            ),
                            Some(value) => select.filter(
                                sql::<Bool>("services.tags @> CAST(")
                                    .bind::<Text, _>(json(&BTreeMap::from([(key, value)])))
                                    .sql(" AS jsonb)"),
                            ),
                        };
                    }
                    let (column, timestamp) = match query.sort {
                        SortField::Name => ("services.name", false),
                        SortField::CreatedAt => ("services.created_at", true),
                    };
                    let (cmp, direction) = if query.descending {
                        ("<", "DESC")
                    } else {
                        (">", "ASC")
                    };
                    if let Some((key, id)) = &query.after {
                        let head = format!("({column}, services.id) {cmp} (");
                        // The key is bound as text and converted in SQL, so both
                        // sorts build the same expression type.
                        let (start, end) = if timestamp {
                            (
                                "TIMESTAMPTZ 'epoch' + CAST(",
                                " AS bigint) * INTERVAL '1 microsecond'",
                            )
                        } else {
                            ("CAST(", " AS text)")
                        };
                        select = select.filter(
                            sql::<Bool>(&format!("{head}{start}"))
                                .bind::<Text, _>(key.clone())
                                .sql(end)
                                .sql(", CAST(")
                                .bind::<Text, _>(id.clone())
                                .sql(" AS uuid))"),
                        );
                    }
                    let rows = select
                        .order(sql::<Text>(&format!(
                            "{column} {direction}, services.id {direction}"
                        )))
                        .limit(i64::from(query.limit) + 1)
                        .load(conn)
                        .await?;
                    Ok(Some(rows))
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            rows.map(|rows| rows.into_iter().map(item_from).collect())
                .ok_or(ServiceError::NotFound)
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: ServiceChange,
    ) -> Fut<'a, Result<ServiceItem, ServiceError>> {
        Box::pin(async move {
            let Some(expected) = etag_time(expected_etag) else {
                return Err(ServiceError::PreconditionFailed);
            };
            let id = id.to_owned();
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let tags = change.patch.tags.as_ref().map(json);
                    let changes = Changes {
                        description: change.patch.description,
                        purl: change.patch.purl,
                        archived: change.patch.archived,
                        version_format: change
                            .version_rule
                            .as_ref()
                            .map(|r| r.as_ref().map(VersionRule::format)),
                        version_pattern: change
                            .version_rule
                            .as_ref()
                            .map(|r| r.as_ref().and_then(VersionRule::text).map(str::to_owned)),
                    };
                    // The ETag is compared in the UPDATE itself, so two writers
                    // holding the same ETag cannot both succeed.
                    let row: Option<Row> = diesel::update(
                        services::table
                            .filter(
                                sql::<Bool>("services.id = as_uuid(")
                                    .bind::<Text, _>(&id)
                                    .sql(")"),
                            )
                            .filter(
                                sql::<Bool>(
                                    "coalesce(services.updated_at, services.created_at) = ",
                                )
                                .bind::<BigInt, _>(micros(expected))
                                .sql(" * INTERVAL '1 microsecond' + TIMESTAMPTZ 'epoch'"),
                            ),
                    )
                    .set((
                        &changes,
                        services::tags.eq(sql::<Text>("COALESCE(CAST(")
                            .bind::<Nullable<Text>, _>(tags)
                            .sql(" AS jsonb), services.tags)")),
                        services::updated_at.eq(ts_opt!(change.at)),
                    ))
                    .returning(columns!())
                    .get_result(conn)
                    .await
                    .optional()?;
                    if let Some(row) = row {
                        return Ok(Outcome::Done(item_from(row)));
                    }
                    // No row changed: the service is missing, or its ETag moved.
                    let exists: Option<String> = services::table
                        .filter(
                            sql::<Bool>("services.id = as_uuid(")
                                .bind::<Text, _>(&id)
                                .sql(")"),
                        )
                        .select(sql::<Text>("services.id::text"))
                        .first(conn)
                        .await
                        .optional()?;
                    Ok(if exists.is_some() {
                        Outcome::Stale
                    } else {
                        Outcome::NoProject
                    })
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            match outcome {
                Outcome::Done(item) => Ok(item),
                Outcome::Stale => Err(ServiceError::PreconditionFailed),
                Outcome::NoProject => Err(ServiceError::NotFound),
            }
        })
    }
}
