//! Projects and stages in Postgres (task T2.1). Both tables are tenant-scoped
//! with row-level security (migration `projects_and_stages`); every call goes
//! through [`db::with_tenant`], so another tenant's rows are never visible.

use std::{
    future::Future,
    pin::Pin,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use diesel::{
    dsl::sql,
    prelude::*,
    sql_types::{BigInt, Bool, Nullable, Text, Timestamptz},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::projects::{
    Actor, ActorKind, CreatedProject, Project, ProjectChange, ProjectError, ProjectRecord,
    ProjectRepository, Stage,
};
use tracersaurus_domain::TenantId;

use crate::db::{self, DbError, Pool, TenantWork};

diesel::table! {
    projects (id) {
        id -> Uuid,
        tenant_id -> Uuid,
        name -> Text,
        description -> Nullable<Text>,
        labels -> Array<Text>,
        archived -> Bool,
        created_at -> Timestamptz,
        created_by_kind -> Text,
        created_by_id -> Text,
        created_by_name -> Text,
        updated_at -> Nullable<Timestamptz>,
    }
}

diesel::table! {
    stages (id) {
        id -> Uuid,
        tenant_id -> Uuid,
        project_id -> Uuid,
        name -> Text,
        position -> Int4,
        release_of_record -> Bool,
        archived -> Bool,
        created_at -> Timestamptz,
        created_by_kind -> Text,
        created_by_id -> Text,
        created_by_name -> Text,
        updated_at -> Nullable<Timestamptz>,
    }
}

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a row of `projects` is read as. Ids are text (`id::text`), so no `uuid` crate is needed.
type Row = (
    String,
    String,
    Option<String>,
    Vec<String>,
    bool,
    i64,
    String,
    String,
    String,
    Option<i64>,
);

macro_rules! columns {
    () => {
        (
            sql::<Text>("projects.id::text"),
            projects::name,
            projects::description,
            projects::labels,
            projects::archived,
            sql::<BigInt>("(extract(epoch from projects.created_at) * 1000000)::bigint"),
            projects::created_by_kind,
            projects::created_by_id,
            projects::created_by_name,
            sql::<Nullable<BigInt>>("(extract(epoch from projects.updated_at) * 1000000)::bigint"),
        )
    };
}

fn project_from(row: Row) -> Project {
    let kind = if row.6 == "apiKey" {
        ActorKind::ApiKey
    } else {
        ActorKind::User
    };
    Project {
        id: row.0,
        name: row.1,
        description: row.2,
        labels: row.3,
        archived: row.4,
        created_at: from_micros(row.5),
        created_by: Actor {
            kind,
            id: row.7,
            display_name: row.8,
        },
        updated_at: row.9.map(from_micros),
    }
}

/// The time an ETag stands for, `"<microseconds since the epoch>"`.
fn etag_time(etag: &str) -> Option<SystemTime> {
    let micros: u64 = etag.strip_prefix('"')?.strip_suffix('"')?.parse().ok()?;
    UNIX_EPOCH.checked_add(Duration::from_micros(micros))
}

fn error(error: DbError) -> ProjectError {
    match error {
        DbError::Conflict => ProjectError::Conflict,
        _ => ProjectError::Unavailable,
    }
}

/// Timestamps are written as microseconds since the epoch, which Postgres
/// stores exactly; diesel has no `SystemTime` writer without extra features.
fn from_micros(micros: i64) -> SystemTime {
    match u64::try_from(micros) {
        Ok(m) => UNIX_EPOCH + Duration::from_micros(m),
        Err(_) => UNIX_EPOCH - Duration::from_micros(micros.unsigned_abs()),
    }
}

fn micros(at: SystemTime) -> i64 {
    match at.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_micros()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_micros()).unwrap_or(i64::MAX),
    }
}

macro_rules! ts {
    ($at:expr) => {
        sql::<Timestamptz>("TIMESTAMPTZ 'epoch' + ")
            .bind::<BigInt, _>(micros($at))
            .sql(" * INTERVAL '1 microsecond'")
    };
}

macro_rules! ts_opt {
    ($at:expr) => {
        sql::<Nullable<Timestamptz>>("TIMESTAMPTZ 'epoch' + ")
            .bind::<BigInt, _>(micros($at))
            .sql(" * INTERVAL '1 microsecond'")
    };
}

#[derive(AsChangeset)]
#[diesel(table_name = projects)]
struct Changes {
    name: Option<String>,
    description: Option<String>,
    labels: Option<Vec<String>>,
    archived: Option<bool>,
}

/// Projects and their stages, kept in Postgres.
#[derive(Clone)]
pub struct PgProjectRepository {
    pool: Pool,
}

impl PgProjectRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

impl ProjectRepository for PgProjectRepository {
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ProjectRecord,
    ) -> Fut<'a, Result<CreatedProject, ProjectError>> {
        Box::pin(async move {
            let (project, stages) = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let row: Row = diesel::insert_into(projects::table)
                        .values((
                            projects::tenant_id.eq(current_tenant_id()),
                            projects::name.eq(&record.name),
                            projects::description.eq(&record.description),
                            projects::labels.eq(&record.labels),
                            projects::created_at.eq(ts!(record.at)),
                            projects::created_by_kind.eq(record.actor.kind.as_str()),
                            projects::created_by_id.eq(&record.actor.id),
                            projects::created_by_name.eq(&record.actor.display_name),
                        ))
                        .returning(columns!())
                        .get_result(conn)
                        .await?;
                    let project = project_from(row);
                    let last = record.stages.len().saturating_sub(1);
                    let mut stored = Vec::with_capacity(record.stages.len());
                    for (index, name) in record.stages.iter().enumerate() {
                        let position = i32::try_from(index).unwrap_or(i32::MAX);
                        let id: String = diesel::insert_into(stages::table)
                            .values((
                                stages::tenant_id.eq(current_tenant_id()),
                                stages::project_id.eq(sql::<diesel::sql_types::Uuid>("CAST(")
                                    .bind::<Text, _>(&project.id)
                                    .sql(" AS uuid)")),
                                stages::name.eq(name),
                                stages::position.eq(position),
                                stages::release_of_record.eq(index == last),
                                stages::created_at.eq(ts!(record.at)),
                                stages::created_by_kind.eq(record.actor.kind.as_str()),
                                stages::created_by_id.eq(&record.actor.id),
                                stages::created_by_name.eq(&record.actor.display_name),
                            ))
                            .returning(sql::<Text>("stages.id::text"))
                            .get_result(conn)
                            .await?;
                        stored.push(Stage {
                            id,
                            name: name.clone(),
                            position,
                            release_of_record: index == last,
                        });
                    }
                    Ok((project, stored))
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            Ok(CreatedProject { project, stages })
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<Project>, ProjectError>> {
        Box::pin(async move {
            let id = id.to_owned();
            let row: Option<Row> = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    projects::table
                        .filter(sql::<Bool>("projects.id::text = ").bind::<Text, _>(id))
                        .select(columns!())
                        .first(conn)
                        .await
                        .optional()
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            Ok(row.map(project_from))
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: ProjectChange,
    ) -> Fut<'a, Result<Project, ProjectError>> {
        Box::pin(async move {
            let Some(expected) = etag_time(expected_etag) else {
                return Err(ProjectError::PreconditionFailed);
            };
            let id = id.to_owned();
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let changes = Changes {
                        name: change.patch.name,
                        description: change.patch.description,
                        labels: change.patch.labels,
                        archived: change.patch.archived,
                    };
                    // The ETag is compared in the UPDATE itself, so two writers
                    // holding the same ETag cannot both succeed.
                    let row: Option<Row> = diesel::update(
                        projects::table
                            .filter(sql::<Bool>("projects.id::text = ").bind::<Text, _>(&id))
                            .filter(
                                sql::<Bool>(
                                    "coalesce(projects.updated_at, projects.created_at) = ",
                                )
                                .bind::<BigInt, _>(micros(expected))
                                .sql(" * INTERVAL '1 microsecond' + TIMESTAMPTZ 'epoch'"),
                            ),
                    )
                    .set((&changes, projects::updated_at.eq(ts_opt!(change.at))))
                    .returning(columns!())
                    .get_result(conn)
                    .await
                    .optional()?;
                    if let Some(row) = row {
                        return Ok(Outcome::Updated(project_from(row)));
                    }
                    // No row changed: the project is missing, or its ETag moved.
                    let exists: Option<String> = projects::table
                        .filter(sql::<Bool>("projects.id::text = ").bind::<Text, _>(&id))
                        .select(sql::<Text>("projects.id::text"))
                        .first(conn)
                        .await
                        .optional()?;
                    Ok(if exists.is_some() {
                        Outcome::Stale
                    } else {
                        Outcome::Missing
                    })
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            match outcome {
                Outcome::Updated(project) => Ok(project),
                Outcome::Stale => Err(ProjectError::PreconditionFailed),
                Outcome::Missing => Err(ProjectError::NotFound),
            }
        })
    }
}

enum Outcome {
    Updated(Project),
    Stale,
    Missing,
}
