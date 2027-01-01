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
    dependencies::{DependencyQuery, DependencyRepository},
    dependency_graph::DependencyGraphs,
    dependents::{DependentQuery, Dependents},
    ports::FixedClock,
    schedule::{Schedule, ScheduleQuery},
    stage_events::{StageEventRepository, StageEvents},
    staging_board::{BoardQuery, StagingBoard},
    tenants::{NewTenant, TenantRepository},
    trains::TrainRepository,
    versions::VersionRepository,
};
use tracersaurus_domain::{Role, TenantName, parse_rfc3339};
use tracersaurus_infrastructure::{
    PgDependencyRepository, PgDependentRepository, PgGraphRepository, PgScheduleRepository,
    PgStageEventRepository, PgStageRepository, PgStagingBoardRepository, PgTenantRepository,
    PgTrainRepository, PgVersionRepository, TracingAuditLog,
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

#[derive(QueryableByName)]
struct Edge {
    #[diesel(sql_type = Text)]
    version: String,
    #[diesel(sql_type = Text)]
    parent: String,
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

/// The SQL that fills one tenant: `services_per_project` services in each of
/// 20 projects, `packages` packages, and the dependencies, stages, events,
/// SBOM revisions and package edges that go with them.
fn generate(t: &str, services_per_project: u32, packages: u32) -> Vec<String> {
    let actor = "'user', 'u', 'U'";
    vec![
        format!(
            "INSERT INTO projects (tenant_id, name, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', 'project-' || g, {actor} FROM generate_series(1, 20) g"
        ),
        format!(
            "INSERT INTO services (tenant_id, project_id, name, purl, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'svc-' || g, 'pkg:npm/' || p.name || '/svc-' || g, {actor} \
             FROM projects p, generate_series(1, {services_per_project}) g WHERE p.tenant_id = '{t}'"
        ),
        format!(
            "INSERT INTO service_versions (tenant_id, project_id, service_id, version, sort_parseable, sort_key, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', s.project_id, s.id, '1.' || v, true, '1.' || lpad(v::text, 4, '0'), {actor} \
             FROM services s, generate_series(1, 5) v WHERE s.tenant_id = '{t}'"
        ),
        format!(
            "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
             SELECT '{t}', 'pkg:npm/pkg-' || g || '@1.0.0', 'pkg:npm/pkg-' || g || '@1.0.0', false, 'npm', 'pkg-' || g, '1.0.0' \
             FROM generate_series(1, {packages}) g"
        ),
        // Thirty packages per version, and the first package in every third one.
        format!(
            "WITH sv AS (SELECT id, row_number() OVER (ORDER BY id) AS rn FROM service_versions WHERE tenant_id = '{t}'), \
                  pk AS (SELECT id, row_number() OVER (ORDER BY key) AS pn FROM packages WHERE tenant_id = '{t}'), \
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
            "WITH s AS (SELECT id, row_number() OVER (ORDER BY id) - 1 AS n FROM services WHERE tenant_id = '{t}'), \
                  v AS (SELECT sv.id, sv.version, s.n FROM service_versions sv JOIN s ON s.id = sv.service_id WHERE sv.tenant_id = '{t}') \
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
             SELECT '{t}', p.id, 'stage-' || g, g, g = 4, {actor} FROM projects p, generate_series(1, 4) g WHERE p.tenant_id = '{t}'"
        ),
        format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, planned_date, \
               source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
             SELECT '{t}', sv.project_id, sv.id, st.id, 'planned', \
               date '2027-01-01' + ((abs(hashtext(sv.id::text || st.id::text)) % 365))::int, \
               'manual', now(), {actor} \
             FROM service_versions sv JOIN stages st ON st.project_id = sv.project_id WHERE sv.tenant_id = '{t}'"
        ),
        format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, actual_at, \
               source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
             SELECT '{t}', sv.project_id, sv.id, st.id, 'released', timestamptz '2027-01-01 12:00+00', \
               'manual', now(), {actor} \
             FROM service_versions sv JOIN stages st ON st.project_id = sv.project_id AND st.position = 1 \
             WHERE sv.tenant_id = '{t}' AND sv.version IN ('1.2', '1.4')"
        ),
        // One current, parsed SBOM revision per version, and edges between the
        // packages of its list: the SBOM-sourced part of the graph.
        format!(
            "INSERT INTO sbom_files (tenant_id, content, media_type) \
             VALUES ('{t}', convert_to('{{}}', 'UTF8'), 'application/vnd.cyclonedx+json')"
        ),
        format!(
            "INSERT INTO sboms (tenant_id, service_version_id, file_sha256, format, status, current, \
               uploaded_by_kind, uploaded_by_id, uploaded_by_name) \
             SELECT '{t}', sv.id, sha256(convert_to('{{}}', 'UTF8')), 'cyclonedx', 'parsed', true, {actor} \
             FROM service_versions sv WHERE sv.tenant_id = '{t}'"
        ),
        // Every version has two edges; every fifth one has its first package depend on package 1,
        // so the transitive lookup of package 1 walks edges as well as direct links.
        format!(
            "WITH sv AS (SELECT s.id AS sv_id, b.id AS sbom_id, row_number() OVER (ORDER BY s.id) AS rn \
                         FROM service_versions s JOIN sboms b ON b.service_version_id = s.id WHERE s.tenant_id = '{t}'), \
                  pk AS (SELECT id, row_number() OVER (ORDER BY key) AS pn FROM packages WHERE tenant_id = '{t}'), \
                  pairs AS ( \
                    SELECT rn, ((rn + 37) % {packages}) + 1 AS parent, ((rn * 7) % {packages}) + 1 AS child FROM sv \
                    UNION SELECT rn, ((rn + 74) % {packages}) + 1, ((rn * 11) % {packages}) + 1 FROM sv \
                    UNION SELECT rn, ((rn + 37) % {packages}) + 1, 1 FROM sv WHERE rn % 5 = 0) \
             INSERT INTO package_edges (tenant_id, service_version_id, sbom_id, parent_package_id, child_package_id) \
             SELECT DISTINCT '{t}'::uuid, sv.sv_id, sv.sbom_id, parent.id, child.id FROM pairs \
             JOIN sv ON sv.rn = pairs.rn JOIN pk parent ON parent.pn = pairs.parent \
             JOIN pk child ON child.pn = pairs.child WHERE pairs.parent <> pairs.child"
        ),
        "ANALYZE".to_owned(),
    ]
}

fn query_of(transitive: bool) -> DependentQuery {
    DependentQuery {
        transitive,
        project_id: None,
        stage_id: None,
        include_archived: false,
        limit: 50,
        after: None,
        as_of: None,
    }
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
    let mut owner = db.owner().await?;
    let started = Instant::now();
    for statement in generate(t, services_per_project, packages) {
        sql_query(statement).execute(&mut owner).await?;
    }
    // Up to the quota of 10,000 services, each with a purl: finding the service
    // of a package must not depend on how many there are (#263).
    let extra = 10_000u32.saturating_sub(20 * services_per_project);
    sql_query(format!(
        "INSERT INTO services (tenant_id, project_id, name, purl, created_by_kind, created_by_id, created_by_name) \
         SELECT '{t}', p.id, 'extra-' || g, 'pkg:npm/extra/' || g, 'user', 'u', 'U' \
         FROM (SELECT id FROM projects WHERE tenant_id = '{t}' ORDER BY name LIMIT 1) p, generate_series(1, {extra}) g"
    ))
    .execute(&mut owner)
    .await?;
    // Three neighbours a quarter of the size, to load the database while the
    // main tenant is measured.
    let mut neighbours = Vec::new();
    for n in 1..=3 {
        let name = TenantName::new(&format!("perf-n{n}"))?;
        let id = PgTenantRepository::new(pool.clone())
            .create(&NewTenant {
                name: name.clone(),
                display_name: None,
            })
            .await
            .map_err(|e| format!("{e:?}"))?
            .id;
        for statement in generate(id.as_str(), 25 * scale, 250 * scale) {
            sql_query(statement).execute(&mut owner).await?;
        }
        let popular: Id = sql_query(format!(
            "SELECT id::text AS id FROM packages WHERE tenant_id = '{id}' AND key = 'pkg:npm/pkg-1@1.0.0'"
        ))
        .get_result(&mut owner)
        .await?;
        neighbours.push((id, name, popular.id));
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

    // Packages that resolve to a service version, listed by the measured version.
    sql_query(format!(
        "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
         SELECT '{t}', s.purl || '@1.1', s.purl || '@1.1', false, 'npm', s.name, '1.1' \
         FROM services s WHERE s.tenant_id = '{t}' AND s.name IN ('svc-1', 'svc-2', 'svc-3') \
         ON CONFLICT DO NOTHING"
    ))
    .execute(&mut owner)
    .await?;
    sql_query(format!(
        "INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, \
           created_by_kind, created_by_id, created_by_name) \
         SELECT '{t}', '{}'::uuid, p.id, 'manual', 'user', 'u', 'U' FROM packages p \
         WHERE p.tenant_id = '{t}' AND p.purl LIKE 'pkg:npm/project-%' ON CONFLICT DO NOTHING",
        leaf.id
    ))
    .execute(&mut owner)
    .await?;
    // A package with packages below it in an SBOM.
    let edge: Edge = sql_query(format!(
        "SELECT service_version_id::text AS version, parent_package_id::text AS parent \
         FROM package_edges WHERE tenant_id = '{t}' ORDER BY service_version_id, parent_package_id LIMIT 1"
    ))
    .get_result(&mut owner)
    .await?;
    // A train with 200 members, one version each of 200 services, in the project
    // that has the extra services. Those have no version yet: give 200 one.
    let large: Id = sql_query(format!(
        "SELECT id::text AS id FROM projects WHERE tenant_id = '{t}' ORDER BY name LIMIT 1"
    ))
    .get_result(&mut owner)
    .await?;
    sql_query(format!(
        "INSERT INTO service_versions (tenant_id, project_id, service_id, version, sort_parseable, sort_key, \
           created_by_kind, created_by_id, created_by_name) \
         SELECT '{t}', s.project_id, s.id, '1.0', true, '1.0', 'user', 'u', 'U' FROM services s \
         WHERE s.project_id = '{}'::uuid AND s.name LIKE 'extra-%' \
         ORDER BY s.name LIMIT 200",
        large.id
    ))
    .execute(&mut owner)
    .await?;
    let train: Id = sql_query(format!(
        "INSERT INTO release_trains (tenant_id, project_id, name, start_date, end_date, \
           created_by_kind, created_by_id, created_by_name) \
         VALUES ('{t}', '{}'::uuid, 'large', date '2027-01-01', date '2027-01-31', 'user', 'u', 'U') \
         RETURNING id::text AS id",
        large.id
    ))
    .get_result(&mut owner)
    .await?;
    let joined = sql_query(format!(
        "INSERT INTO train_members (tenant_id, project_id, train_id, service_version_id, service_id, \
           added_by_kind, added_by_id, added_by_name) \
         SELECT '{t}', v.project_id, r.id, v.id, v.service_id, 'user', 'u', 'U' \
         FROM release_trains r \
         JOIN (SELECT DISTINCT ON (service_id) id, service_id, project_id FROM service_versions \
               WHERE tenant_id = '{t}') v ON v.project_id = r.project_id \
         WHERE r.id = '{}'::uuid LIMIT 200",
        train.id
    ))
    .execute(&mut owner)
    .await?
;
    assert_eq!(joined, 200, "members of the large train");
    sql_query("ANALYZE").execute(&mut owner).await?;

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
    let dependents = Arc::new(Dependents::new(
        Arc::new(PgDependentRepository::new(pool.clone())),
        Arc::new(StageEvents::new(
            Arc::new(PgStageEventRepository::new(pool.clone())),
            Arc::new(FixedClock(std::time::SystemTime::UNIX_EPOCH)),
            Arc::new(TracingAuditLog),
        )),
    ));
    let graphs = DependencyGraphs::new(Arc::new(PgGraphRepository::new(pool.clone())));
    let schedule = Schedule::new(
        Arc::new(PgScheduleRepository::new(pool.clone())),
        Arc::new(FixedClock(std::time::SystemTime::UNIX_EPOCH)),
    );
    let board = StagingBoard::new(
        Arc::new(PgStageRepository::new(pool.clone())),
        Arc::new(PgStagingBoardRepository::new(pool.clone())),
    );
    let query = query_of;
    let dependencies = PgDependencyRepository::new(pool.clone());
    let page = |after: Option<String>, parent: Option<String>| DependencyQuery {
        source: None,
        q: None,
        parent_package_id: parent,
        limit: 20,
        after,
    };
    let first = dependencies
        .list(&context.tenant_id, &leaf.id, &page(None, None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let next = first.get(19).map(|item| item.id.clone());
    assert!(next.is_some(), "the measured version has a second page");

    let list = |version: String, query: DependencyQuery| {
        let (dependencies, tenant) = (&dependencies, &context.tenant_id);
        async move {
            p95(|| async {
                dependencies
                    .list(tenant, &version, &query)
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await
        }
    };
    // What `GET /trains/{id}/members` reads for 200 members (#265).
    let trains = PgTrainRepository::new(pool.clone());
    let versions = PgVersionRepository::new(pool.clone());
    let histories = PgStageEventRepository::new(pool.clone());
    let members = p95(|| async {
        let tenant = &context.tenant_id;
        let ids = trains
            .member_ids(tenant, &train.id)
            .await
            .map_err(|e| format!("{e:?}"))?;
        versions
            .get_many(tenant, &ids)
            .await
            .map_err(|e| format!("{e:?}"))?;
        histories
            .overviews(tenant, &ids)
            .await
            .map(|_| ())
            .map_err(|e| format!("{e:?}").into())
    })
    .await?;
    let listed = [
        ("train members, 200", members),
        (
            "dependency list, first page",
            list(leaf.id.clone(), page(None, None)).await?,
        ),
        (
            "dependency list, next page",
            list(leaf.id.clone(), page(next, None)).await?,
        ),
        (
            "dependency list, children of a package",
            list(edge.version.clone(), page(None, Some(edge.parent.clone()))).await?,
        ),
    ];

    let mut cases: Vec<(&str, Duration, Duration)> = vec![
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
        (
            "staging board, one project, as of a past date",
            Duration::from_secs(1),
            p95(|| async {
                board
                    .get(
                        &context,
                        &project.id,
                        BoardQuery {
                            as_of: parse_rfc3339("2027-02-01T00:00:00Z"),
                            ..BoardQuery::default()
                        },
                    )
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}").into())
            })
            .await?,
        ),
    ];
    // The same transitive lookup while three other tenants keep asking.
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut busy = Vec::new();
    for (id, name, package) in neighbours {
        let dependents = dependents.clone();
        let stop = stop.clone();
        let context = AuthContext {
            tenant_id: id,
            tenant: name,
            ..context.clone()
        };
        busy.push(tokio::spawn(async move {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = dependents
                    .of_package(&context, &package, query_of(true))
                    .await;
            }
        }));
    }
    let shared = p95(|| async {
        dependents
            .of_package(&context, &popular.id, query(true))
            .await
            .map(|_| ())
            .map_err(|e| format!("{e:?}").into())
    })
    .await?;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for task in busy {
        let _ = task.await;
    }
    cases.push((
        "package dependents, transitive, three other tenants busy",
        Duration::from_secs(3),
        shared,
    ));
    for (name, measured) in listed {
        cases.push((name, Duration::from_millis(100), measured));
    }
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
