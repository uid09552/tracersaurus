//! The database layer against a real Postgres (task T1.3): migrations on an
//! empty database, idempotence, the advisory lock, readiness and the bounded
//! pool.

mod common;

use std::{
    path::Path,
    time::{Duration, Instant},
};

use diesel::{QueryableByName, sql_query, sql_types::Bool};
use diesel_async::RunQueryDsl;
use tracersaurus_application::ports::Readiness;
use tracersaurus_infrastructure::db::{self, DatabaseReadiness, DbSettings};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    present: bool,
}

fn settings(url: &str) -> DbSettings {
    DbSettings {
        url: url.to_owned(),
        pool_size: 2,
        connect_timeout: Duration::from_secs(2),
    }
}

#[tokio::test]
async fn migrate_on_an_empty_database_applies_everything() -> TestResult {
    let database = TestDb::create().await?;

    let applied = db::migrate(&database.url).await?;

    assert!(!applied.is_empty(), "the first migration must be applied");
    let mut conn = database.owner().await?;
    let trgm: Flag = sql_query(
        "SELECT EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'pg_trgm') AS present",
    )
    .get_result(&mut conn)
    .await?;
    assert!(trgm.present, "pg_trgm must be created by a migration");
    drop(conn);
    database.drop().await
}

#[tokio::test]
async fn migrate_twice_is_a_no_op_the_second_time() -> TestResult {
    let database = TestDb::create().await?;

    let first = db::migrate(&database.url).await?;
    let second = db::migrate(&database.url).await?;

    assert!(!first.is_empty());
    assert!(second.is_empty(), "second run applied {second:?}");
    database.drop().await
}

#[tokio::test]
async fn concurrent_migrations_apply_each_migration_once() -> TestResult {
    let database = TestDb::create().await?;

    let runs: Vec<_> = (0..4)
        .map(|_| {
            tokio::spawn({
                let url = database.url.clone();
                async move { db::migrate(&url).await }
            })
        })
        .collect();
    let mut total = 0;
    for run in runs {
        total += run.await??.len();
    }

    let expected = db::migrate(&database.url).await?.len();
    assert_eq!(expected, 0);
    assert_eq!(total, db::embedded_versions().len());
    database.drop().await
}

#[tokio::test]
async fn readiness_needs_applied_migrations() -> TestResult {
    let database = TestDb::create().await?;
    let readiness = DatabaseReadiness::new(db::pool(&settings(&database.url))?);

    assert!(!readiness.is_ready().await, "no migrations yet");
    db::migrate(&database.url).await?;
    assert!(readiness.is_ready().await, "migrated");

    database.drop().await
}

#[tokio::test]
async fn readiness_works_for_the_application_role_after_migrating() -> TestResult {
    let database = TestDb::create().await?;
    db::migrate(&database.url).await?;
    let app_url = database.app_url().await?;
    let readiness = DatabaseReadiness::new(db::pool(&settings(&app_url))?);

    assert!(
        readiness.is_ready().await,
        "the application role reads the bookkeeping"
    );
    database.drop().await
}

#[tokio::test]
async fn readiness_is_false_without_a_database_and_does_not_hang() -> TestResult {
    let unreachable = DbSettings {
        url: "postgres://postgres:hunter2@127.0.0.1:1/none".to_owned(),
        pool_size: 1,
        connect_timeout: Duration::from_millis(500),
    };
    let readiness = DatabaseReadiness::new(db::pool(&unreachable)?);

    let started = Instant::now();
    assert!(!readiness.is_ready().await);
    assert!(started.elapsed() < Duration::from_secs(5), "must time out");
    Ok(())
}

#[tokio::test]
async fn readiness_is_false_when_no_database_is_configured() {
    assert!(!DatabaseReadiness::unconfigured().is_ready().await);
}

#[tokio::test]
async fn errors_never_contain_the_password() {
    let error = db::migrate("postgres://postgres:hunter2@127.0.0.1:1/none")
        .await
        .err()
        .map(|e| format!("{e} {e:?}"))
        .unwrap_or_default();
    assert!(!error.is_empty(), "migrating without a server must fail");
    assert!(!error.contains("hunter2"), "leaked: {error}");
}

#[tokio::test]
async fn the_pool_is_bounded_and_acquire_times_out() -> TestResult {
    let database = TestDb::create().await?;
    let pool = db::pool(&DbSettings {
        url: database.url.clone(),
        pool_size: 1,
        // Long enough to open the first connection on a loaded runner.
        connect_timeout: Duration::from_secs(1),
    })?;

    let held = pool.get().await?;
    let started = Instant::now();
    let second = pool.get().await;

    assert!(
        second.is_err(),
        "a second connection must not be handed out"
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    drop(second);
    drop(held);
    assert!(pool.get().await.is_ok(), "the connection comes back");
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn pool_state_shows_connections_in_use() -> TestResult {
    let database = TestDb::create().await?;
    let pool = db::pool(&DbSettings {
        url: database.url.clone(),
        pool_size: 3,
        connect_timeout: Duration::from_secs(2),
    })?;
    assert_eq!(db::pool_state(&pool, 3).in_use, 0);

    let held = pool.get().await?;
    let state = db::pool_state(&pool, 3);
    assert_eq!(state.in_use, 1);
    assert_eq!(state.max, 3);
    assert!((state.saturation() - 1.0 / 3.0).abs() < 1e-9);

    drop(held);
    assert_eq!(db::pool_state(&pool, 3).in_use, 0);
    drop(pool);
    database.drop().await
}

#[test]
fn every_migration_has_a_down_script() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let mut count = 0;
    for entry in std::fs::read_dir(&root)? {
        let dir = entry?.path();
        if dir.is_dir() {
            count += 1;
            assert!(dir.join("up.sql").is_file(), "{dir:?} has no up.sql");
            assert!(dir.join("down.sql").is_file(), "{dir:?} has no down.sql");
        }
    }
    assert!(count > 0, "no migrations found in {root:?}");
    Ok(())
}

#[derive(QueryableByName)]
struct Plan {
    #[diesel(sql_type = diesel::sql_types::Text, column_name = "QUERY PLAN")]
    line: String,
}

/// Finding the service of a package (#263) must use an index, also under the
/// row-level security of the role the service connects as.
#[tokio::test]
async fn a_service_is_found_by_its_purl_with_an_index() -> TestResult {
    let database = TestDb::create().await?;
    db::migrate(&database.url).await?;
    let mut conn = database.owner().await?;
    for setting in [
        "SET enable_seqscan = off",
        "SET ROLE tracersaurus_app",
        "SET app.tenant_id = '00000000-0000-0000-0000-000000000001'",
    ] {
        sql_query(setting).execute(&mut conn).await?;
    }

    let plan: Vec<Plan> =
        sql_query("EXPLAIN (COSTS OFF) SELECT id FROM services WHERE purl = 'pkg:npm/a'")
            .load(&mut conn)
            .await?;

    let plan: Vec<String> = plan.into_iter().map(|row| row.line).collect();
    assert!(
        plan.iter().any(|line| line.contains("services_purl_idx")),
        "{plan:?}"
    );
    drop(conn);
    database.drop().await
}

#[derive(QueryableByName, Debug)]
struct ForeignKey {
    #[diesel(sql_type = diesel::sql_types::Text)]
    name: String,
}

/// Deleting a referenced row searches the referencing table once per row, so a
/// foreign key needs an index (#270). Enough: one that starts with a column of
/// the key that narrows the search, after `tenant_id` if it starts with that.
#[tokio::test]
async fn every_foreign_key_has_a_matching_index() -> TestResult {
    // Keys without one, each with its reason. A new key needs an index or an
    // entry here.
    const DELIBERATE: [&str; 7] = [
        // Tenants are never deleted.
        "api_key_index_tenant_id_fkey",
        "stage_status_tenant_id_fkey",
        // The rows referenced below are never deleted, or only with a whole
        // project after the referencing rows. None showed in a measurement;
        // an index costs on every SBOM import or stage event.
        "dependencies_sbom_fk",
        "package_edges_tenant_id_parent_package_id_fkey",
        "sboms_tenant_id_file_sha256_fkey",
        "stage_event_keys_tenant_id_event_id_fkey",
        "stage_publications_tenant_id_stage_id_fkey",
    ];
    let database = TestDb::create().await?;
    db::migrate(&database.url).await?;
    let mut conn = database.owner().await?;

    let unindexed: Vec<ForeignKey> = sql_query(
        "SELECT c.conname::text AS name FROM pg_constraint c
          WHERE c.contype = 'f' AND c.connamespace = 'public'::regnamespace
            AND NOT EXISTS (
              SELECT 1 FROM pg_index i
               WHERE i.indrelid = c.conrelid AND i.indisvalid
                 AND (i.indpred IS NULL
                      OR pg_get_expr(i.indpred, i.indrelid) ~ '^\\(\\w+ IS NOT NULL\\)$')
                 AND i.indkey[0] = ANY(c.conkey)
                 AND (cardinality(c.conkey) = 1
                      OR i.indkey[1] = ANY(c.conkey)
                      OR NOT EXISTS (SELECT 1 FROM pg_attribute a
                                      WHERE a.attrelid = i.indrelid AND a.attnum = i.indkey[0]
                                        AND a.attname = 'tenant_id')))
          ORDER BY 1",
    )
    .load(&mut conn)
    .await?;

    let unindexed: Vec<String> = unindexed
        .into_iter()
        .map(|key| key.name)
        .filter(|name| !DELIBERATE.contains(&name.as_str()))
        .collect();
    assert!(unindexed.is_empty(), "{unindexed:#?}");
    drop(conn);
    database.drop().await
}

/// The range scan of `getSchedule` and `listReleases` must not read every stage
/// event: both arms of the range use an index, also under the row-level
/// security of the role the service connects as.
#[tokio::test]
async fn stage_events_are_found_by_their_dates_with_an_index() -> TestResult {
    let database = TestDb::create().await?;
    db::migrate(&database.url).await?;
    let mut conn = database.owner().await?;
    for setting in [
        "SET enable_seqscan = off",
        "SET ROLE tracersaurus_app",
        "SET app.tenant_id = '00000000-0000-0000-0000-000000000001'",
    ] {
        sql_query(setting).execute(&mut conn).await?;
    }

    for (condition, index) in [
        (
            "kind = 'planned' AND planned_date BETWEEN '2027-01-01' AND '2027-01-31'",
            "stage_events_planned_date_idx",
        ),
        (
            "kind = 'released' AND actual_at >= '2027-01-01T00:00:00Z' \
             AND actual_at < '2027-02-01T00:00:00Z'",
            "stage_events_released_at_idx",
        ),
    ] {
        let plan: Vec<Plan> = sql_query(format!(
            "EXPLAIN (COSTS OFF) SELECT id FROM stage_events WHERE {condition}"
        ))
        .load(&mut conn)
        .await?;

        let plan: Vec<String> = plan.into_iter().map(|row| row.line).collect();
        assert!(plan.iter().any(|line| line.contains(index)), "{plan:?}");
    }
    drop(conn);
    database.drop().await
}
