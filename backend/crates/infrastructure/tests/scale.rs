//! Latency of the everyday reads with very many versions (ADR 0024).
//!
//! `TRACERSAURUS_SCALE_VERSIONS` is the number of versions of each of the 50
//! services: 200 by default, so the normal gate stays fast; 10 000 is the
//! stated scale (500 000 versions, 1.5 million stage events and about 2 million
//! history entries). The limits are the same at both.

mod common;

use std::time::{Duration, Instant};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use tracersaurus_application::{
    history::{ChangeQuery, HistoryRepository},
    projects::SortField,
    services::{ServiceQuery, ServiceRepository},
    stage_events::StageEventRepository,
    staging_board::{BoardQuery, StagingBoardRepository},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionQuery, VersionRepository, VersionSort},
};
use tracersaurus_domain::{TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgHistoryRepository, PgServiceRepository, PgStageEventRepository, PgStagingBoardRepository,
    PgTenantRepository, PgVersionRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const RUNS: usize = 5;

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
        format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, \
               planned_date, actual_at, source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
             SELECT '{t}', v.project_id, v.id, st.id, \
               CASE WHEN st.position = 0 THEN 'released' ELSE 'planned' END, \
               CASE WHEN st.position > 0 THEN (v.created_at + interval '30 days')::date END, \
               CASE WHEN st.position = 0 THEN v.created_at + interval '1 day' END, \
               'ci', v.created_at, {actor} \
             FROM service_versions v JOIN stages st ON st.project_id = v.project_id"
        ),
        "ANALYZE".to_owned(),
    ]
}

#[tokio::test]
async fn reads_stay_fast_with_very_many_versions() -> TestResult {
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
        sql_query(statement).execute(&mut owner).await?;
    }
    println!("generated 50 x {n} versions in {:?}", started.elapsed());

    let project: Id = sql_query("SELECT id::text AS id FROM projects")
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

    db.drop().await?;
    assert!(slow.is_empty(), "too slow:\n{}", slow.join("\n"));
    Ok(())
}
