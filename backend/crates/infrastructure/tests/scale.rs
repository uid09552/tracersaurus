//! Latency of the everyday reads with very many versions (ADR 0024).
//!
//! `TRACERSAURUS_SCALE_VERSIONS` is the number of versions of each of the 50
//! services: 200 by default, so the normal gate stays fast; 10 000 is the
//! stated scale (500 000 versions, 1.5 million stage events and about 2 million
//! history entries). The limits are the same at both.

mod common;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependency_graph::DependencyGraphs,
    dependents::{DependentQuery, Dependents},
    history::{ChangeQuery, HistoryRepository},
    ports::FixedClock,
    projects::SortField,
    release_overview::{ReleaseOverview, ReleaseOverviewError, ReleaseQuery},
    schedule::{Schedule, ScheduleError, ScheduleQuery},
    services::{ServiceQuery, ServiceRepository},
    stage_events::StageEventRepository,
    stage_events::StageEvents,
    staging_board::{BoardQuery, StagingBoardRepository},
    tenants::{NewTenant, TenantRepository},
    trains::{TimelineQuery, Trains},
    versions::{VersionQuery, VersionRepository, VersionSort},
};
use tracersaurus_domain::{Role, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgDependentRepository, PgGraphRepository, PgHistoryRepository, PgReleaseOverviewRepository,
    PgScheduleRepository, PgServiceRepository, PgStageEventRepository, PgStagingBoardRepository,
    PgTenantRepository, PgTrainRepository, PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const RUNS: usize = 5;
const TRAINS: u32 = 200;

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

fn versions_per_service() -> u32 {
    std::env::var("TRACERSAURUS_SCALE_VERSIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|s| *s >= 100)
        .unwrap_or(200)
}

/// The slowest of `RUNS` timed calls, more than the five after which Postgres
/// may switch a prepared statement to a generic plan.
async fn slowest<F, Fut>(mut call: F) -> Result<Duration, Box<dyn std::error::Error>>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(), Box<dyn std::error::Error>>>,
{
    let mut worst = Duration::ZERO;
    for _ in 0..RUNS + 3 {
        let start = Instant::now();
        call().await?;
        worst = worst.max(start.elapsed());
    }
    Ok(worst)
}

/// Every version released on `dev` and planned on `qa` and `prod`.
fn events(t: &str) -> String {
    format!(
        "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, \
           planned_date, actual_at, source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
         SELECT '{t}', v.project_id, v.id, st.id, \
           CASE WHEN st.position = 0 THEN 'released' ELSE 'planned' END, \
           CASE WHEN st.position > 0 THEN (v.created_at + interval '30 days')::date END, \
           CASE WHEN st.position = 0 THEN v.created_at + interval '1 day' END, \
           'ci', v.created_at, 'user', 'u', 'U' \
         FROM service_versions v JOIN stages st ON st.project_id = v.project_id"
    )
}

/// Versions of each service of the project `month`.
const MONTHLY: u32 = 90;

/// One tenant, one project, 50 services with `n` versions each. Version `v` is
/// named `1.v.0`, released on `dev` and planned on `qa` and `prod`.
fn generate(t: &str, n: u32) -> Vec<String> {
    let actor = "'user', 'u', 'U'";
    vec![
        format!(
            "INSERT INTO projects (tenant_id, name, created_by_kind, created_by_id, created_by_name) \
             VALUES ('{t}', 'shop', {actor})"
        ),
        format!(
            "INSERT INTO stages (tenant_id, project_id, name, position, release_of_record, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, s.name, s.position, s.name = 'prod', {actor} FROM projects p, \
               (VALUES ('dev', 0), ('qa', 1), ('prod', 2)) AS s(name, position)"
        ),
        format!(
            "INSERT INTO services (tenant_id, project_id, name, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'svc-' || lpad(g::text, 2, '0'), {actor} \
             FROM projects p, generate_series(1, 50) g"
        ),
        format!(
            "INSERT INTO service_versions (tenant_id, project_id, service_id, version, sort_parseable, sort_key, \
               created_at, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', s.project_id, s.id, '1.' || v || '.0', true, lpad(v::text, 8, '0'), \
               timestamptz '2020-01-01' + v * interval '1 hour', {actor} \
             FROM services s, generate_series(1, {n}) v"
        ),
        // The status trigger works row by row and, under the superuser that
        // loads here, without the tenant condition that lets it use an index.
        // Its two tables are filled in one statement each instead.
        "ALTER TABLE stage_events DISABLE TRIGGER stage_status_from_events".to_owned(),
        events(t),
        "ALTER TABLE stage_events ENABLE TRIGGER stage_status_from_events".to_owned(),
        "INSERT INTO stage_status (tenant_id, service_id, service_version_id, stage_id, state, \
           planned_date, actual_at, sort_parseable, sort_key, archived) \
         SELECT v.tenant_id, v.service_id, v.id, e.stage_id, e.kind, e.planned_date, e.actual_at, \
           v.sort_parseable, v.sort_key, v.archived \
         FROM stage_events e JOIN service_versions v ON v.id = e.service_version_id"
            .to_owned(),
        "INSERT INTO stage_publications (tenant_id, service_id, service_version_id, stage_id, \
           released_at, event_id, sort_parseable, sort_key, archived) \
         SELECT v.tenant_id, v.service_id, v.id, e.stage_id, e.actual_at, e.id, \
           v.sort_parseable, v.sort_key, v.archived \
         FROM stage_events e JOIN service_versions v ON v.id = e.service_version_id \
         WHERE e.kind = 'released'"
            .to_owned(),
        // A binary tree of services: service n depends on the same version of
        // service n / 2. Every version depends on package 1 and on two others.
        format!(
            "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
             SELECT '{t}', 'pkg:npm/pkg-' || g || '@1.0.0', 'pkg:npm/pkg-' || g || '@1.0.0', false, 'npm', \
               'pkg-' || g, '1.0.0' FROM generate_series(1, 1000) g"
        ),
        format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', child.id, parent.id, 'manual', {actor} \
             FROM service_versions child JOIN services cs ON cs.id = child.service_id \
             JOIN services ps ON ps.name = 'svc-' || lpad((right(cs.name, 2)::int / 2)::text, 2, '0') \
             JOIN service_versions parent ON parent.service_id = ps.id AND parent.version = child.version"
        ),
        format!(
            "WITH sv AS (SELECT id, row_number() OVER (ORDER BY id) AS rn FROM service_versions), \
                  pk AS (SELECT id, substr(name, 5)::int AS pn FROM packages), \
                  wanted AS (SELECT rn, 1 AS pn FROM sv UNION SELECT rn, 2 + (rn % 999) FROM sv \
                             UNION SELECT rn, 2 + ((rn + 500) % 999) FROM sv) \
             INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', sv.id, pk.id, 'manual', {actor} FROM wanted \
             JOIN sv ON sv.rn = wanted.rn JOIN pk ON pk.pn = wanted.pn"
        ),
        // Trains up to what one timeline answer holds, each with one version of
        // every service and three milestones.
        format!(
            "INSERT INTO release_trains (tenant_id, project_id, name, start_date, end_date, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'train-' || lpad(g::text, 3, '0'), date '2020-01-01' + g, date '2020-01-15' + g, {actor} \
             FROM projects p, generate_series(1, {TRAINS}) g"
        ),
        format!(
            "INSERT INTO train_members (tenant_id, project_id, train_id, service_id, service_version_id, \
               added_by_kind, added_by_id, added_by_name) \
             SELECT '{t}', tr.project_id, tr.id, v.service_id, v.id, {actor} FROM release_trains tr \
             JOIN service_versions v ON v.project_id = tr.project_id \
               AND v.version = '1.' || ((right(tr.name, 3)::int - 1) % {n} + 1) || '.0'"
        ),
        format!(
            "INSERT INTO train_milestones (tenant_id, train_id, name, kind, planned_date, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', tr.id, 'm' || g, 'gate', tr.start_date + g, {actor} \
             FROM release_trains tr, generate_series(1, 3) g"
        ),
        "ANALYZE".to_owned(),
    ]
}

/// What the releases overview reads in addition: purls, and the project
/// `month`, 50 services with [`MONTHLY`] versions each, planned in January 2030,
/// so one month is a full answer under the most releases. Each depends on a
/// version of `shop` by hand, on one through a package and on one of its own
/// project. The version of `hub` is one that every version of `shop` depends on,
/// by hand and, for one service, through a package too, and that itself depends
/// on 150 releases.
fn overview_data(t: &str) -> Vec<String> {
    let actor = "'user', 'u', 'U'";
    vec![
        "UPDATE services SET purl = 'pkg:generic/' || name".to_owned(),
        format!(
            "INSERT INTO projects (tenant_id, name, created_by_kind, created_by_id, created_by_name) \
             VALUES ('{t}', 'month', {actor})"
        ),
        format!(
            "INSERT INTO stages (tenant_id, project_id, name, position, release_of_record, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, s.name, s.position, s.name = 'prod', {actor} FROM projects p, \
               (VALUES ('dev', 0), ('qa', 1), ('prod', 2)) AS s(name, position) WHERE p.name = 'month'"
        ),
        format!(
            "INSERT INTO services (tenant_id, project_id, name, purl, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, n.name, 'pkg:generic/' || n.name, {actor} FROM projects p, \
               (SELECT 'rel-' || lpad(g::text, 2, '0') AS name FROM generate_series(1, 50) g \
                UNION ALL SELECT 'hub') n \
             WHERE p.name = 'month'"
        ),
        format!(
            "INSERT INTO service_versions (tenant_id, project_id, service_id, version, sort_parseable, sort_key, \
               tags, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', s.project_id, s.id, '2.' || v || '.0', true, lpad(v::text, 8, '0'), \
               '{{\"docs\":\"https://wiki.example/r\"}}', {actor} \
             FROM services s, generate_series(1, {MONTHLY}) v \
             WHERE s.name LIKE 'rel-%' OR (s.name = 'hub' AND v = 1)"
        ),
        "ALTER TABLE stage_events DISABLE TRIGGER stage_status_from_events".to_owned(),
        format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, \
               planned_date, actual_at, source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
             SELECT '{t}', v.project_id, v.id, st.id, \
               CASE WHEN st.position = 0 THEN 'released' ELSE 'planned' END, \
               CASE WHEN st.position > 0 THEN date '2030-01-01' + (split_part(v.version, '.', 2)::int % 31) END, \
               CASE WHEN st.position = 0 THEN timestamptz '2029-12-01' END, \
               'ci', timestamptz '2029-11-01', 'user', 'u', 'U' \
             FROM service_versions v JOIN services s ON s.id = v.service_id \
             JOIN stages st ON st.project_id = v.project_id \
             WHERE s.name LIKE 'rel-%' OR s.name = 'hub'"
        ),
        "ALTER TABLE stage_events ENABLE TRIGGER stage_status_from_events".to_owned(),
        // By hand: on the same number of a `shop` service and of the next `rel` one.
        format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', child.id, parent.id, 'manual', {actor} \
             FROM service_versions child JOIN services cs ON cs.id = child.service_id AND cs.name LIKE 'rel-%' \
             JOIN services ps ON ps.name = 'svc-' || right(cs.name, 2) \
               OR ps.name = 'rel-' || lpad((right(cs.name, 2)::int % 50 + 1)::text, 2, '0') \
             JOIN service_versions parent ON parent.service_id = ps.id \
               AND split_part(parent.version, '.', 2) = split_part(child.version, '.', 2)"
        ),
        // Through a package that is a version of a `shop` service.
        format!(
            "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
             SELECT '{t}', s.purl || '@1.' || v || '.0', s.purl || '@1.' || v || '.0', false, 'generic', \
               s.name, '1.' || v || '.0' \
             FROM services s, generate_series(1, {MONTHLY}) v WHERE s.name IN ('svc-10', 'svc-20')"
        ),
        format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', child.id, p.id, 'manual', {actor} \
             FROM service_versions child JOIN services cs ON cs.id = child.service_id AND cs.name LIKE 'rel-%' \
             JOIN packages p ON p.name = CASE WHEN right(cs.name, 2)::int % 2 = 0 THEN 'svc-10' ELSE 'svc-20' END \
               AND p.version = '1.' || split_part(child.version, '.', 2) || '.0'"
        ),
        // The hub.
        format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', v.id, h.id, 'manual', {actor} \
             FROM service_versions v JOIN services s ON s.id = v.service_id AND s.name LIKE 'svc-%' \
             CROSS JOIN (SELECT x.id FROM service_versions x JOIN services s ON s.id = x.service_id \
                         WHERE s.name = 'hub') h"
        ),
        format!(
            "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
             VALUES ('{t}', 'pkg:generic/hub@2.1.0', 'pkg:generic/hub@2.1.0', false, 'generic', 'hub', '2.1.0')"
        ),
        format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', v.id, p.id, 'manual', {actor} \
             FROM service_versions v JOIN services s ON s.id = v.service_id AND s.name = 'svc-30' \
             CROSS JOIN packages p WHERE p.name = 'hub'"
        ),
        format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', h.id, v.id, 'manual', {actor} \
             FROM (SELECT x.id FROM service_versions x JOIN services s ON s.id = x.service_id \
                   WHERE s.name = 'hub') h, \
                  (SELECT x.id FROM service_versions x JOIN services s ON s.id = x.service_id \
                   WHERE s.name LIKE 'rel-%' ORDER BY x.id LIMIT 150) v"
        ),
    ]
}

#[tokio::test]
async fn reads_stay_fast_with_very_many_versions() -> TestResult {
    // A failed query is only logged; without this a failure says just "Unavailable".
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
        .with_test_writer()
        .try_init();
    let n = versions_per_service();
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 4,
        connect_timeout: Duration::from_secs(5),
    })?;
    let tenant = PgTenantRepository::new(pool.clone())
        .create(&NewTenant {
            name: TenantName::new("scale")?,
            display_name: None,
        })
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    let t = tenant.as_str().to_owned();
    let mut owner = db.owner().await?;
    let started = Instant::now();
    owner
        .batch_execute(&format!("SELECT set_config('app.tenant_id', '{t}', false)"))
        .await?;
    for statement in generate(&t, n) {
        let what: String = statement.chars().take(48).collect();
        let start = Instant::now();
        sql_query(statement).execute(&mut owner).await?;
        println!("  {:?} {what}", start.elapsed());
    }
    println!("generated 50 x {n} versions in {:?}", started.elapsed());
    // What the history costs on disk (issue #244).
    let history_size: Id = sql_query(
        "SELECT format('%s entries, %s with indexes, %s bytes each', count(*), \
           pg_size_pretty(pg_total_relation_size('change_log')), \
           pg_total_relation_size('change_log') / greatest(count(*), 1)) AS id FROM change_log",
    )
    .get_result(&mut owner)
    .await?;
    println!("change history: {}", history_size.id);

    let project: Id = sql_query("SELECT id::text AS id FROM projects WHERE name = 'shop'")
        .get_result(&mut owner)
        .await?;
    let service: Id = sql_query("SELECT id::text AS id FROM services WHERE name = 'svc-25'")
        .get_result(&mut owner)
        .await?;
    let middle = n / 2;
    let version: Id = sql_query(format!(
        "SELECT id::text AS id FROM service_versions WHERE service_id = '{}' AND version = '1.{middle}.0'",
        service.id
    ))
    .get_result(&mut owner)
    .await?;

    let versions = PgVersionRepository::new(pool.clone());
    let services_repository = PgServiceRepository::new(pool.clone());
    let events = PgStageEventRepository::new(pool.clone());
    let board = PgStagingBoardRepository::new(pool.clone());
    let history = PgHistoryRepository::new(pool.clone());

    let mut slow = Vec::new();
    let mut check = |name: &str, taken: Duration, limit: u64| {
        println!("{name}: {taken:?} (limit {limit} ms)");
        if taken > Duration::from_millis(limit) {
            slow.push(format!("{name}: {taken:?} > {limit} ms"));
        }
    };

    let id = version.id.clone();
    let taken = slowest(async || {
        versions
            .get(&tenant, &id)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("one version", taken, 100);

    let deep = sort_key(&format!("1.{middle}.0"));
    for (name, sort, after) in [
        ("versions by version", VersionSort::Version, None),
        (
            "versions by version, half way down",
            VersionSort::Version,
            Some((format!("A{}", deep.key), version.id.clone())),
        ),
        ("versions by date", VersionSort::CreatedAt, None),
    ] {
        let query = VersionQuery {
            include_archived: false,
            tags: Vec::new(),
            sort,
            descending: true,
            limit: 50,
            after,
        };
        let taken = slowest(async || {
            let rows = versions
                .list(&tenant, &service.id, &query)
                .await
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(rows.len(), 51, "{name}");
            Ok(())
        })
        .await?;
        check(name, taken, 150);
    }

    let query = ServiceQuery {
        q: None,
        name: None,
        tags: Vec::new(),
        sort: SortField::Name,
        descending: false,
        limit: 50,
        after: None,
    };
    let taken = slowest(async || {
        services_repository
            .list(&tenant, &project.id, &query)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("services with their latest version", taken, 200);

    let taken = slowest(async || {
        events
            .list(&tenant, &version.id, None, None, 50)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("stage events of a version", taken, 100);

    let query = BoardQuery {
        include_archived: false,
        limit: 50,
        after: None,
        as_of: None,
    };
    let taken = slowest(async || {
        board
            .page(&tenant, &project.id, &query)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("staging board of 50 services", taken, 500);

    let all = ChangeQuery {
        limit: 50,
        ..ChangeQuery::default()
    };
    for (name, query, limit) in [
        ("audit log", all.clone(), 150),
        (
            "history of a service",
            ChangeQuery {
                service_id: Some(service.id.clone()),
                ..all.clone()
            },
            150,
        ),
        (
            "history of a version",
            ChangeQuery {
                service_version_id: Some(version.id.clone()),
                ..all.clone()
            },
            150,
        ),
        (
            "audit log searched for a rare word",
            ChangeQuery {
                q: Some(format!("1.{middle}.0")),
                ..all.clone()
            },
            500,
        ),
        (
            "audit log searched for a word that is not there",
            ChangeQuery {
                q: Some("nowhere-to-be-found".to_owned()),
                ..all.clone()
            },
            500,
        ),
        (
            "audit log searched for a frequent word",
            ChangeQuery {
                q: Some("planned".to_owned()),
                ..all.clone()
            },
            500,
        ),
        (
            "history of a service searched",
            ChangeQuery {
                q: Some(format!("1.{middle}.0")),
                service_id: Some(service.id.clone()),
                ..all.clone()
            },
            500,
        ),
        (
            "audit log of one kind",
            ChangeQuery {
                entity: Some("stage".to_owned()),
                ..all.clone()
            },
            150,
        ),
    ] {
        let taken = slowest(async || {
            history
                .list(&tenant, &query)
                .await
                .map_err(|e| format!("{e:?}"))?;
            Ok(())
        })
        .await?;
        check(name, taken, limit);
    }

    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: tenant,
        tenant: TenantName::new("scale")?,
        user_id: "u".to_owned(),
        subject: "s".to_owned(),
        display_name: "U".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    };
    let clock = Arc::new(FixedClock(std::time::SystemTime::UNIX_EPOCH));
    let schedule = Schedule::new(
        Arc::new(PgScheduleRepository::new(pool.clone())),
        clock.clone(),
    );
    let trains = Trains::new(
        Arc::new(PgTrainRepository::new(pool.clone())),
        clock.clone(),
        Arc::new(TracingAuditLog),
    );
    let dependents = Dependents::new(
        Arc::new(PgDependentRepository::new(pool.clone())),
        Arc::new(StageEvents::new(
            Arc::new(PgStageEventRepository::new(pool.clone())),
            clock,
            Arc::new(TracingAuditLog),
        )),
    );
    let graphs = DependencyGraphs::new(Arc::new(PgGraphRepository::new(pool.clone())));

    for (name, query) in [
        (
            "schedule of a service, two months",
            ScheduleQuery {
                service_id: Some(service.id.clone()),
                ..ScheduleQuery::range("2020-01-01", "2020-02-29")
            },
        ),
        (
            "schedule of a project, one day",
            ScheduleQuery {
                project_id: Some(project.id.clone()),
                ..ScheduleQuery::range("2020-01-03", "2020-01-03")
            },
        ),
        (
            "schedule of everything, one month",
            ScheduleQuery::range("2020-02-01", "2020-02-29"),
        ),
    ] {
        let taken = slowest(async || {
            // Too many entries to examine is an answer too, and must come as fast.
            match schedule.get(&context, query.clone()).await {
                Ok(_) | Err(ScheduleError::Invalid(_)) => Ok(()),
                Err(e) => Err(format!("{e:?}").into()),
            }
        })
        .await?;
        check(name, taken, 2000);
    }

    let taken = slowest(async || {
        let timeline = trains
            .timeline(
                &context,
                TimelineQuery {
                    from: "2020-01-01".to_owned(),
                    to: "2020-12-31".to_owned(),
                    project_id: None,
                    train_id: None,
                    service_id: None,
                    include_archived: false,
                    limit: TRAINS,
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(timeline.items.len(), TRAINS as usize);
        Ok(())
    })
    .await?;
    check("timeline of 200 release trains", taken, 2000);

    let taken = slowest(async || {
        trains
            .version_trains(&context, &version.id)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("release trains of a version", taken, 150);

    let popular: Id = sql_query("SELECT id::text AS id FROM packages WHERE name = 'pkg-1'")
        .get_result(&mut owner)
        .await?;
    let root: Id = sql_query(format!(
        "SELECT v.id::text AS id FROM service_versions v JOIN services s ON s.id = v.service_id \
         WHERE s.name = 'svc-01' AND v.version = '1.{middle}.0'"
    ))
    .get_result(&mut owner)
    .await?;
    let reverse = |transitive| DependentQuery {
        transitive,
        project_id: None,
        stage_id: None,
        include_archived: false,
        limit: 50,
        after: None,
        as_of: None,
    };
    for (name, transitive, limit) in [
        ("dependents of a package everything uses", false, 500),
        ("transitive dependents of that package", true, 2000),
    ] {
        let taken = slowest(async || {
            let page = dependents
                .of_package(&context, &popular.id, reverse(transitive))
                .await
                .map_err(|e| format!("{e:?}"))?;
            // Past the most the walk keeps, the answer says that it is cut.
            assert_eq!(page.truncated, n > 200, "{name}");
            Ok(())
        })
        .await?;
        check(name, taken, limit);
    }
    // The stage with the most publications, at a time after all of them (#289).
    let published: Id = sql_query(
        "SELECT stage_id::text AS id FROM stage_publications \
         GROUP BY stage_id ORDER BY count(*) DESC, stage_id LIMIT 1",
    )
    .get_result(&mut owner)
    .await?;
    let past = DependentQuery {
        stage_id: Some(published.id.clone()),
        as_of: Some(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_894_665_600)),
        ..reverse(false)
    };
    let taken = slowest(async || {
        let page = dependents
            .of_package(&context, &popular.id, past.clone())
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert!(!page.items.is_empty());
        Ok(())
    })
    .await?;
    check("dependents of that package on a past date", taken, 1000);
    let taken = slowest(async || {
        dependents
            .of_service_version(&context, &root.id, reverse(true))
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("transitive dependents of a version", taken, 3000);
    let taken = slowest(async || {
        graphs
            .get(&context, &version.id, 5, 5000)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("dependency graph, depth 5", taken, 1000);

    // The releases overview (REQ-REL-001 to 004): full answers, not a 422.
    // Its data is added last, so that the reads above see the data they are for.
    for statement in overview_data(&t).into_iter().chain(["ANALYZE".to_owned()]) {
        sql_query(statement).execute(&mut owner).await?;
    }
    let month_project: Id = sql_query("SELECT id::text AS id FROM projects WHERE name = 'month'")
        .get_result(&mut owner)
        .await?;
    let hub: Id = sql_query(
        "SELECT x.id::text AS id FROM service_versions x JOIN services s ON s.id = x.service_id \
         WHERE s.name = 'hub'",
    )
    .get_result(&mut owner)
    .await?;
    let overview_at = |seconds| {
        ReleaseOverview::new(
            Arc::new(PgReleaseOverviewRepository::new(pool.clone())),
            Arc::new(FixedClock(
                std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
            )),
        )
    };
    // 2030-01-15 and, inside the dates of `shop`, 2020-02-02.
    let (in_2030, in_2020) = (overview_at(1_894_665_600), overview_at(1_580_601_600));
    for (name, overview, query) in [
        (
            "releases of a project, one month",
            &in_2030,
            ReleaseQuery {
                project_id: Some(month_project.id.clone()),
                ..ReleaseQuery::range("2030-01-01", "2030-01-31")
            },
        ),
        (
            "releases of the large project, two days",
            &in_2020,
            ReleaseQuery {
                project_id: Some(project.id.clone()),
                ..ReleaseQuery::range("2020-02-02", "2020-02-03")
            },
        ),
    ] {
        let taken = slowest(async || {
            let page = overview
                .list(&context, query.clone())
                .await
                .map_err(|e| format!("{name}: {e:?}"))?;
            assert_eq!(page.items.len(), 25, "{name}");
            let counts = page.counts;
            assert!(
                counts.open + counts.overdue + counts.released > 2000,
                "{name}: {counts:?}"
            );
            Ok(())
        })
        .await?;
        check(name, taken, 2000);
    }
    // A page that holds the hub.
    let query = ReleaseQuery {
        project_id: Some(month_project.id.clone()),
        q: Some("hub".to_owned()),
        ..ReleaseQuery::range("2030-01-01", "2030-01-31")
    };
    let taken = slowest(async || {
        let page = in_2030
            .list(&context, query.clone())
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].downstream_count, 100);
        Ok(())
    })
    .await?;
    check("releases with a hub on the page", taken, 2000);
    let taken = slowest(async || {
        let detail = in_2030
            .get(&context, &hub.id)
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!((detail.upstream.len(), detail.downstream.len()), (100, 100));
        assert!(detail.release.links_truncated);
        Ok(())
    })
    .await?;
    check("one release that very many depend on", taken, 500);
    let taken = slowest(async || {
        in_2020
            .get(&context, &version.id)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })
    .await?;
    check("one release", taken, 500);
    // A month of the large project holds too many; that answer must be fast too.
    let query = ReleaseQuery {
        project_id: Some(project.id.clone()),
        ..ReleaseQuery::range("2020-02-01", "2020-02-29")
    };
    let taken = slowest(async || match in_2020.list(&context, query.clone()).await {
        Ok(_) | Err(ReleaseOverviewError::Invalid(_)) => Ok(()),
        Err(e) => Err(format!("{e:?}").into()),
    })
    .await?;
    check(
        "releases of the large project, one month (too many)",
        taken,
        2000,
    );

    db.drop().await?;
    assert!(slow.is_empty(), "too slow:\n{}", slow.join("\n"));
    Ok(())
}
