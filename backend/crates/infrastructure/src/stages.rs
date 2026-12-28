//! Stages in Postgres (task T3.1). Every write first locks the project's row
//! (`FOR UPDATE`) inside the tenant transaction, reads the project's stages,
//! checks the rules with the shared functions of the application crate, and
//! only then writes. Two callers for one project queue up on the lock, so the
//! 20-stage limit and the single release-of-record flag hold under races; the
//! unique indexes of the migration are the last line of defence.

use std::{future::Future, pin::Pin, time::SystemTime};

use diesel::{
    dsl::sql,
    prelude::*,
    sql_types::{BigInt, Bool, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    projects::{Actor, ActorKind},
    stages::{
        StageChange, StageError, StageItem, StageRepository, check_create, check_reorder,
        check_update, in_order,
    },
};
use tracersaurus_domain::TenantId;

use crate::{
    db::{self, DbError, Pool, TenantWork},
    projects::{projects, stages},
    sqltime::{from_micros, ts, ts_opt},
};

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const NAME_TAKEN: &str = "a stage with this name already exists";

type Row = (
    String,
    String,
    String,
    i32,
    bool,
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
            sql::<Text>("stages.id::text"),
            sql::<Text>("stages.project_id::text"),
            stages::name,
            stages::position,
            stages::release_of_record,
            stages::archived,
            sql::<BigInt>("(extract(epoch from stages.created_at) * 1000000)::bigint"),
            stages::created_by_kind,
            stages::created_by_id,
            stages::created_by_name,
            sql::<Nullable<BigInt>>("(extract(epoch from stages.updated_at) * 1000000)::bigint"),
        )
    };
}

fn item(row: Row) -> StageItem {
    let kind = if row.7 == "apiKey" {
        ActorKind::ApiKey
    } else {
        ActorKind::User
    };
    StageItem {
        id: row.0,
        project_id: row.1,
        name: row.2,
        position: row.3,
        release_of_record: row.4,
        archived: row.5,
        created_at: from_micros(row.6),
        created_by: Actor {
            kind,
            id: row.8,
            display_name: row.9,
        },
        updated_at: row.10.map(from_micros),
    }
}

/// What a transaction decided. Rules are checked before any write, so a
/// refusal leaves nothing behind.
enum Outcome<T> {
    Done(T),
    Refused(StageError),
}

fn error(error: DbError) -> StageError {
    match error {
        DbError::Conflict => StageError::Conflict(NAME_TAKEN),
        _ => StageError::Unavailable,
    }
}

/// Locks the project and reads its stages; `None` if it is not visible to the tenant.
async fn lock_and_load(
    conn: &mut AsyncPgConnection,
    project_id: &str,
) -> Result<Option<Vec<StageItem>>, diesel::result::Error> {
    let found: Option<String> = projects::table
        .filter(
            sql::<Bool>("projects.id = as_uuid(")
                .bind::<Text, _>(project_id.to_owned())
                .sql(")"),
        )
        .select(sql::<Text>("projects.id::text"))
        .for_update()
        .first(conn)
        .await
        .optional()?;
    if found.is_none() {
        return Ok(None);
    }
    let rows: Vec<Row> = stages::table
        .filter(
            sql::<Bool>("stages.project_id = as_uuid(")
                .bind::<Text, _>(project_id.to_owned())
                .sql(")"),
        )
        .select(columns!())
        .load(conn)
        .await?;
    Ok(Some(rows.into_iter().map(item).collect()))
}

#[derive(Clone)]
pub struct PgStageRepository {
    pub(crate) pool: Pool,
}

impl PgStageRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }

    async fn run<T, F>(&self, tenant: &TenantId, work: F) -> Result<Outcome<T>, StageError>
    where
        T: Send + 'static,
        F: for<'c> FnOnce(&'c mut AsyncPgConnection) -> crate::db::TenantFuture<'c, Outcome<T>>
            + Send
            + 'static,
    {
        db::with_tenant(&self.pool, tenant, work)
            .await
            .map_err(error)
    }
}

fn settle<T>(outcome: Outcome<T>) -> Result<T, StageError> {
    match outcome {
        Outcome::Done(value) => Ok(value),
        Outcome::Refused(refusal) => Err(refusal),
    }
}

impl StageRepository for PgStageRepository {
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        include_archived: bool,
    ) -> Fut<'a, Result<Vec<StageItem>, StageError>> {
        Box::pin(async move {
            let project = project_id.to_owned();
            let found = self
                .run(tenant, move |conn| {
                    async move {
                        // A read: no lock needed.
                        let exists: Option<String> = projects::table
                            .filter(
                                sql::<Bool>("projects.id = as_uuid(")
                                    .bind::<Text, _>(project.clone())
                                    .sql(")"),
                            )
                            .select(sql::<Text>("projects.id::text"))
                            .first(conn)
                            .await
                            .optional()?;
                        if exists.is_none() {
                            return Ok(Outcome::Refused(StageError::NotFound));
                        }
                        let rows: Vec<Row> = stages::table
                            .filter(
                                sql::<Bool>("stages.project_id = as_uuid(")
                                    .bind::<Text, _>(project)
                                    .sql(")"),
                            )
                            .select(columns!())
                            .load(conn)
                            .await?;
                        Ok(Outcome::Done(
                            rows.into_iter().map(item).collect::<Vec<_>>(),
                        ))
                    }
                    .boxed()
                })
                .await?;
            Ok(in_order(&settle(found)?, include_archived))
        })
    }

    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        name: &'a str,
        actor: Actor,
        at: SystemTime,
    ) -> Fut<'a, Result<StageItem, StageError>> {
        Box::pin(async move {
            let (project, name) = (project_id.to_owned(), name.to_owned());
            let done = self
                .run(tenant, move |conn| {
                    async move {
                        let Some(current) = lock_and_load(conn, &project).await? else {
                            return Ok(Outcome::Refused(StageError::NotFound));
                        };
                        let position = match check_create(&current, &name) {
                            Ok(position) => position,
                            Err(refusal) => return Ok(Outcome::Refused(refusal)),
                        };
                        let row: Row = diesel::insert_into(stages::table)
                            .values((
                                stages::tenant_id.eq(current_tenant_id()),
                                stages::project_id.eq(sql::<diesel::sql_types::Uuid>("CAST(")
                                    .bind::<Text, _>(project)
                                    .sql(" AS uuid)")),
                                stages::name.eq(name),
                                stages::position.eq(position),
                                stages::created_at.eq(ts!(at)),
                                stages::created_by_kind.eq(actor.kind.as_str()),
                                stages::created_by_id.eq(actor.id),
                                stages::created_by_name.eq(actor.display_name),
                            ))
                            .returning(columns!())
                            .get_result(conn)
                            .await?;
                        Ok(Outcome::Done(item(row)))
                    }
                    .boxed()
                })
                .await?;
            settle(done)
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        stage_id: &'a str,
        change: StageChange,
        at: SystemTime,
    ) -> Fut<'a, Result<StageItem, StageError>> {
        Box::pin(async move {
            let (project, stage) = (project_id.to_owned(), stage_id.to_owned());
            let done = self
                .run(tenant, move |conn| {
                    async move {
                        let Some(current) = lock_and_load(conn, &project).await? else {
                            return Ok(Outcome::Refused(StageError::NotFound));
                        };
                        let next = match check_update(&current, &stage, &change) {
                            Ok(next) => next,
                            Err(refusal) => return Ok(Outcome::Refused(refusal)),
                        };
                        if next.release_of_record {
                            // Clear first: the unique index allows one flag per project.
                            diesel::update(
                                stages::table
                                    .filter(
                                        sql::<Bool>("stages.project_id = as_uuid(")
                                            .bind::<Text, _>(project)
                                            .sql(")"),
                                    )
                                    .filter(stages::release_of_record.eq(true))
                                    .filter(
                                        sql::<Bool>("stages.id <> as_uuid(")
                                            .bind::<Text, _>(stage.clone())
                                            .sql(")"),
                                    ),
                            )
                            .set(stages::release_of_record.eq(false))
                            .execute(conn)
                            .await?;
                        }
                        let row: Row = diesel::update(
                            stages::table.filter(
                                sql::<Bool>("stages.id = as_uuid(")
                                    .bind::<Text, _>(stage)
                                    .sql(")"),
                            ),
                        )
                        .set((
                            stages::name.eq(next.name),
                            stages::archived.eq(next.archived),
                            stages::release_of_record.eq(next.release_of_record),
                            stages::updated_at.eq(ts_opt!(at)),
                        ))
                        .returning(columns!())
                        .get_result(conn)
                        .await?;
                        Ok(Outcome::Done(item(row)))
                    }
                    .boxed()
                })
                .await?;
            settle(done)
        })
    }

    fn reorder<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        ids: Vec<String>,
        at: SystemTime,
    ) -> Fut<'a, Result<Vec<StageItem>, StageError>> {
        Box::pin(async move {
            let project = project_id.to_owned();
            let done = self
                .run(tenant, move |conn| {
                    async move {
                        let Some(current) = lock_and_load(conn, &project).await? else {
                            return Ok(Outcome::Refused(StageError::NotFound));
                        };
                        if let Err(refusal) = check_reorder(&current, &ids) {
                            return Ok(Outcome::Refused(refusal));
                        }
                        for (position, id) in ids.iter().enumerate() {
                            diesel::update(
                                stages::table.filter(
                                    sql::<Bool>("stages.id = as_uuid(")
                                        .bind::<Text, _>(id.clone())
                                        .sql(")"),
                                ),
                            )
                            .set((
                                stages::position.eq(i32::try_from(position).unwrap_or(i32::MAX)),
                                stages::updated_at.eq(ts_opt!(at)),
                            ))
                            .execute(conn)
                            .await?;
                        }
                        let rows: Vec<Row> = stages::table
                            .filter(
                                sql::<Bool>("stages.project_id = as_uuid(")
                                    .bind::<Text, _>(project)
                                    .sql(")"),
                            )
                            .select(columns!())
                            .load(conn)
                            .await?;
                        Ok(Outcome::Done(
                            rows.into_iter().map(item).collect::<Vec<_>>(),
                        ))
                    }
                    .boxed()
                })
                .await?;
            Ok(in_order(&settle(done)?, false))
        })
    }
}
