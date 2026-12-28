//! Permanent deletion of an archived project against a real Postgres, as the
//! application role (ADR 0022, REQ-PROJ-009): everything of the project goes,
//! nothing else does, and history stays undeletable otherwise.

mod common;

use std::time::Duration;

use diesel::{QueryableByName, sql_query, sql_types::BigInt};
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use tracersaurus_application::{
    projects::{ProjectError, ProjectQuery, ProjectRepository, SortField},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    pool: db::Pool,
    projects: PgProjectRepository,
    acme: TenantId,
    globex: TenantId,
}

const SHOP: &str = "00000000-0000-4000-8000-000000000001";
const OTHER: &str = "00000000-0000-4000-8000-000000000002";

/// Every table that holds something of a project.
const TABLES: [&str; 17] = [
    "projects",
    "stages",
    "services",
    "service_versions",
    "stage_events",
    "stage_event_keys",
    "stage_rules",
    "release_trains",
    "train_members",
    "train_milestones",
    "dependencies",
    "package_edges",
    "sboms",
    "sbom_files",
    "jobs",
    "project_sprint_schedules",
    "project_sprint_segments",
];

const WHO: &str = "'user', 'u-1', 'Release Manager'";

/// One project with a row in every table above.
fn seed(n: u8, project: &str, name: &str, archived: bool) -> String {
    let id = |kind: u8| format!("00000000-0000-4000-8000-0000000{kind:02}0{n:02}");
    let (stage, service, version, event, train, package, sbom) =
        (id(1), id(2), id(3), id(4), id(5), id(6), id(7));
    let child = id(8);
    let actor = "created_by_kind, created_by_id, created_by_name";
    format!(
        "INSERT INTO projects (id, tenant_id, name, archived, created_at, {actor}) VALUES
           ('{project}', current_tenant_id(), '{name}', {archived},
            TIMESTAMPTZ 'epoch' + INTERVAL '1000 microseconds', {WHO});
         INSERT INTO stages (id, tenant_id, project_id, name, position, release_of_record, {actor})
           VALUES ('{stage}', current_tenant_id(), '{project}', 'prod', 0, true, {WHO});
         INSERT INTO services (id, tenant_id, project_id, name, {actor})
           VALUES ('{service}', current_tenant_id(), '{project}', 'orders', {WHO});
         INSERT INTO stage_rules (tenant_id, project_id, service_id, stage_id, requirement)
           VALUES (current_tenant_id(), '{project}', '{service}', '{stage}', 'mandatory');
         INSERT INTO service_versions (id, tenant_id, project_id, service_id, version,
             sort_parseable, sort_key, {actor})
           VALUES ('{version}', current_tenant_id(), '{project}', '{service}', '1.0.0',
             true, '1', {WHO});
         INSERT INTO stage_events (id, tenant_id, project_id, service_version_id, stage_id, kind,
             planned_date, source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name)
           VALUES ('{event}', current_tenant_id(), '{project}', '{version}', '{stage}', 'planned',
             '2027-02-01', 'manual', now(), {WHO});
         INSERT INTO stage_event_keys (tenant_id, service_version_id, idempotency_key, request, event_id)
           VALUES (current_tenant_id(), '{version}', 'key-00000001', 'r', '{event}');
         INSERT INTO release_trains (id, tenant_id, project_id, name, start_date, end_date, {actor})
           VALUES ('{train}', current_tenant_id(), '{project}', 't', '2027-02-01', '2027-02-28', {WHO});
         INSERT INTO train_members (tenant_id, project_id, train_id, service_id, service_version_id,
             added_by_kind, added_by_id, added_by_name)
           VALUES (current_tenant_id(), '{project}', '{train}', '{service}', '{version}', {WHO});
         INSERT INTO train_milestones (tenant_id, train_id, name, planned_date, {actor})
           VALUES (current_tenant_id(), '{train}', 'Freeze', '2027-02-10', {WHO});
         INSERT INTO packages (id, tenant_id, key, purl_missing, type, name)
           VALUES ('{package}', current_tenant_id(), 'pkg-{n}', true, 'library', 'lib'),
             ('{child}', current_tenant_id(), 'child-{n}', true, 'library', 'sub');
         INSERT INTO sbom_files (tenant_id, content, media_type)
           VALUES (current_tenant_id(), convert_to('sbom-{n}', 'UTF8'), 'application/spdx+json');
         INSERT INTO sboms (id, tenant_id, service_version_id, file_sha256, format,
             uploaded_by_kind, uploaded_by_id, uploaded_by_name)
           VALUES ('{sbom}', current_tenant_id(), '{version}',
             sha256(convert_to('sbom-{n}', 'UTF8')), 'spdx', {WHO});
         INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source,
             sbom_id, {actor})
           VALUES (current_tenant_id(), '{version}', '{package}', 'sbom', '{sbom}', {WHO});
         INSERT INTO package_edges (tenant_id, service_version_id, sbom_id, parent_package_id,
             child_package_id)
           VALUES (current_tenant_id(), '{version}', '{sbom}', '{package}', '{child}');
         INSERT INTO jobs (tenant_id, kind, payload)
           VALUES (current_tenant_id(), 'parse_sbom', jsonb_build_object('sbomId', '{sbom}'));
         INSERT INTO project_sprint_schedules (tenant_id, project_id, end_exclusive, revision, {actor})
           VALUES (current_tenant_id(), '{project}', '2027-12-27', 1, {WHO});
         INSERT INTO project_sprint_segments (tenant_id, project_id, start_date, start_number,
             cycle_weeks)
           VALUES (current_tenant_id(), '{project}', '2027-01-04', 1, 2);"
    )
}

async fn run(f: &Fixture, tenant: &TenantId, script: String) -> Result<(), String> {
    db::with_tenant(&f.pool, tenant, move |conn| {
        Box::pin(async move { conn.batch_execute(&script).await })
    })
    .await
    .map_err(|e| format!("{e:?}"))
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

async fn counts(f: &Fixture) -> Result<Vec<i64>, String> {
    let mut all = Vec::new();
    for table in TABLES {
        let count: Count = db::with_tenant(&f.pool, &f.acme, move |conn| {
            Box::pin(async move {
                sql_query(format!("SELECT count(*) AS n FROM {table}"))
                    .get_result(conn)
                    .await
            })
        })
        .await
        .map_err(|e| format!("{table}: {e:?}"))?;
        all.push(count.n);
    }
    Ok(all)
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 4,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenants = PgTenantRepository::new(pool.clone());
    let mut ids = Vec::new();
    for name in ["acme", "globex"] {
        let created = tenants
            .create(&NewTenant {
                name: TenantName::new(name)?,
                display_name: None,
            })
            .await
            .map_err(|e| format!("{e:?}"))?;
        ids.push(created.id);
    }
    let globex = ids.pop().ok_or("no tenant")?;
    let acme = ids.pop().ok_or("no tenant")?;
    let f = Fixture {
        db,
        projects: PgProjectRepository::new(pool.clone()),
        pool,
        acme,
        globex,
    };
    run(&f, &f.acme, seed(1, SHOP, "shop", true)).await?;
    run(&f, &f.acme, seed(2, OTHER, "other", false)).await?;
    Ok(f)
}

/// The ETag of the seeded projects (created 1000 µs after the epoch).
const ETAG: &str = "\"1000\"";

#[tokio::test]
async fn an_archived_project_is_deleted_with_everything_it_holds() -> TestResult {
    let f = fixture().await?;
    assert_eq!(counts(&f).await?, [2; 17]);
    f.projects
        .delete(&f.acme, SHOP, ETAG)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(counts(&f).await?, [1; 17]);
    // Nothing of it is left for the owner either, who is not limited to a tenant.
    let mut owner = f.db.owner().await?;
    let left: Count = sql_query(format!(
        "SELECT (SELECT count(*) FROM stage_events WHERE project_id = '{SHOP}')
              + (SELECT count(*) FROM projects WHERE id = '{SHOP}') AS n"
    ))
    .get_result(&mut owner)
    .await?;
    assert_eq!(left.n, 0);
    assert_eq!(
        f.projects.delete(&f.acme, SHOP, ETAG).await,
        Err(ProjectError::NotFound)
    );
    f.db.drop().await
}

#[tokio::test]
async fn deletion_is_refused_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    // Another tenant, a stale ETag, a project that is not archived.
    assert_eq!(
        f.projects.delete(&f.globex, SHOP, ETAG).await,
        Err(ProjectError::NotFound)
    );
    assert_eq!(
        f.projects.delete(&f.acme, SHOP, "\"999\"").await,
        Err(ProjectError::PreconditionFailed)
    );
    assert_eq!(
        f.projects.delete(&f.acme, OTHER, ETAG).await,
        Err(ProjectError::NotArchived)
    );
    // A version of another project depends on one of this project.
    run(
        &f,
        &f.acme,
        format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id,
                 source, created_by_kind, created_by_id, created_by_name)
               VALUES (current_tenant_id(), '00000000-0000-4000-8000-000000003002',
                 '00000000-0000-4000-8000-000000003001', 'manual', {WHO});"
        ),
    )
    .await?;
    assert_eq!(
        f.projects.delete(&f.acme, SHOP, ETAG).await,
        Err(ProjectError::DependedOn)
    );
    let mut expected = [2; 17];
    expected[10] = 3;
    assert_eq!(counts(&f).await?, expected);
    f.db.drop().await
}

#[tokio::test]
async fn history_stays_undeletable_for_the_application_role() -> TestResult {
    let f = fixture().await?;
    for table in [
        "stage_events",
        "stage_event_keys",
        "sbom_files",
        "project_sprint_schedules",
    ] {
        let refused = run(&f, &f.acme, format!("DELETE FROM {table};")).await;
        assert!(refused.is_err(), "{table} could be deleted");
    }
    assert_eq!(counts(&f).await?, [2; 17]);
    f.db.drop().await
}

#[tokio::test]
async fn archived_projects_are_listed_on_request() -> TestResult {
    let f = fixture().await?;
    for (archived, expected) in [(false, "other"), (true, "shop")] {
        let rows = f
            .projects
            .list(
                &f.acme,
                &ProjectQuery {
                    q: None,
                    name: None,
                    labels: vec![],
                    archived,
                    sort: SortField::Name,
                    descending: false,
                    limit: 50,
                    after: None,
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        let names: Vec<_> = rows.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, [expected]);
    }
    f.db.drop().await
}

/// PostgreSQL checks the deliveries' key for every deleted stage event, so it
/// needs an index (#270). Without one this takes minutes.
#[tokio::test]
async fn deleting_many_events_is_quick_while_many_deliveries_exist() -> TestResult {
    let f = fixture().await?;
    // 1000 versions with 10 events each.
    let many = format!(
        "INSERT INTO service_versions (tenant_id, project_id, service_id, version,
             sort_parseable, sort_key, {actor})
           SELECT current_tenant_id(), '{SHOP}', '00000000-0000-4000-8000-000000002001',
             '2.0.' || n, true, n::text, {WHO}
           FROM generate_series(1, 1000) n;
         INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind,
             planned_date, source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name)
           SELECT current_tenant_id(), '{SHOP}', v.id,
             '00000000-0000-4000-8000-000000001001', 'planned', '2027-02-01', 'manual', now(), {WHO}
           FROM service_versions v CROSS JOIN generate_series(1, 10)
           WHERE v.project_id = '{SHOP}' AND v.version LIKE '2.0.%';
         INSERT INTO webhooks (id, tenant_id, project_id, name, url, host, url_changed_at, events,
             {actor})
           VALUES ('00000000-0000-4000-8000-000000009002', current_tenant_id(), '{OTHER}', 'ci',
             'https://ci.example.com/hook', 'ci.example.com', now(), ARRAY['release.recorded'],
             {WHO});
         INSERT INTO webhook_deliveries (tenant_id, webhook_id, stage_event_id, type, created_at)
           SELECT current_tenant_id(), '00000000-0000-4000-8000-000000009002',
             '00000000-0000-4000-8000-000000004002', 'release.recorded', now()
           FROM generate_series(1, 100000);",
        actor = "created_by_kind, created_by_id, created_by_name"
    );
    run(&f, &f.acme, many).await?;
    // As autovacuum would: without statistics the plans of a fresh bulk load
    // say nothing about a real database.
    sql_query("ANALYZE")
        .execute(&mut f.db.owner().await?)
        .await?;

    tokio::time::timeout(
        Duration::from_secs(30),
        f.projects.delete(&f.acme, SHOP, ETAG),
    )
    .await
    .map_err(|_| "the deletion took more than 30 s")?
    .map_err(|e| format!("{e:?}"))?;
    f.db.drop().await
}
