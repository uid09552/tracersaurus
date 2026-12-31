//! Release trains, members and milestones in Postgres (tasks T4.9, T4.10, T5.4).
//! Tenant-scoped with row-level security (migration `release_trains`); every
//! call goes through [`db::with_tenant`]. Writes that depend on the train lock
//! its row (`FOR UPDATE`), so concurrent writers run one after the other, and the
//! constraints (one version per service, same project) back the decisions.

use std::{collections::HashMap, future::Future, pin::Pin, time::SystemTime};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, BigInt, Bool, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    projects::{Actor, ActorKind},
    trains::{
        MemberOutcome, MilestoneItem, MilestoneRecord, StageWindowItem, TimelineQuery, TimelineRow,
        TrainChange, TrainError, TrainItem, TrainLookup, TrainQuery, TrainRecord, TrainRepository,
        TrainSort,
    },
};
use tracersaurus_domain::{FieldProblem, TenantId};

use crate::{
    db::{self, DbError, Pool, TenantWork},
    sqltime::{from_micros, micros},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type Done<T> = Result<Result<T, TrainError>, diesel::result::Error>;

const TRAIN: &str = "t.id::text AS id, t.project_id::text AS project_id, t.name AS name, \
    t.description AS description, t.start_date::text AS start_date, t.end_date::text AS end_date, \
    t.archived AS archived, (extract(epoch from t.created_at) * 1000000)::bigint AS created_at, \
    t.created_by_kind AS created_by_kind, t.created_by_id AS created_by_id, \
    t.created_by_name AS created_by_name, \
    (extract(epoch from t.updated_at) * 1000000)::bigint AS updated_at";

const MILESTONE: &str = "m.id::text AS id, m.train_id::text AS train_id, m.name AS name, \
    m.kind AS kind, m.planned_date::text AS planned_date, \
    (extract(epoch from m.reached_at) * 1000000)::bigint AS reached_at, \
    (extract(epoch from m.created_at) * 1000000)::bigint AS created_at, \
    m.created_by_kind AS created_by_kind, m.created_by_id AS created_by_id, \
    m.created_by_name AS created_by_name, \
    (extract(epoch from m.updated_at) * 1000000)::bigint AS updated_at";

#[derive(QueryableByName)]
struct TrainRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Nullable<Text>)]
    description: Option<String>,
    #[diesel(sql_type = Text)]
    start_date: String,
    #[diesel(sql_type = Text)]
    end_date: String,
    #[diesel(sql_type = Bool)]
    archived: bool,
    #[diesel(sql_type = BigInt)]
    created_at: i64,
    #[diesel(sql_type = Text)]
    created_by_kind: String,
    #[diesel(sql_type = Text)]
    created_by_id: String,
    #[diesel(sql_type = Text)]
    created_by_name: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    updated_at: Option<i64>,
}

#[derive(QueryableByName)]
struct MilestoneRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    train_id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Text)]
    planned_date: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    reached_at: Option<i64>,
    #[diesel(sql_type = BigInt)]
    created_at: i64,
    #[diesel(sql_type = Text)]
    created_by_kind: String,
    #[diesel(sql_type = Text)]
    created_by_id: String,
    #[diesel(sql_type = Text)]
    created_by_name: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    updated_at: Option<i64>,
}

fn actor(kind: &str, id: String, display_name: String) -> Actor {
    Actor {
        kind: if kind == "apiKey" {
            ActorKind::ApiKey
        } else {
            ActorKind::User
        },
        id,
        display_name,
    }
}

impl TrainRow {
    fn item(self) -> TrainItem {
        TrainItem {
            id: self.id,
            project_id: self.project_id,
            name: self.name,
            description: self.description,
            start_date: self.start_date,
            end_date: self.end_date,
            archived: self.archived,
            created_at: from_micros(self.created_at),
            created_by: actor(
                &self.created_by_kind,
                self.created_by_id,
                self.created_by_name,
            ),
            updated_at: self.updated_at.map(from_micros),
        }
    }
}

impl MilestoneRow {
    fn item(self) -> MilestoneItem {
        MilestoneItem {
            id: self.id,
            train_id: self.train_id,
            name: self.name,
            kind: self.kind,
            planned_date: self.planned_date,
            reached_at: self.reached_at.map(from_micros),
            created_at: from_micros(self.created_at),
            created_by: actor(
                &self.created_by_kind,
                self.created_by_id,
                self.created_by_name,
            ),
            updated_at: self.updated_at.map(from_micros),
        }
    }
}

#[derive(QueryableByName)]
struct Text1 {
    #[diesel(sql_type = Text)]
    v: String,
}

#[derive(QueryableByName)]
struct VersionRow {
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    service_name: String,
}

fn error(error: DbError) -> TrainError {
    match error {
        DbError::Conflict => TrainError::Conflict("the name is taken".to_owned()),
        _ => TrainError::Unavailable,
    }
}

trait OptionalRow<T> {
    fn optional_row(self) -> Result<Option<T>, diesel::result::Error>;
}

impl<T> OptionalRow<T> for Result<T, diesel::result::Error> {
    fn optional_row(self) -> Result<Option<T>, diesel::result::Error> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(diesel::result::Error::NotFound) => Ok(None),
            Err(other) => Err(other),
        }
    }
}

/// Stops the closure with a business answer; the transaction commits with nothing written.
macro_rules! refuse {
    ($e:expr) => {
        return Ok(Err($e))
    };
}

async fn train_by_id(
    conn: &mut AsyncPgConnection,
    id: &str,
    lock: bool,
) -> Result<Option<TrainRow>, diesel::result::Error> {
    sql_query(format!(
        "SELECT {TRAIN} FROM release_trains t WHERE t.id = $1::uuid{}",
        if lock { " FOR UPDATE" } else { "" }
    ))
    .bind::<Text, _>(id.to_owned())
    .get_result(conn)
    .await
    .optional_row()
}

async fn milestones_of(
    conn: &mut AsyncPgConnection,
    train_id: &str,
) -> Result<Vec<MilestoneItem>, diesel::result::Error> {
    let rows: Vec<MilestoneRow> = sql_query(format!(
        "SELECT {MILESTONE} FROM train_milestones m WHERE m.train_id = $1::uuid \
         ORDER BY m.planned_date, m.id"
    ))
    .bind::<Text, _>(train_id.to_owned())
    .load(conn)
    .await?;
    Ok(rows.into_iter().map(MilestoneRow::item).collect())
}

async fn member_ids_of(
    conn: &mut AsyncPgConnection,
    train_id: &str,
) -> Result<Vec<String>, diesel::result::Error> {
    let rows: Vec<Text1> = sql_query(
        "SELECT m.service_version_id::text AS v FROM train_members m \
         JOIN services s ON s.id = m.service_id WHERE m.train_id = $1::uuid \
         ORDER BY s.name, m.service_version_id",
    )
    .bind::<Text, _>(train_id.to_owned())
    .load(conn)
    .await?;
    Ok(rows.into_iter().map(|r| r.v).collect())
}

/// [`milestones_of`] many trains in one read, by train ID.
async fn milestones_of_all(
    conn: &mut AsyncPgConnection,
    train_ids: &[String],
) -> Result<HashMap<String, Vec<MilestoneItem>>, diesel::result::Error> {
    let rows: Vec<MilestoneRow> = sql_query(format!(
        "SELECT {MILESTONE} FROM train_milestones m \
         WHERE m.train_id = ANY($1::text[]::uuid[]) ORDER BY m.planned_date, m.id"
    ))
    .bind::<Array<Text>, _>(train_ids)
    .load(conn)
    .await?;
    let mut found: HashMap<String, Vec<MilestoneItem>> = HashMap::new();
    for item in rows.into_iter().map(MilestoneRow::item) {
        found.entry(item.train_id.clone()).or_default().push(item);
    }
    Ok(found)
}

#[derive(QueryableByName)]
struct WindowRow {
    #[diesel(sql_type = Text)]
    t: String,
    #[diesel(sql_type = Text)]
    stage_id: String,
    #[diesel(sql_type = Text)]
    stage_name: String,
    #[diesel(sql_type = Text)]
    first: String,
    #[diesel(sql_type = Text)]
    last: String,
}

/// The stage windows of these trains (REQ-TRN-011), from the current status of
/// their members (ADR 0024) in one grouped query: no events are read.
async fn windows_of_all(
    conn: &mut AsyncPgConnection,
    train_ids: &[String],
) -> Result<HashMap<String, Vec<StageWindowItem>>, diesel::result::Error> {
    let rows: Vec<WindowRow> = sql_query(
        "SELECT m.train_id::text AS t, s.id::text AS stage_id, s.name AS stage_name, \
           min(d.date)::text AS first, max(d.date)::text AS last \
         FROM train_members m \
         JOIN stage_status c ON c.service_version_id = m.service_version_id \
         JOIN stages s ON s.id = c.stage_id AND NOT s.archived \
         CROSS JOIN LATERAL (SELECT CASE c.state \
           WHEN 'planned' THEN c.planned_date \
           WHEN 'released' THEN (c.actual_at AT TIME ZONE 'UTC')::date END AS date) d \
         WHERE m.train_id = ANY($1::text[]::uuid[]) AND d.date IS NOT NULL \
         GROUP BY m.train_id, s.id, s.name, s.position \
         ORDER BY m.train_id, s.position, s.id",
    )
    .bind::<Array<Text>, _>(train_ids)
    .load(conn)
    .await?;
    let mut found: HashMap<String, Vec<StageWindowItem>> = HashMap::new();
    for row in rows {
        found.entry(row.t).or_default().push(StageWindowItem {
            stage_id: row.stage_id,
            stage_name: row.stage_name,
            from: row.first,
            to: row.last,
        });
    }
    Ok(found)
}

/// Release trains, kept in Postgres.
#[derive(Clone)]
pub struct PgTrainRepository {
    pub(crate) pool: Pool,
}

impl PgTrainRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the tenants migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

impl TrainRepository for PgTrainRepository {
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        name: &'a str,
    ) -> Fut<'a, Result<TrainLookup, TrainError>> {
        Box::pin(async move {
            let (project_id, name) = (project_id.to_owned(), name.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let project: Option<Text1> =
                        sql_query("SELECT id::text AS v FROM projects WHERE id = $1::uuid")
                            .bind::<Text, _>(project_id.clone())
                            .get_result(conn)
                            .await
                            .optional_row()?;
                    if project.is_none() {
                        return Ok(TrainLookup::NoProject);
                    }
                    let row: Option<TrainRow> = sql_query(format!(
                        "SELECT {TRAIN} FROM release_trains t \
                         WHERE t.project_id = $1::uuid AND t.name = $2"
                    ))
                    .bind::<Text, _>(project_id)
                    .bind::<Text, _>(name)
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    Ok(row.map_or(TrainLookup::Missing, |r| {
                        TrainLookup::Found(Box::new(r.item()))
                    }))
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
        record: TrainRecord,
    ) -> Fut<'a, Result<TrainItem, TrainError>> {
        Box::pin(async move {
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let project: Option<Text1> =
                        sql_query("SELECT id::text AS v FROM projects WHERE id = $1::uuid")
                            .bind::<Text, _>(record.project_id.clone())
                            .get_result(conn)
                            .await
                            .optional_row()?;
                    if project.is_none() {
                        refuse!(TrainError::NotFound);
                    }
                    let id: Text1 = sql_query(
                        "INSERT INTO release_trains (tenant_id, project_id, name, description, \
                           start_date, end_date, created_at, created_by_kind, created_by_id, \
                           created_by_name) \
                         VALUES (current_tenant_id(), $1::uuid, $2, $3, $4::date, $5::date, \
                           TIMESTAMPTZ 'epoch' + $6::bigint * INTERVAL '1 microsecond', $7, $8, $9) \
                         RETURNING id::text AS v",
                    )
                    .bind::<Text, _>(record.project_id)
                    .bind::<Text, _>(record.name)
                    .bind::<Nullable<Text>, _>(record.input.description)
                    .bind::<Text, _>(record.input.start_date)
                    .bind::<Text, _>(record.input.end_date)
                    .bind::<BigInt, _>(micros(record.at))
                    .bind::<Text, _>(record.actor.kind.as_str().to_owned())
                    .bind::<Text, _>(record.actor.id)
                    .bind::<Text, _>(record.actor.display_name)
                    .get_result(conn)
                    .await?;
                    let row = train_by_id(conn, &id.v, false).await?;
                    Ok(row.map(TrainRow::item).ok_or(TrainError::Unavailable))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<TrainItem>, TrainError>> {
        Box::pin(async move {
            let id = id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { Ok(train_by_id(conn, &id, false).await?.map(TrainRow::item)) }.boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: TrainChange,
    ) -> Fut<'a, Result<TrainItem, TrainError>> {
        Box::pin(async move {
            let id = id.to_owned();
            let expected: i64 = expected_etag
                .trim_matches('"')
                .parse()
                .map_err(|_| TrainError::PreconditionFailed)?;
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let patch = change.patch;
                    let changed: Option<Text1> = sql_query(
                        "UPDATE release_trains SET \
                           description = COALESCE($3, description), \
                           start_date = COALESCE($4::date, start_date), \
                           end_date = COALESCE($5::date, end_date), \
                           archived = COALESCE($6, archived), \
                           updated_at = TIMESTAMPTZ 'epoch' + $7::bigint * INTERVAL '1 microsecond' \
                         WHERE id = $1::uuid \
                           AND (extract(epoch from COALESCE(updated_at, created_at)) * 1000000)::bigint = $2 \
                         RETURNING id::text AS v",
                    )
                    .bind::<Text, _>(id.clone())
                    .bind::<BigInt, _>(expected)
                    .bind::<Nullable<Text>, _>(patch.description)
                    .bind::<Nullable<Text>, _>(patch.start_date)
                    .bind::<Nullable<Text>, _>(patch.end_date)
                    .bind::<Nullable<Bool>, _>(patch.archived)
                    .bind::<BigInt, _>(micros(change.at))
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    if changed.is_none() {
                        let exists = train_by_id(conn, &id, false).await?.is_some();
                        refuse!(if exists {
                            TrainError::PreconditionFailed
                        } else {
                            TrainError::NotFound
                        });
                    }
                    let row = train_by_id(conn, &id, false).await?;
                    Ok(row.map(TrainRow::item).ok_or(TrainError::NotFound))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a TrainQuery,
    ) -> Fut<'a, Result<Vec<TrainItem>, TrainError>> {
        Box::pin(async move {
            let (project_id, query) = (project_id.to_owned(), query.clone());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let project: Option<Text1> =
                        sql_query("SELECT id::text AS v FROM projects WHERE id = $1::uuid")
                            .bind::<Text, _>(project_id.clone())
                            .get_result(conn)
                            .await
                            .optional_row()?;
                    if project.is_none() {
                        refuse!(TrainError::NotFound);
                    }
                    let key = match query.sort {
                        TrainSort::StartDate => "t.start_date::text",
                        TrainSort::EndDate => "t.end_date::text",
                        TrainSort::Name => "t.name",
                    };
                    let (order, after) = if query.descending {
                        ("DESC", "<")
                    } else {
                        ("ASC", ">")
                    };
                    let (after_key, after_id) = query.after.clone().unzip();
                    let rows: Vec<TrainRow> = sql_query(format!(
                        "SELECT {TRAIN} FROM release_trains t \
                         WHERE t.project_id = $1::uuid \
                           AND ($2 OR NOT t.archived) \
                           AND ($3::text IS NULL OR position(lower($3) in lower(t.name)) > 0) \
                           AND ($4::text IS NULL OR (t.start_date <= $5::date AND t.end_date >= $4::date)) \
                           AND ($6::text IS NULL OR ({key}, t.id::text) {after} ($6, $7)) \
                         ORDER BY {key} {order}, t.id::text {order} LIMIT $8"
                    ))
                    .bind::<Text, _>(project_id)
                    .bind::<Bool, _>(query.include_archived)
                    .bind::<Nullable<Text>, _>(query.q)
                    .bind::<Nullable<Text>, _>(query.from)
                    .bind::<Nullable<Text>, _>(query.to)
                    .bind::<Nullable<Text>, _>(after_key)
                    .bind::<Nullable<Text>, _>(after_id)
                    .bind::<BigInt, _>(i64::from(query.limit) + 1)
                    .load(conn)
                    .await?;
                    Ok(Ok(rows.into_iter().map(TrainRow::item).collect()))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn add_member<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        service_version_id: &'a str,
        actor: Actor,
        at: SystemTime,
    ) -> Fut<'a, Result<MemberOutcome, TrainError>> {
        Box::pin(async move {
            let (train_id, version_id) = (train_id.to_owned(), service_version_id.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let Some(train) = train_by_id(conn, &train_id, true).await? else {
                        refuse!(TrainError::NotFound);
                    };
                    let version: Option<VersionRow> = sql_query(
                        "SELECT v.project_id::text AS project_id, v.service_id::text AS service_id, \
                           s.name AS service_name FROM service_versions v \
                           JOIN services s ON s.id = v.service_id WHERE v.id = $1::uuid",
                    )
                    .bind::<Text, _>(version_id.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    let Some(version) = version else {
                        refuse!(TrainError::NotFound);
                    };
                    let already: Option<Text1> = sql_query(
                        "SELECT service_version_id::text AS v FROM train_members \
                         WHERE train_id = $1::uuid AND service_version_id = $2::uuid",
                    )
                    .bind::<Text, _>(train_id.clone())
                    .bind::<Text, _>(version_id.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    if already.is_some() {
                        return Ok(Ok(MemberOutcome::Already));
                    }
                    if train.archived {
                        refuse!(TrainError::Archived);
                    }
                    if version.project_id != train.project_id {
                        refuse!(TrainError::Invalid(vec![FieldProblem {
                            pointer: "#/path/serviceVersionId".to_owned(),
                            message: "the version belongs to another project".to_owned(),
                        }]));
                    }
                    let taken: Option<Text1> = sql_query(
                        "SELECT v.version AS v FROM train_members m \
                           JOIN service_versions v ON v.id = m.service_version_id \
                         WHERE m.train_id = $1::uuid AND m.service_id = $2::uuid",
                    )
                    .bind::<Text, _>(train_id.clone())
                    .bind::<Text, _>(version.service_id.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    if let Some(other) = taken {
                        refuse!(TrainError::Conflict(format!(
                            "the train holds {} {} already",
                            version.service_name, other.v
                        )));
                    }
                    sql_query(
                        "INSERT INTO train_members (tenant_id, project_id, train_id, service_id, \
                           service_version_id, added_at, added_by_kind, added_by_id, added_by_name) \
                         VALUES (current_tenant_id(), $1::uuid, $2::uuid, $3::uuid, $4::uuid, \
                           TIMESTAMPTZ 'epoch' + $5::bigint * INTERVAL '1 microsecond', $6, $7, $8)",
                    )
                    .bind::<Text, _>(train.project_id)
                    .bind::<Text, _>(train_id)
                    .bind::<Text, _>(version.service_id)
                    .bind::<Text, _>(version_id)
                    .bind::<BigInt, _>(micros(at))
                    .bind::<Text, _>(actor.kind.as_str().to_owned())
                    .bind::<Text, _>(actor.id)
                    .bind::<Text, _>(actor.display_name)
                    .execute(conn)
                    .await?;
                    Done::<MemberOutcome>::Ok(Ok(MemberOutcome::Added))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn remove_member<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<(), TrainError>> {
        Box::pin(async move {
            let (train_id, version_id) = (train_id.to_owned(), service_version_id.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let Some(train) = train_by_id(conn, &train_id, true).await? else {
                        refuse!(TrainError::NotFound);
                    };
                    let member: Option<Text1> = sql_query(
                        "SELECT service_version_id::text AS v FROM train_members \
                         WHERE train_id = $1::uuid AND service_version_id = $2::uuid",
                    )
                    .bind::<Text, _>(train_id.clone())
                    .bind::<Text, _>(version_id.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    if member.is_none() {
                        refuse!(TrainError::NotFound);
                    }
                    if train.archived {
                        refuse!(TrainError::Archived);
                    }
                    sql_query(
                        "DELETE FROM train_members WHERE train_id = $1::uuid \
                         AND service_version_id = $2::uuid",
                    )
                    .bind::<Text, _>(train_id)
                    .bind::<Text, _>(version_id)
                    .execute(conn)
                    .await?;
                    Done::<()>::Ok(Ok(()))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn member_ids<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
    ) -> Fut<'a, Result<Vec<String>, TrainError>> {
        Box::pin(async move {
            let train_id = train_id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    if train_by_id(conn, &train_id, false).await?.is_none() {
                        refuse!(TrainError::NotFound);
                    }
                    Ok(Ok(member_ids_of(conn, &train_id).await?))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn version_trains<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Vec<TrainItem>, TrainError>> {
        Box::pin(async move {
            let version_id = service_version_id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let known: Option<Text1> =
                        sql_query("SELECT id::text AS v FROM service_versions WHERE id = $1::uuid")
                            .bind::<Text, _>(version_id.clone())
                            .get_result(conn)
                            .await
                            .optional_row()?;
                    if known.is_none() {
                        refuse!(TrainError::NotFound);
                    }
                    let rows: Vec<TrainRow> = sql_query(format!(
                        "SELECT {TRAIN} FROM release_trains t \
                           JOIN train_members m ON m.train_id = t.id \
                         WHERE m.service_version_id = $1::uuid \
                         ORDER BY t.start_date, t.id"
                    ))
                    .bind::<Text, _>(version_id)
                    .load(conn)
                    .await?;
                    Ok(Ok(rows.into_iter().map(TrainRow::item).collect()))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn milestones<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
    ) -> Fut<'a, Result<Vec<MilestoneItem>, TrainError>> {
        Box::pin(async move {
            let train_id = train_id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    if train_by_id(conn, &train_id, false).await?.is_none() {
                        refuse!(TrainError::NotFound);
                    }
                    Ok(Ok(milestones_of(conn, &train_id).await?))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn put_milestone<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: MilestoneRecord,
    ) -> Fut<'a, Result<(MilestoneItem, bool), TrainError>> {
        Box::pin(async move {
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let Some(train) = train_by_id(conn, &record.train_id, true).await? else {
                        refuse!(TrainError::NotFound);
                    };
                    if train.archived {
                        refuse!(TrainError::Archived);
                    }
                    let existing: Option<MilestoneRow> = sql_query(format!(
                        "SELECT {MILESTONE} FROM train_milestones m \
                         WHERE m.train_id = $1::uuid AND m.name = $2"
                    ))
                    .bind::<Text, _>(record.train_id.clone())
                    .bind::<Text, _>(record.name.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    let created = existing.is_none();
                    let id = match existing {
                        Some(row) => {
                            if row.kind != record.kind || row.planned_date != record.planned_date {
                                sql_query(
                                    "UPDATE train_milestones SET kind = $2, planned_date = $3::date, \
                                       updated_at = TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond' \
                                     WHERE id = $1::uuid",
                                )
                                .bind::<Text, _>(row.id.clone())
                                .bind::<Text, _>(record.kind)
                                .bind::<Text, _>(record.planned_date)
                                .bind::<BigInt, _>(micros(record.at))
                                .execute(conn)
                                .await?;
                            }
                            row.id
                        }
                        None => {
                            let id: Text1 = sql_query(
                                "INSERT INTO train_milestones (tenant_id, train_id, name, kind, \
                                   planned_date, created_at, created_by_kind, created_by_id, created_by_name) \
                                 VALUES (current_tenant_id(), $1::uuid, $2, $3, $4::date, \
                                   TIMESTAMPTZ 'epoch' + $5::bigint * INTERVAL '1 microsecond', $6, $7, $8) \
                                 RETURNING id::text AS v",
                            )
                            .bind::<Text, _>(record.train_id)
                            .bind::<Text, _>(record.name)
                            .bind::<Text, _>(record.kind)
                            .bind::<Text, _>(record.planned_date)
                            .bind::<BigInt, _>(micros(record.at))
                            .bind::<Text, _>(record.actor.kind.as_str().to_owned())
                            .bind::<Text, _>(record.actor.id)
                            .bind::<Text, _>(record.actor.display_name)
                            .get_result(conn)
                            .await?;
                            id.v
                        }
                    };
                    let row: MilestoneRow = sql_query(format!(
                        "SELECT {MILESTONE} FROM train_milestones m WHERE m.id = $1::uuid"
                    ))
                    .bind::<Text, _>(id)
                    .get_result(conn)
                    .await?;
                    Done::<(MilestoneItem, bool)>::Ok(Ok((row.item(), created)))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn delete_milestone<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        name: &'a str,
    ) -> Fut<'a, Result<(), TrainError>> {
        Box::pin(async move {
            let (train_id, name) = (train_id.to_owned(), name.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let Some(train) = train_by_id(conn, &train_id, true).await? else {
                        refuse!(TrainError::NotFound);
                    };
                    let found: Option<Text1> = sql_query(
                        "SELECT id::text AS v FROM train_milestones \
                         WHERE train_id = $1::uuid AND name = $2",
                    )
                    .bind::<Text, _>(train_id.clone())
                    .bind::<Text, _>(name.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    if found.is_none() {
                        refuse!(TrainError::NotFound);
                    }
                    if train.archived {
                        refuse!(TrainError::Archived);
                    }
                    sql_query(
                        "DELETE FROM train_milestones WHERE train_id = $1::uuid AND name = $2",
                    )
                    .bind::<Text, _>(train_id)
                    .bind::<Text, _>(name)
                    .execute(conn)
                    .await?;
                    Done::<()>::Ok(Ok(()))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn set_reached<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        name: &'a str,
        expected: Option<SystemTime>,
        reached_at: SystemTime,
        at: SystemTime,
    ) -> Fut<'a, Result<MilestoneItem, TrainError>> {
        Box::pin(async move {
            let (train_id, name) = (train_id.to_owned(), name.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let Some(train) = train_by_id(conn, &train_id, true).await? else {
                        refuse!(TrainError::NotFound);
                    };
                    let current: Option<MilestoneRow> = sql_query(format!(
                        "SELECT {MILESTONE} FROM train_milestones m \
                         WHERE m.train_id = $1::uuid AND m.name = $2 FOR UPDATE"
                    ))
                    .bind::<Text, _>(train_id.clone())
                    .bind::<Text, _>(name.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    let Some(current) = current else {
                        refuse!(TrainError::NotFound);
                    };
                    if train.archived {
                        refuse!(TrainError::Archived);
                    }
                    if current.reached_at != expected.map(micros) {
                        refuse!(TrainError::PreconditionFailed);
                    }
                    sql_query(
                        "UPDATE train_milestones SET \
                           reached_at = TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond', \
                           updated_at = TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond' \
                         WHERE id = $1::uuid",
                    )
                    .bind::<Text, _>(current.id.clone())
                    .bind::<BigInt, _>(micros(reached_at))
                    .bind::<BigInt, _>(micros(at))
                    .execute(conn)
                    .await?;
                    let row: MilestoneRow = sql_query(format!(
                        "SELECT {MILESTONE} FROM train_milestones m WHERE m.id = $1::uuid"
                    ))
                    .bind::<Text, _>(current.id)
                    .get_result(conn)
                    .await?;
                    Done::<MilestoneItem>::Ok(Ok(row.item()))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn timeline<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a TimelineQuery,
    ) -> Fut<'a, Result<Vec<TimelineRow>, TrainError>> {
        Box::pin(async move {
            let query = query.clone();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let trains: Vec<TrainRow> = sql_query(format!(
                        "SELECT {TRAIN} FROM release_trains t \
                         WHERE t.start_date <= $2::date AND t.end_date >= $1::date \
                           AND EXISTS (SELECT 1 FROM projects p \
                                 WHERE p.id = t.project_id AND NOT p.archived) \
                           AND ($3 OR NOT t.archived) \
                           AND ($4::text IS NULL OR t.project_id = $4::uuid) \
                           AND ($5::text IS NULL OR t.id = $5::uuid) \
                           AND ($6::text IS NULL OR EXISTS (SELECT 1 FROM train_members m \
                                 WHERE m.train_id = t.id AND m.service_id = $6::uuid)) \
                         ORDER BY t.start_date, t.id LIMIT $7"
                    ))
                    .bind::<Text, _>(query.from)
                    .bind::<Text, _>(query.to)
                    .bind::<Bool, _>(query.include_archived)
                    .bind::<Nullable<Text>, _>(query.project_id)
                    .bind::<Nullable<Text>, _>(query.train_id)
                    .bind::<Nullable<Text>, _>(query.service_id)
                    .bind::<BigInt, _>(i64::from(query.limit) + 1)
                    .load(conn)
                    .await?;
                    let trains: Vec<TrainItem> = trains.into_iter().map(TrainRow::item).collect();
                    let ids: Vec<String> = trains.iter().map(|t| t.id.clone()).collect();
                    let mut milestones = milestones_of_all(conn, &ids).await?;
                    let mut windows = windows_of_all(conn, &ids).await?;
                    let rows = trains
                        .into_iter()
                        .map(|train| TimelineRow {
                            milestones: milestones.remove(&train.id).unwrap_or_default(),
                            windows: windows.remove(&train.id).unwrap_or_default(),
                            train,
                        })
                        .collect();
                    Done::<Vec<TimelineRow>>::Ok(Ok(rows))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }
}
