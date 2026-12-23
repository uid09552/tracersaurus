//! Tenant-scoped sprint schedules in PostgreSQL.

use std::{future::Future, pin::Pin};

use diesel::{
    dsl::sql,
    prelude::*,
    sql_types::{Bool, Date, Nullable, Text, Timestamptz, Uuid},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    projects::Actor,
    sprints::{SprintError, SprintRepository, SprintState},
};
use tracersaurus_domain::{SprintSchedule, SprintSegment, TenantId};

use crate::{
    db::{self, Pool, TenantWork},
    projects::projects,
};

diesel::table! {
    project_sprint_schedules (tenant_id, project_id) {
        tenant_id -> Uuid,
        project_id -> Uuid,
        end_exclusive -> Date,
        revision -> BigInt,
        created_by_kind -> Text,
        created_by_id -> Text,
        created_by_name -> Text,
        updated_at -> Nullable<Timestamptz>,
    }
}

diesel::table! {
    project_sprint_segments (tenant_id, project_id, start_date) {
        tenant_id -> Uuid,
        project_id -> Uuid,
        start_date -> Date,
        start_number -> Integer,
        cycle_weeks -> SmallInt,
    }
}

diesel::define_sql_function! {
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone)]
pub struct PgSprintRepository {
    pool: Pool,
}

impl PgSprintRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn corrupt(message: impl std::fmt::Display) -> diesel::result::Error {
    diesel::result::Error::DeserializationError(Box::new(std::io::Error::other(
        message.to_string(),
    )))
}

async fn load_schedule(
    conn: &mut AsyncPgConnection,
    project: &str,
    archived: bool,
) -> Result<SprintState, diesel::result::Error> {
    let header: Option<(String, i64)> = project_sprint_schedules::table
        .filter(
            sql::<Bool>("project_sprint_schedules.project_id = as_uuid(")
                .bind::<Text, _>(project)
                .sql(")"),
        )
        .select((
            sql::<Text>("project_sprint_schedules.end_exclusive::text"),
            project_sprint_schedules::revision,
        ))
        .first(conn)
        .await
        .optional()?;
    let Some((end, revision)) = header else {
        return Ok(SprintState {
            archived,
            schedule: None,
            revision: None,
        });
    };
    let rows: Vec<(String, i32, i16)> = project_sprint_segments::table
        .filter(
            sql::<Bool>("project_sprint_segments.project_id = as_uuid(")
                .bind::<Text, _>(project)
                .sql(")"),
        )
        .order(project_sprint_segments::start_date)
        .select((
            sql::<Text>("project_sprint_segments.start_date::text"),
            project_sprint_segments::start_number,
            project_sprint_segments::cycle_weeks,
        ))
        .load(conn)
        .await?;
    let segments: Result<Vec<_>, diesel::result::Error> = rows
        .into_iter()
        .map(|(start_date, number, weeks)| {
            Ok(SprintSegment {
                start_date,
                start_number: u32::try_from(number).map_err(corrupt)?,
                cycle_weeks: u32::try_from(weeks).map_err(corrupt)?,
            })
        })
        .collect();
    let schedule = SprintSchedule::from_segments(&end, segments?)
        .map_err(|error| corrupt(format!("{error:?}")))?;
    Ok(SprintState {
        archived,
        schedule: Some(schedule),
        revision: Some(revision),
    })
}

enum Outcome {
    Stored(SprintState),
    Missing,
    Stale,
    Archived,
}

impl SprintRepository for PgSprintRepository {
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
    ) -> Fut<'a, Result<Option<SprintState>, SprintError>> {
        Box::pin(async move {
            let project = project.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let archived: Option<bool> = projects::table
                        .filter(
                            sql::<Bool>("projects.id = as_uuid(")
                                .bind::<Text, _>(&project)
                                .sql(")"),
                        )
                        .for_share()
                        .select(projects::archived)
                        .first(conn)
                        .await
                        .optional()?;
                    match archived {
                        Some(archived) => load_schedule(conn, &project, archived).await.map(Some),
                        None => Ok(None),
                    }
                }
                .boxed()
            })
            .await
            .map_err(|_| SprintError::Unavailable)
        })
    }

    fn replace<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
        expected_revision: Option<i64>,
        schedule: SprintSchedule,
        actor: Actor,
    ) -> Fut<'a, Result<SprintState, SprintError>> {
        Box::pin(async move {
            let project = project.to_owned();
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let archived: Option<bool> = projects::table
                        .filter(
                            sql::<Bool>("projects.id = as_uuid(")
                                .bind::<Text, _>(&project)
                                .sql(")"),
                        )
                        .for_update()
                        .select(projects::archived)
                        .first(conn)
                        .await
                        .optional()?;
                    let Some(archived) = archived else {
                        return Ok(Outcome::Missing);
                    };
                    let current = load_schedule(conn, &project, archived).await?;
                    if current.revision != expected_revision {
                        return Ok(Outcome::Stale);
                    }
                    if archived {
                        return Ok(Outcome::Archived);
                    }
                    if current.revision.is_some() {
                        diesel::update(
                            project_sprint_schedules::table.filter(
                                sql::<Bool>("project_sprint_schedules.project_id = as_uuid(")
                                    .bind::<Text, _>(&project)
                                    .sql(")"),
                            ),
                        )
                        .set((
                            project_sprint_schedules::end_exclusive.eq(sql::<Date>("CAST(")
                                .bind::<Text, _>(schedule.end_exclusive())
                                .sql(" AS date)")),
                            project_sprint_schedules::revision
                                .eq(project_sprint_schedules::revision + 1),
                            project_sprint_schedules::updated_at
                                .eq(sql::<Nullable<Timestamptz>>("now()")),
                        ))
                        .execute(conn)
                        .await?;
                        diesel::delete(
                            project_sprint_segments::table.filter(
                                sql::<Bool>("project_sprint_segments.project_id = as_uuid(")
                                    .bind::<Text, _>(&project)
                                    .sql(")"),
                            ),
                        )
                        .execute(conn)
                        .await?;
                    } else {
                        diesel::insert_into(project_sprint_schedules::table)
                            .values((
                                project_sprint_schedules::tenant_id.eq(current_tenant_id()),
                                project_sprint_schedules::project_id.eq(sql::<Uuid>("CAST(")
                                    .bind::<Text, _>(&project)
                                    .sql(" AS uuid)")),
                                project_sprint_schedules::end_exclusive.eq(sql::<Date>("CAST(")
                                    .bind::<Text, _>(schedule.end_exclusive())
                                    .sql(" AS date)")),
                                project_sprint_schedules::revision.eq(1_i64),
                                project_sprint_schedules::created_by_kind.eq(actor.kind.as_str()),
                                project_sprint_schedules::created_by_id.eq(&actor.id),
                                project_sprint_schedules::created_by_name.eq(&actor.display_name),
                            ))
                            .execute(conn)
                            .await?;
                    }
                    for segment in schedule.segments() {
                        let number = i32::try_from(segment.start_number).map_err(corrupt)?;
                        let weeks = i16::try_from(segment.cycle_weeks).map_err(corrupt)?;
                        diesel::insert_into(project_sprint_segments::table)
                            .values((
                                project_sprint_segments::tenant_id.eq(current_tenant_id()),
                                project_sprint_segments::project_id.eq(sql::<Uuid>("CAST(")
                                    .bind::<Text, _>(&project)
                                    .sql(" AS uuid)")),
                                project_sprint_segments::start_date.eq(sql::<Date>("CAST(")
                                    .bind::<Text, _>(&segment.start_date)
                                    .sql(" AS date)")),
                                project_sprint_segments::start_number.eq(number),
                                project_sprint_segments::cycle_weeks.eq(weeks),
                            ))
                            .execute(conn)
                            .await?;
                    }
                    Ok(Outcome::Stored(load_schedule(conn, &project, false).await?))
                }
                .boxed()
            })
            .await
            .map_err(|_| SprintError::Unavailable)?;
            match outcome {
                Outcome::Stored(state) => Ok(state),
                Outcome::Missing => Err(SprintError::NotFound),
                Outcome::Stale => Err(SprintError::PreconditionFailed),
                Outcome::Archived => Err(SprintError::Conflict),
            }
        })
    }
}
