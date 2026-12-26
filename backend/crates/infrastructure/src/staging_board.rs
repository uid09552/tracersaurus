//! The staging board in Postgres (task T4.4). One transaction reads a page of
//! active services, their rules, and the events of their versions in a single
//! join, so the cost does not grow with the number of versions asked for one by
//! one. Row-level security keeps every read inside the tenant.
//!
//! The board at a time (`asOf`) reads `stage_publications`, one index lookup
//! per cell on `stage_publications_cell_idx`, so its cost does not grow with
//! the releases made since.

use std::{collections::BTreeMap, future::Future, pin::Pin};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, BigInt, Bool, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use diesel_async::futures_util::FutureExt;
use tracersaurus_application::{
    stage_rules::{Requirement, RuleInput},
    staging_board::{
        BoardData, BoardError, BoardEvent, BoardQuery, BoardService, BoardVersion,
        StagingBoardRepository,
    },
};
use tracersaurus_domain::{EventFacts, EventKind, TenantId};

use crate::{
    db::{self, Pool},
    sqltime::{from_micros, micros},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(QueryableByName)]
struct ServiceRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
}

#[derive(QueryableByName)]
struct StageRow {
    #[diesel(sql_type = Text)]
    id: String,
}

#[derive(QueryableByName)]
struct RuleRow {
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    stage_id: String,
    #[diesel(sql_type = Text)]
    requirement: String,
}

#[derive(QueryableByName)]
struct EventRow {
    #[diesel(sql_type = Text)]
    version_id: String,
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    version: String,
    #[diesel(sql_type = Text)]
    stage_id: String,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Nullable<Text>)]
    planned_date: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    actual_at: Option<i64>,
    #[diesel(sql_type = BigInt)]
    recorded_at: i64,
    #[diesel(sql_type = Bool)]
    superseded: bool,
}

#[derive(QueryableByName)]
struct Exists {
    #[diesel(sql_type = Bool)]
    found: bool,
}

/// The columns of [`EventRow`], up to the choice of the versions.
macro_rules! events_of_versions {
    () => {
        "SELECT v.id::text AS version_id, v.service_id::text AS service_id, \
                v.version AS version, e.stage_id::text AS stage_id, \
                e.kind AS kind, e.planned_date::text AS planned_date, \
                (extract(epoch from e.actual_at) * 1000000)::bigint AS actual_at, \
                (extract(epoch from e.recorded_at) * 1000000)::bigint AS recorded_at, \
                EXISTS (SELECT 1 FROM stage_events n WHERE n.supersedes = e.id) AS superseded \
         FROM service_versions v JOIN stage_events e ON e.service_version_id = v.id \
         WHERE v.id IN ( "
    };
}

/// Whether a publication `c` covers the time given in microseconds by the
/// bind parameter `$at`.
macro_rules! published_then {
    ($at:literal) => {
        concat!(
            "c.released_at <= TIMESTAMPTZ 'epoch' + ",
            $at,
            " * INTERVAL '1 microsecond' \
             AND (c.rolled_back_at IS NULL OR c.rolled_back_at > TIMESTAMPTZ 'epoch' + ",
            $at,
            " * INTERVAL '1 microsecond')"
        )
    };
}

/// A page of the services at a time: the active ones, and the archived ones
/// that had a published version then (REQ-BOARD-006).
const SERVICES_THEN: &str = concat!(
    "SELECT s.id::text AS id, s.name AS name FROM services s \
     WHERE s.project_id = $1::uuid \
       AND (NOT s.archived OR EXISTS ( \
         SELECT 1 FROM stages st WHERE st.project_id = $1::uuid AND EXISTS ( \
           SELECT 1 FROM stage_publications c \
           WHERE c.service_id = s.id AND c.stage_id = st.id AND ",
    published_then!("$5"),
    "))) \
       AND ($2::text IS NULL OR (s.name, s.id::text) > ($2::text, $3::text)) \
     ORDER BY s.name, s.id LIMIT $4 + 1"
);

/// The archived stages that had a published version at the time.
const STAGES_THEN: &str = concat!(
    "SELECT st.id::text AS id FROM stages st \
     WHERE st.project_id = $1::uuid AND st.archived AND EXISTS ( \
       SELECT 1 FROM services s WHERE s.project_id = $1::uuid AND EXISTS ( \
         SELECT 1 FROM stage_publications c \
         WHERE c.service_id = s.id AND c.stage_id = st.id AND ",
    published_then!("$2"),
    "))"
);

/// The events of the versions shown in the cells of the current board: per cell
/// the newest published release and the next plan.
const EVENTS_NOW: &str = concat!(
    events_of_versions!(),
    "SELECT best.service_version_id \
     FROM unnest($1::text[]::uuid[]) AS s(id) \
     CROSS JOIN (SELECT id FROM stages WHERE project_id = $3::uuid) AS st \
     CROSS JOIN LATERAL ( \
       (SELECT c.service_version_id FROM stage_publications c \
        WHERE c.service_id = s.id AND c.stage_id = st.id \
          AND c.rolled_back_at IS NULL AND ($2 OR NOT c.archived) \
        ORDER BY c.released_at DESC, c.sort_parseable DESC, c.sort_key DESC, \
                 c.service_version_id LIMIT 1) \
       UNION ALL \
       (SELECT c.service_version_id FROM stage_status c \
        WHERE c.service_id = s.id AND c.stage_id = st.id \
          AND c.state = 'planned' AND ($2 OR NOT c.archived) \
        ORDER BY c.planned_date, c.sort_parseable, c.sort_key, \
                 c.service_version_id LIMIT 1) \
     ) AS best) \
     ORDER BY v.id, e.recorded_at, e.id"
);

/// The same at a time: per cell the newest release published then, archived
/// versions included, and no plans.
const EVENTS_THEN: &str = concat!(
    events_of_versions!(),
    "SELECT best.service_version_id \
     FROM unnest($1::text[]::uuid[]) AS s(id) \
     CROSS JOIN (SELECT id FROM stages WHERE project_id = $3::uuid) AS st \
     CROSS JOIN LATERAL ( \
       SELECT c.service_version_id FROM stage_publications c \
       WHERE c.service_id = s.id AND c.stage_id = st.id AND ",
    published_then!("$2"),
    "  ORDER BY c.released_at DESC, c.sort_parseable DESC, c.sort_key DESC, \
                c.service_version_id LIMIT 1 \
     ) AS best) \
     ORDER BY v.id, e.recorded_at, e.id"
);

/// The staging board, kept in Postgres.
#[derive(Clone)]
pub struct PgStagingBoardRepository {
    pool: Pool,
}

impl PgStagingBoardRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

impl StagingBoardRepository for PgStagingBoardRepository {
    fn page<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a BoardQuery,
    ) -> Fut<'a, Result<BoardData, BoardError>> {
        Box::pin(async move {
            let project = project_id.to_owned();
            let (after_name, after_id) = match &query.after {
                Some((name, id)) => (Some(name.clone()), Some(id.clone())),
                None => (None, None),
            };
            let (limit, include_archived) = (i64::from(query.limit), query.include_archived);
            let as_of = query.as_of.map(micros);
            let answer = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let found: Exists = sql_query(
                        "SELECT EXISTS (SELECT 1 FROM projects WHERE id = $1::uuid) AS found",
                    )
                    .bind::<Text, _>(project.clone())
                    .get_result(conn)
                    .await?;
                    if !found.found {
                        return Ok(None);
                    }
                    let services: Vec<ServiceRow> = match as_of {
                        None => {
                            sql_query(
                                "SELECT s.id::text AS id, s.name AS name FROM services s \
                                 WHERE s.project_id = $1::uuid AND NOT s.archived \
                                   AND ($2::text IS NULL OR (s.name, s.id::text) > ($2::text, $3::text)) \
                                 ORDER BY s.name, s.id LIMIT $4 + 1",
                            )
                            .bind::<Text, _>(project.clone())
                            .bind::<Nullable<Text>, _>(after_name)
                            .bind::<Nullable<Text>, _>(after_id)
                            .bind::<BigInt, _>(limit)
                            .load(conn)
                            .await?
                        }
                        Some(at) => {
                            sql_query(SERVICES_THEN)
                                .bind::<Text, _>(project.clone())
                                .bind::<Nullable<Text>, _>(after_name)
                                .bind::<Nullable<Text>, _>(after_id)
                                .bind::<BigInt, _>(limit)
                                .bind::<BigInt, _>(at)
                                .load(conn)
                                .await?
                        }
                    };
                    let page: Vec<String> = services
                        .iter()
                        .take(usize::try_from(limit).unwrap_or(usize::MAX))
                        .map(|s| s.id.clone())
                        .collect();
                    let rules: Vec<RuleRow> = sql_query(
                        "SELECT r.service_id::text AS service_id, r.stage_id::text AS stage_id, \
                                r.requirement AS requirement \
                         FROM stage_rules r WHERE r.service_id = ANY($1::text[]::uuid[])",
                    )
                    .bind::<Array<Text>, _>(page.clone())
                    .load(conn)
                    .await?;
                    let (events, past_stages) = match as_of {
                        None => {
                            let events: Vec<EventRow> = sql_query(EVENTS_NOW)
                                .bind::<Array<Text>, _>(page)
                                .bind::<Bool, _>(include_archived)
                                .bind::<Text, _>(project)
                                .load(conn)
                                .await?;
                            (events, Vec::new())
                        }
                        Some(at) => {
                            let events: Vec<EventRow> = sql_query(EVENTS_THEN)
                                .bind::<Array<Text>, _>(page)
                                .bind::<BigInt, _>(at)
                                .bind::<Text, _>(project.clone())
                                .load(conn)
                                .await?;
                            let stages: Vec<StageRow> = sql_query(STAGES_THEN)
                                .bind::<Text, _>(project)
                                .bind::<BigInt, _>(at)
                                .load(conn)
                                .await?;
                            (events, stages)
                        }
                    };
                    Ok(Some((services, rules, events, past_stages)))
                }
                .boxed()
            })
            .await
            .map_err(|_| BoardError::Unavailable)?;
            let (services, rules, events, past_stages) = answer.ok_or(BoardError::NotFound)?;
            Ok(BoardData {
                past_stages: past_stages.into_iter().map(|s| s.id).collect(),
                ..assemble(services, rules, events)
            })
        })
    }
}

fn assemble(services: Vec<ServiceRow>, rules: Vec<RuleRow>, events: Vec<EventRow>) -> BoardData {
    let services = services
        .into_iter()
        .map(|s| BoardService {
            rules: rules
                .iter()
                .filter(|r| r.service_id == s.id)
                .map(|r| RuleInput {
                    stage_id: r.stage_id.clone(),
                    requirement: if r.requirement == "mandatory" {
                        Requirement::Mandatory
                    } else {
                        Requirement::Optional
                    },
                })
                .collect(),
            id: s.id,
            name: s.name,
        })
        .collect();
    // Rows come ordered by version, so equal IDs sit together; the map keeps that order.
    let mut versions: BTreeMap<String, BoardVersion> = BTreeMap::new();
    for row in events {
        let version = versions
            .entry(row.version_id.clone())
            .or_insert_with(|| BoardVersion {
                id: row.version_id.clone(),
                service_id: row.service_id.clone(),
                version: row.version.clone(),
                events: Vec::new(),
            });
        version.events.push(BoardEvent {
            stage_id: row.stage_id,
            facts: EventFacts {
                kind: EventKind::parse(&row.kind).unwrap_or(EventKind::Planned),
                planned_date: row.planned_date,
                actual_at: row.actual_at.map(from_micros),
                recorded_at: from_micros(row.recorded_at),
                superseded: row.superseded,
            },
        });
    }
    BoardData {
        services,
        versions: versions.into_values().collect(),
        past_stages: Vec::new(),
    }
}
