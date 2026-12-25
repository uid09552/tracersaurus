//! The schedule in Postgres (task T5.1). One transaction finds the (version,
//! stage) pairs that have a live planned date in the range or a live release on
//! a day in it, and returns every event of those pairs, so the use case derives
//! state and lateness with the same rules as everywhere else. Row-level
//! security keeps the read inside the tenant.

use std::{collections::BTreeMap, future::Future, pin::Pin};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Bool, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use diesel_async::futures_util::FutureExt;
use tracersaurus_application::schedule::{
    ScheduleError, SchedulePair, ScheduleRepository, ScheduleScan,
};
use tracersaurus_domain::{EventFacts, EventKind, TenantId};

use crate::{
    db::{self, Pool},
    sqltime::from_micros,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    version_id: String,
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
    #[diesel(sql_type = Text)]
    stage_id: String,
    #[diesel(sql_type = Text)]
    stage_name: String,
    #[diesel(sql_type = Bool)]
    release_of_record: bool,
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

/// The schedule, read from Postgres.
#[derive(Clone)]
pub struct PgScheduleRepository {
    pool: Pool,
}

impl PgScheduleRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

impl ScheduleRepository for PgScheduleRepository {
    fn scan<'a>(
        &'a self,
        tenant: &'a TenantId,
        scan: &'a ScheduleScan,
    ) -> Fut<'a, Result<Vec<SchedulePair>, ScheduleError>> {
        Box::pin(async move {
            let scan = scan.clone();
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    // Only the filters that are set are written into the query, so
                    // that the planner can start from them.
                    let mut filters = String::new();
                    for (set, filter) in [
                        (scan.project_id.is_some(), " AND v.project_id = $4::uuid"),
                        (scan.service_id.is_some(), " AND v.service_id = $5::uuid"),
                        (scan.stage_id.is_some(), " AND st.id = $6::uuid"),
                        (scan.version.is_some(), " AND v.version = $7"),
                    ] {
                        if set {
                            filters.push_str(filter);
                        }
                    }
                    let most = i64::try_from(scan.max_pairs)
                        .unwrap_or(i64::MAX - 1)
                        .saturating_add(1);
                    let rows: Vec<Row> = sql_query(format!(
                        // `hit` is the pairs with a live event in the range, no more of them
                        // than asked for; the join then brings every event of those pairs.
                        // Days are UTC days.
                        "WITH hit AS ( \
                           SELECT DISTINCT e.service_version_id, e.stage_id \
                           FROM stage_events e \
                           JOIN service_versions v ON v.id = e.service_version_id \
                           JOIN services s ON s.id = v.service_id AND NOT s.archived \
                           JOIN projects p ON p.id = v.project_id AND NOT p.archived \
                           JOIN stages st ON st.id = e.stage_id AND NOT st.archived \
                           WHERE NOT EXISTS (SELECT 1 FROM stage_events n WHERE n.supersedes = e.id) \
                             AND ((e.kind = 'planned' AND e.planned_date BETWEEN $1::date AND $2::date) \
                               OR (e.kind = 'released' \
                                   AND e.actual_at >= ($1::date::timestamp AT TIME ZONE 'UTC') \
                                   AND e.actual_at < (($2::date + 1)::timestamp AT TIME ZONE 'UTC'))) \
                             AND ($3 OR NOT v.archived){filters} \
                           LIMIT $8 \
                         ) \
                         SELECT v.id::text AS version_id, s.id::text AS service_id, s.name AS service_name, \
                                p.id::text AS project_id, p.name AS project_name, v.version AS version, \
                                v.archived AS archived, st.id::text AS stage_id, st.name AS stage_name, \
                                st.release_of_record AS release_of_record, e.kind AS kind, \
                                e.planned_date::text AS planned_date, \
                                (extract(epoch from e.actual_at) * 1000000)::bigint AS actual_at, \
                                (extract(epoch from e.recorded_at) * 1000000)::bigint AS recorded_at, \
                                EXISTS (SELECT 1 FROM stage_events n WHERE n.supersedes = e.id) AS superseded \
                         FROM hit \
                         JOIN service_versions v ON v.id = hit.service_version_id \
                         JOIN services s ON s.id = v.service_id \
                         JOIN projects p ON p.id = v.project_id \
                         JOIN stages st ON st.id = hit.stage_id \
                         JOIN stage_events e ON e.service_version_id = hit.service_version_id \
                                            AND e.stage_id = hit.stage_id \
                         ORDER BY v.id, st.id, e.recorded_at, e.id"
                    ))
                    .bind::<Text, _>(scan.from)
                    .bind::<Text, _>(scan.to)
                    .bind::<Bool, _>(scan.include_archived)
                    .bind::<Nullable<Text>, _>(scan.project_id)
                    .bind::<Nullable<Text>, _>(scan.service_id)
                    .bind::<Nullable<Text>, _>(scan.stage_id)
                    .bind::<Nullable<Text>, _>(scan.version)
                    .bind::<BigInt, _>(most)
                    .load(conn)
                    .await?;
                    Ok(rows)
                }
                .boxed()
            })
            .await
            .map_err(|_| ScheduleError::Unavailable)?;
            Ok(assemble(rows))
        })
    }
}

fn assemble(rows: Vec<Row>) -> Vec<SchedulePair> {
    // Rows come ordered by version and stage, so the events of a pair sit together.
    let mut pairs: BTreeMap<(String, String), SchedulePair> = BTreeMap::new();
    for row in rows {
        let pair = pairs
            .entry((row.version_id.clone(), row.stage_id.clone()))
            .or_insert_with(|| SchedulePair {
                service_version_id: row.version_id.clone(),
                service_id: row.service_id.clone(),
                service_name: row.service_name.clone(),
                project_id: row.project_id.clone(),
                project_name: row.project_name.clone(),
                version: row.version.clone(),
                archived: row.archived,
                stage_id: row.stage_id.clone(),
                stage_name: row.stage_name.clone(),
                release_of_record: row.release_of_record,
                events: Vec::new(),
            });
        pair.events.push(EventFacts {
            kind: EventKind::parse(&row.kind).unwrap_or(EventKind::Planned),
            planned_date: row.planned_date,
            actual_at: row.actual_at.map(from_micros),
            recorded_at: from_micros(row.recorded_at),
            superseded: row.superseded,
        });
    }
    pairs.into_values().collect()
}
