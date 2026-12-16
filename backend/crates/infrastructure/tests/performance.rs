//! Latency of the reverse lookups, the graph, the schedule and the staging board on generated data (task T9.1).
//!
//! `TRACERSAURUS_PERF_SCALE` is the factor on one tenant's stated scale
//! (20 projects with 100 services each): 1 by default, so the normal gate stays
//! fast; the nightly run uses 10. Data is generated in SQL as the table owner.
//! Limits are p95 over 20 calls and are the same at every scale.

mod common;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependency_graph::DependencyGraphs,
    dependents::{DependentQuery, Dependents},
    ports::FixedClock,
    schedule::{Schedule, ScheduleQuery},
    stage_events::StageEvents,
    staging_board::{BoardQuery, StagingBoard},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{Role, TenantName};
use tracersaurus_infrastructure::{
    PgDependentRepository, PgGraphRepository, PgScheduleRepository, PgStageEventRepository,
    PgStageRepository, PgStagingBoardRepository, PgTenantRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const RUNS: usize = 20;

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

fn scale() -> u32 {
    std::env::var("TRACERSAURUS_PERF_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|s| *s >= 1)
        .unwrap_or(1)
}

/// The 95th percentile of `RUNS` timed calls.
async fn p95<F, Fut>(mut call: F) -> Result<Duration, Box<dyn std::error::Error>>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<(), Box<dyn std::error::Error>>>,
{
    let mut times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let start = Instant::now();
        call().await?;
        times.push(start.elapsed());
    }
    times.sort();
    Ok(times[RUNS * 95 / 100 - 1])
}

#[tokio::test]
async fn the_reverse_lookups_and_the_graph_meet_their_latency_limits() -> TestResult {
    let scale = scale();
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenant = PgTenantRepository::new(pool.clone())
        .create(&NewTenant {
            name: TenantName::new("perf")?,
            display_name: None,
        })
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    let t = tenant.as_str();
    let services_per_project = 100 * scale;
    let packages = 1000 * scale;
    let actor = "'user', 'u', 'U'";

    let mut owner = db.owner().await?;
    let started = Instant::now();
    for statement in [
        format!(
            "INSERT INTO projects (tenant_id, name, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', 'project-' || g, {actor} FROM generate_series(1, 20) g"
        ),
        format!(
            "INSERT INTO services (tenant_id, project_id, name, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'svc-' || g, {actor} FROM projects p, generate_series(1, {services_per_project}) g"
        ),
        format!(
            "INSERT INTO service_versions (tenant_id, project_id, service_id, version, sort_parseable, sort_key, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', s.project_id, s.id, '1.' || v, true, '1.' || lpad(v::text, 4, '0'), {actor} \
             FROM services s, generate_series(1, 5) v"
        ),
        format!(
            "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
             SELECT '{t}', 'pkg:npm/pkg-' || g || '@1.0.0', 'pkg:npm/pkg-' || g || '@1.0.0', false, 'npm', 'pkg-' || g, '1.0.0' \
             FROM generate_series(1, {packages}) g"
        ),
        // Thirty packages per version, and the first package in every third one.
        format!(
            "WITH sv AS (SELECT id, row_number() OVER (ORDER BY id) AS rn FROM service_versions), \
                  pk AS (SELECT id, row_number() OVER (ORDER BY key) AS pn FROM packages), \
                  wanted AS ( \
                    SELECT rn, ((rn + k * 37) % {packages}) + 1 AS pn FROM sv, generate_series(1, 30) k \
                    UNION SELECT rn, 1 FROM sv WHERE rn % 3 = 0) \
             INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', sv.id, pk.id, 'manual', {actor} FROM wanted \
             JOIN sv ON sv.rn = wanted.rn JOIN pk ON pk.pn = wanted.pn"
        ),
        // Service number n depends on the same version of service n / 2: a binary tree of services.
        format!(
            "WITH s AS (SELECT id, row_number() OVER (ORDER BY id) - 1 AS n FROM services), \
                  v AS (SELECT sv.id, sv.version, s.n FROM service_versions sv JOIN s ON s.id = sv.service_id) \
             INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', child.id, parent.id, 'manual', {actor} \
             FROM v child JOIN v parent ON parent.n = child.n / 2 AND parent.version = child.version \
             WHERE child.n >= 1"
        ),
        // Four stages per project; every version is planned on each, spread over a year,
        // and released on the first stage when its number is even.
        format!(
            "INSERT INTO stages (tenant_id, project_id, name, position, release_of_record, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'stage-' || g, g, g = 4, {actor} FROM projects p, generate_series(1, 4) g"
        ),
        format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, planned_date, \
               source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
             SELECT '{t}', sv.project_id, sv.id, st.id, 'planned', \
               date '2027-01-01' + ((abs(hashtext(sv.id::text || st.id::text)) % 365))::int, \
               'manual', now(), {actor} \
             FROM service_versions sv JOIN stages st ON st.project_id = sv.project_id"
        ),
        format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, actual_at, \
               source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
             SELECT '{t}', sv.project_id, sv.id, st.id, 'released', timestamptz '2027-01-01 12:00+00', \
               'manual', now(), {actor} \
             FROM service_versions sv JOIN stages st ON st.project_id = sv.project_id AND st.position = 1 \
             WHERE sv.version IN ('1.2', '1.4')"
        ),
        "ANALYZE".to_owned(),
    ] {
        sql_query(statement).execute(&mut owner).await?;
    }
    println!("generated scale {scale} in {:?}", started.elapsed());

    let popular: Id = sql_query(format!(
        "SELECT id::text AS id FROM packages WHERE tenant_id = '{t}' AND key = 'pkg:npm/pkg-1@1.0.0'"
    ))
    .get_result(&mut owner)
    .await?;
    // A version at the root of the service tree has the most dependents.
    let root: Id = sql_query(format!(
        "SELECT sv.id::text AS id FROM service_versions sv JOIN services s ON s.id = sv.service_id \
         WHERE sv.tenant_id = '{t}' AND sv.version = '1.3' ORDER BY s.id LIMIT 1"
    ))
    .get_result(&mut owner)
    .await?;
    // A version with dependencies of both kinds to walk.
    let leaf: Id = sql_query(format!(
        "SELECT d.service_version_id::text AS id FROM dependencies d \
         WHERE d.tenant_id = '{t}' AND d.target_service_version_id IS NOT NULL \
         ORDER BY d.id DESC LIMIT 1"
    ))
    .get_result(&mut owner)
    .await?;

    let project: Id = sql_query(format!(
        "SELECT id::text AS id FROM projects WHERE tenant_id = '{t}' ORDER BY name LIMIT 1"
    ))
    .get_result(&mut owner)
    .await?;
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: tenant,
        tenant: TenantName::new("perf")?,
        user_id: "u".to_owned(),
        subject: "s".to_owned(),
        display_name: "U".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    };
    let dependents = Dependents::new(
        Arc::new(PgDependentRepository::new(pool.clone())),
        Arc::new(StageEvents::new(
            Arc::new(PgStageEventRepository::new(pool.clone())),
            Arc::new(FixedClock(std::time::SystemTime::UNIX_EPOCH)),
            Arc::new(TracingAuditLog),
        )),
    );
    let graphs = DependencyGraphs::new(Arc::new(PgGraphRepository::new(pool.clone())));
    let schedule = Schedule::new(
        Arc::new(PgScheduleRepository::new(pool.clone())),
        Arc::new(FixedClock(std::time::SystemTime::UNIX_EPOCH)),
    );
    let board = StagingBoard::new(
        Arc::new(PgStageRepository::new(pool.clone())),
        Arc::new(PgStagingBoardRepository::new(pool.clone())),
    );
    let query = |transitive: bool| DependentQuery {
        transitive,
        project_id: None,
        stage_id: None,
        include_archived: false,
        limit: 50,
        after: None,
    };

    let cases: [(&str, Duration, Duration); 6] = [
        (
            "package dependents, direct",
            Duration::from_millis(500),
            p95(|| async {
                dependents
                    .of_package(&context, &popular.id, query(false))
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await?,
        ),
        (
            "package dependents, transitive",
            Duration::from_secs(2),
            p95(|| async {
                dependents
                    .of_package(&context, &popular.id, query(true))
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await?,
        ),
        (
            "service version dependents, transitive",
            Duration::from_secs(3),
            p95(|| async {
                dependents
                    .of_service_version(&context, &root.id, query(true))
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await?,
        ),
        (
            "dependency graph, depth 5",
            Duration::from_secs(1),
            p95(|| async {
                graphs
                    .get(&context, &leaf.id, 5, 5000)
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await?,
        ),
        (
            "schedule, one project and month",
            Duration::from_secs(2),
            p95(|| async {
                schedule
                    .get(
                        &context,
                        ScheduleQuery {
                            project_id: Some(project.id.clone()),
                            ..ScheduleQuery::range("2027-03-01", "2027-03-31")
                        },
                    )
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await?,
        ),
        (
            "staging board, one project",
            Duration::from_secs(1),
            p95(|| async {
                board
                    .get(&context, &project.id, BoardQuery::default())
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await?,
        ),
    ];
    let mut missed = Vec::new();
    for (name, limit, measured) in cases {
        println!("scale {scale}: {name}: p95 {measured:?} (limit {limit:?})");
        if measured > limit {
            missed.push(format!("{name}: p95 {measured:?} over {limit:?}"));
        }
    }
    db.drop().await?;
    assert!(
        missed.is_empty(),
        "latency limits missed:\n{}",
        missed.join("\n")
    );
    Ok(())
}
