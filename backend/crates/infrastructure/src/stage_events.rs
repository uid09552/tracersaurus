//! Stage events in Postgres (task T4.2). Tenant-scoped with row-level security
//! (migration `stage_events`); every call goes through [`db::with_tenant`].
//!
//! `record` locks the version row (`FOR UPDATE`), so two writers for the same
//! version run one after the other: the second sees what the first stored and
//! gets its conflict from the application's decision, not from a race. The
//! tables are append-only: the application role has no UPDATE or DELETE, and
//! "superseded by" is derived from the `supersedes` of the other events.

use std::{collections::HashMap, future::Future, pin::Pin};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, BigInt, Bool, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    projects::{Actor, ActorKind},
    stage_events::{
        Decider, Decision, EventSource, NewRow, Overview, Recorded, Snapshot, StageEventError,
        StageEventItem, StageEventRepository, StageInfo,
    },
    stage_rules::Requirement,
};
use tracersaurus_domain::{EventKind, TenantId};

use crate::{
    db::{self, DbError, Pool, TenantWork},
    sqltime::{from_micros, micros},
    webhooks,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The columns of an event, with `superseded_by` derived.
const EVENT: &str = "e.id::text AS id, e.service_version_id::text AS service_version_id, \
    e.project_id::text AS project_id, e.stage_id::text AS stage_id, e.kind AS kind, \
    e.planned_date::text AS planned_date, \
    (extract(epoch from e.actual_at) * 1000000)::bigint AS actual_at, \
    e.reason AS reason, e.requirement_at_event AS requirement_at_event, \
    e.supersedes::text AS supersedes, \
    (SELECT n.id::text FROM stage_events n WHERE n.supersedes = e.id) AS superseded_by, \
    e.source AS source, \
    (extract(epoch from e.recorded_at) * 1000000)::bigint AS recorded_at, \
    e.recorded_by_kind AS recorded_by_kind, e.recorded_by_id AS recorded_by_id, \
    e.recorded_by_name AS recorded_by_name";

#[derive(QueryableByName)]
struct EventRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_version_id: String,
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    stage_id: String,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Nullable<Text>)]
    planned_date: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    actual_at: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    reason: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    requirement_at_event: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    supersedes: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    superseded_by: Option<String>,
    #[diesel(sql_type = Text)]
    source: String,
    #[diesel(sql_type = BigInt)]
    recorded_at: i64,
    #[diesel(sql_type = Text)]
    recorded_by_kind: String,
    #[diesel(sql_type = Text)]
    recorded_by_id: String,
    #[diesel(sql_type = Text)]
    recorded_by_name: String,
}

pub(crate) fn requirement(text: &str) -> Requirement {
    if text == "mandatory" {
        Requirement::Mandatory
    } else {
        Requirement::Optional
    }
}

fn requirement_text(value: Requirement) -> &'static str {
    match value {
        Requirement::Mandatory => "mandatory",
        Requirement::Optional => "optional",
    }
}

impl EventRow {
    fn item(self) -> StageEventItem {
        StageEventItem {
            id: self.id,
            service_version_id: self.service_version_id,
            project_id: self.project_id,
            stage_id: self.stage_id,
            kind: EventKind::parse(&self.kind).unwrap_or(EventKind::Planned),
            planned_date: self.planned_date,
            actual_at: self.actual_at.map(from_micros),
            reason: self.reason,
            requirement_at_event: self.requirement_at_event.as_deref().map(requirement),
            supersedes: self.supersedes,
            superseded_by: self.superseded_by,
            source: if self.source == "ci" {
                EventSource::Ci
            } else {
                EventSource::Manual
            },
            recorded_at: from_micros(self.recorded_at),
            recorded_by: Actor {
                kind: if self.recorded_by_kind == "apiKey" {
                    ActorKind::ApiKey
                } else {
                    ActorKind::User
                },
                id: self.recorded_by_id,
                display_name: self.recorded_by_name,
            },
        }
    }
}

fn error(error: DbError) -> StageEventError {
    match error {
        // A unique violation after the lock means a rule the decision should have caught.
        DbError::Conflict => StageEventError::Conflict("the history changed; retry".to_owned()),
        _ => StageEventError::Unavailable,
    }
}

#[derive(QueryableByName)]
struct VersionRow {
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Bool)]
    archived: bool,
}

#[derive(QueryableByName)]
struct StageRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Bool)]
    release_of_record: bool,
    #[diesel(sql_type = Text)]
    requirement: String,
}

#[derive(QueryableByName)]
struct ReplayRow {
    #[diesel(sql_type = Text)]
    request: String,
    #[diesel(sql_type = Text)]
    event_id: String,
}

#[derive(QueryableByName)]
struct IdRow {
    #[diesel(sql_type = Text)]
    id: String,
}

/// The active stages of a project, in order, with the requirement for a service.
async fn stages_of(
    conn: &mut AsyncPgConnection,
    project_id: &str,
    service_id: &str,
) -> Result<Vec<StageRow>, diesel::result::Error> {
    sql_query(
        "SELECT s.id::text AS id, s.name AS name, s.release_of_record AS release_of_record, \
         COALESCE((SELECT r.requirement FROM stage_rules r \
                   WHERE r.stage_id = s.id AND r.service_id = $2::uuid), 'optional') AS requirement \
         FROM stages s WHERE s.project_id = $1::uuid AND NOT s.archived \
         ORDER BY s.position, s.id",
    )
    .bind::<Text, _>(project_id.to_owned())
    .bind::<Text, _>(service_id.to_owned())
    .load(conn)
    .await
}

pub(crate) async fn events_of(
    conn: &mut AsyncPgConnection,
    version_id: &str,
) -> Result<Vec<StageEventItem>, diesel::result::Error> {
    let rows: Vec<EventRow> = sql_query(format!(
        "SELECT {EVENT} FROM stage_events e WHERE e.service_version_id = $1::uuid \
         ORDER BY e.recorded_at, e.id"
    ))
    .bind::<Text, _>(version_id.to_owned())
    .load(conn)
    .await?;
    Ok(rows.into_iter().map(EventRow::item).collect())
}

#[derive(QueryableByName)]
struct OwnedVersionRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_id: String,
}

#[derive(QueryableByName)]
struct ServiceStageRow {
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Bool)]
    release_of_record: bool,
    #[diesel(sql_type = Text)]
    requirement: String,
}

/// Three reads, whatever the number of versions and of services (#265).
pub(crate) async fn overviews_of(
    conn: &mut AsyncPgConnection,
    version_ids: &[String],
) -> Result<HashMap<String, Overview>, diesel::result::Error> {
    let versions: Vec<OwnedVersionRow> = sql_query(
        "SELECT id::text AS id, service_id::text AS service_id \
         FROM service_versions WHERE id = ANY($1::text[]::uuid[])",
    )
    .bind::<Array<Text>, _>(version_ids)
    .load(conn)
    .await?;
    let rows: Vec<EventRow> = sql_query(format!(
        "SELECT {EVENT} FROM stage_events e WHERE e.service_version_id = ANY($1::text[]::uuid[]) \
         ORDER BY e.recorded_at, e.id"
    ))
    .bind::<Array<Text>, _>(version_ids)
    .load(conn)
    .await?;
    let mut events: HashMap<String, Vec<StageEventItem>> = HashMap::new();
    for row in rows {
        let item = row.item();
        events
            .entry(item.service_version_id.clone())
            .or_default()
            .push(item);
    }
    let rows: Vec<ServiceStageRow> = sql_query(
        "SELECT v.service_id::text AS service_id, s.id::text AS id, s.name AS name, \
           s.release_of_record AS release_of_record, \
           COALESCE(r.requirement, 'optional') AS requirement \
         FROM (SELECT DISTINCT service_id, project_id FROM service_versions \
               WHERE id = ANY($1::text[]::uuid[])) v \
         JOIN stages s ON s.project_id = v.project_id AND NOT s.archived \
         LEFT JOIN stage_rules r ON r.stage_id = s.id AND r.service_id = v.service_id \
         ORDER BY v.service_id, s.position, s.id",
    )
    .bind::<Array<Text>, _>(version_ids)
    .load(conn)
    .await?;
    let mut stages: HashMap<String, Vec<StageRow>> = HashMap::new();
    for row in rows {
        stages.entry(row.service_id).or_default().push(StageRow {
            id: row.id,
            name: row.name,
            release_of_record: row.release_of_record,
            requirement: row.requirement,
        });
    }
    let stages: HashMap<String, Vec<StageInfo>> = stages
        .into_iter()
        .map(|(service, rows)| (service, stage_infos(rows)))
        .collect();
    Ok(versions
        .into_iter()
        .map(|version| {
            let overview = Overview {
                stages: stages.get(&version.service_id).cloned().unwrap_or_default(),
                events: events.remove(&version.id).unwrap_or_default(),
            };
            (version.id, overview)
        })
        .collect())
}

fn stage_infos(rows: Vec<StageRow>) -> Vec<StageInfo> {
    rows.into_iter()
        .map(|s| StageInfo {
            requirement: requirement(&s.requirement),
            id: s.id,
            name: s.name,
            release_of_record: s.release_of_record,
        })
        .collect()
}

/// Stage events, kept in Postgres.
#[derive(Clone)]
pub struct PgStageEventRepository {
    pub(crate) pool: Pool,
}

impl PgStageEventRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

pub(crate) async fn insert(
    conn: &mut AsyncPgConnection,
    version_id: &str,
    stage_id: &str,
    key: &str,
    row: &NewRow,
) -> Result<StageEventItem, diesel::result::Error> {
    let inserted: IdRow = sql_query(
        "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, \
           planned_date, actual_at, reason, requirement_at_event, supersedes, source, \
           recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
         VALUES (current_tenant_id(), $1::uuid, $2::uuid, $3::uuid, $4, $5::date, \
           CASE WHEN $6::bigint IS NULL THEN NULL \
                ELSE TIMESTAMPTZ 'epoch' + $6::bigint * INTERVAL '1 microsecond' END, \
           $7, $8, $9::uuid, $10, \
           TIMESTAMPTZ 'epoch' + $11::bigint * INTERVAL '1 microsecond', $12, $13, $14) \
         RETURNING id::text AS id",
    )
    .bind::<Text, _>(row.project_id.clone())
    .bind::<Text, _>(version_id.to_owned())
    .bind::<Text, _>(stage_id.to_owned())
    .bind::<Text, _>(row.kind.as_str().to_owned())
    .bind::<Nullable<Text>, _>(row.planned_date.clone())
    .bind::<Nullable<BigInt>, _>(row.actual_at.map(micros))
    .bind::<Nullable<Text>, _>(row.reason.clone())
    .bind::<Nullable<Text>, _>(
        row.requirement_at_event
            .map(|r| requirement_text(r).to_owned()),
    )
    .bind::<Nullable<Text>, _>(row.supersedes.clone())
    .bind::<Text, _>(row.source.as_str().to_owned())
    .bind::<BigInt, _>(micros(row.recorded_at))
    .bind::<Text, _>(row.recorded_by.kind.as_str().to_owned())
    .bind::<Text, _>(row.recorded_by.id.clone())
    .bind::<Text, _>(row.recorded_by.display_name.clone())
    .get_result(conn)
    .await?;
    sql_query(
        "INSERT INTO stage_event_keys (tenant_id, service_version_id, idempotency_key, request, event_id) \
         VALUES (current_tenant_id(), $1::uuid, $2, $3, $4::uuid)",
    )
    .bind::<Text, _>(version_id.to_owned())
    .bind::<Text, _>(key.to_owned())
    .bind::<Text, _>(row.request.clone())
    .bind::<Text, _>(inserted.id.clone())
    .execute(conn)
    .await?;
    // Deliveries are part of the event's transaction (REQ-WHK-004).
    webhooks::store_deliveries(
        conn,
        &row.project_id,
        &inserted.id,
        row.kind,
        row.supersedes.as_deref(),
        row.recorded_at,
    )
    .await?;
    let stored: EventRow = sql_query(format!(
        "SELECT {EVENT} FROM stage_events e WHERE e.id = $1::uuid"
    ))
    .bind::<Text, _>(inserted.id)
    .get_result(conn)
    .await?;
    Ok(stored.item())
}

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the tenants migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

impl StageEventRepository for PgStageEventRepository {
    fn record<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        stage_id: &'a str,
        key: &'a str,
        decide: Decider,
    ) -> Fut<'a, Result<Recorded, StageEventError>> {
        Box::pin(async move {
            let (version_id, stage_id, key) = (
                service_version_id.to_owned(),
                stage_id.to_owned(),
                key.to_owned(),
            );
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let version: Option<VersionRow> = sql_query(
                        "SELECT project_id::text AS project_id, service_id::text AS service_id, \
                         archived FROM service_versions WHERE id = $1::uuid FOR UPDATE",
                    )
                    .bind::<Text, _>(version_id.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    let Some(version) = version else {
                        return Ok(Err(StageEventError::NotFound));
                    };
                    let stages = stages_of(conn, &version.project_id, &version.service_id).await?;
                    let current = stages.iter().find(|s| s.id == stage_id);
                    let all = events_of(conn, &version_id).await?;
                    let replay: Option<ReplayRow> = sql_query(
                        "SELECT request, event_id::text AS event_id FROM stage_event_keys \
                         WHERE service_version_id = $1::uuid AND idempotency_key = $2",
                    )
                    .bind::<Text, _>(version_id.clone())
                    .bind::<Text, _>(key.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    let replay = replay.and_then(|r| {
                        all.iter()
                            .find(|e| e.id == r.event_id)
                            .map(|e| (r.request, e.clone()))
                    });
                    let last_recorded_at = all.iter().map(|e| e.recorded_at).max();
                    let snapshot = Snapshot {
                        last_recorded_at,
                        version_archived: version.archived,
                        project_id: version.project_id.clone(),
                        stage_active: current.is_some(),
                        requirement: current
                            .map_or(Requirement::Optional, |s| requirement(&s.requirement)),
                        skippable: stages
                            .iter()
                            .filter(|s| requirement(&s.requirement) == Requirement::Optional)
                            .map(|s| s.name.clone())
                            .collect(),
                        events: all
                            .iter()
                            .filter(|e| e.stage_id == stage_id)
                            .cloned()
                            .collect(),
                        replay: replay.clone(),
                    };
                    match decide(&snapshot) {
                        Err(refused) => Ok(Err(refused)),
                        Ok(Decision::Replay) => Ok(replay
                            .map(|(_, event)| Recorded {
                                event,
                                replayed: true,
                            })
                            .ok_or(StageEventError::Unavailable)),
                        Ok(Decision::Insert(row)) => {
                            let event = insert(conn, &version_id, &stage_id, &key, &row).await?;
                            Ok(Ok(Recorded {
                                event,
                                replayed: false,
                            }))
                        }
                    }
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
        service_version_id: &'a str,
        stage_id: Option<&'a str>,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<StageEventItem>, StageEventError>> {
        Box::pin(async move {
            let version_id = service_version_id.to_owned();
            let stage_id = stage_id.map(str::to_owned);
            let found: Option<Vec<StageEventItem>> =
                db::with_tenant(&self.pool, tenant, move |conn| {
                    async move {
                        let exists: Option<IdRow> = sql_query(
                            "SELECT id::text AS id FROM service_versions WHERE id = $1::uuid",
                        )
                        .bind::<Text, _>(version_id.clone())
                        .get_result(conn)
                        .await
                        .optional_row()?;
                        if exists.is_none() {
                            return Ok(None);
                        }
                        let (after_key, after_id) = after.unzip();
                        let rows: Vec<EventRow> = sql_query(format!(
                            "SELECT {EVENT} FROM stage_events e \
                             WHERE e.service_version_id = $1::uuid \
                               AND ($2::text IS NULL OR e.stage_id = $2::uuid) \
                               AND ($3::bigint IS NULL OR \
                                    (( extract(epoch from e.recorded_at) * 1000000)::bigint, e.id::text) \
                                      > ($3::bigint, $4::text)) \
                             ORDER BY e.recorded_at, e.id LIMIT $5"
                        ))
                        .bind::<Text, _>(version_id)
                        .bind::<Nullable<Text>, _>(stage_id)
                        .bind::<Nullable<BigInt>, _>(
                            after_key.and_then(|k| k.parse::<i64>().ok()),
                        )
                        .bind::<Nullable<Text>, _>(after_id)
                        .bind::<BigInt, _>(i64::from(limit) + 1)
                        .load(conn)
                        .await?;
                        Ok(Some(rows.into_iter().map(EventRow::item).collect()))
                    }
                    .boxed()
                })
                .await
                .map_err(error)?;
            found.ok_or(StageEventError::NotFound)
        })
    }

    fn overview<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Option<Overview>, StageEventError>> {
        Box::pin(async move {
            let version_id = service_version_id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let version: Option<VersionRow> = sql_query(
                        "SELECT project_id::text AS project_id, service_id::text AS service_id, \
                         archived FROM service_versions WHERE id = $1::uuid",
                    )
                    .bind::<Text, _>(version_id.clone())
                    .get_result(conn)
                    .await
                    .optional_row()?;
                    let Some(version) = version else {
                        return Ok(None);
                    };
                    let stages = stage_infos(
                        stages_of(conn, &version.project_id, &version.service_id).await?,
                    );
                    let events = events_of(conn, &version_id).await?;
                    Ok(Some(Overview { stages, events }))
                }
                .boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn overviews<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<HashMap<String, Overview>, StageEventError>> {
        Box::pin(async move {
            let ids = service_version_ids.to_vec();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { overviews_of(conn, &ids).await }.boxed()
            })
            .await
            .map_err(error)
        })
    }
}

/// `get_result` that turns "no row" into `None`.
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
