//! Retention of the change history (ADR 0027, REQ-AUD-008) against a real
//! Postgres. The database is migrated by an ordinary owner role, as in
//! production: a superuser would pass row-level security whatever the function
//! did. The worker's part runs as the application role.

mod common;

use std::time::Duration;

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl, SimpleAsyncConnection};
use tracersaurus_infrastructure::{
    ChangeLogRetention, RetentionSchedule,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "00000000-0000-4000-8000-0000000000a1";
const GLOBEX: &str = "00000000-0000-4000-8000-0000000000b2";

struct Fixture {
    db: TestDb,
    owner_url: String,
    /// A superuser, to write and read entries of every tenant.
    admin: AsyncPgConnection,
    app: AsyncPgConnection,
    retention: ChangeLogRetention,
}

#[derive(QueryableByName)]
struct Line {
    #[diesel(sql_type = Text)]
    line: String,
}

async fn lines(
    conn: &mut AsyncPgConnection,
    query: &str,
) -> Result<Vec<String>, diesel::result::Error> {
    let rows: Vec<Line> = sql_query(query).load(conn).await?;
    Ok(rows.into_iter().map(|r| r.line).collect())
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    let role = format!("owner_{}", db.name);
    let mut admin = db.owner().await?;
    admin
        .batch_execute(&format!(
            "CREATE ROLE {role} LOGIN PASSWORD 'test' NOSUPERUSER CREATEROLE;
             ALTER DATABASE {} OWNER TO {role};",
            db.name
        ))
        .await?;
    let (_, host_and_db) = db.url.rsplit_once('@').ok_or("no user in the URL")?;
    let owner_url = format!("postgres://{role}:test@{host_and_db}");
    db::migrate(&owner_url).await?;
    admin
        .batch_execute(&format!(
            "INSERT INTO tenants (id, name) VALUES ('{ACME}', 'acme'), ('{GLOBEX}', 'globex')"
        ))
        .await?;
    let app_url = db.app_url().await?;
    let app = AsyncPgConnection::establish(&app_url).await?;
    let pool = db::pool(&DbSettings {
        url: app_url,
        pool_size: 2,
        connect_timeout: Duration::from_secs(5),
    })?;
    Ok(Fixture {
        db,
        owner_url,
        admin,
        app,
        retention: ChangeLogRetention::new(pool),
    })
}

impl Fixture {
    async fn change(
        &mut self,
        tenant: &str,
        days_old: u32,
        entity: &str,
        operation: &str,
    ) -> Result<(), diesel::result::Error> {
        self.admin
            .batch_execute(&format!(
                "INSERT INTO change_log (tenant_id, at, actor_kind, actor_id, actor_name, entity, \
                   record_key, operation, subject) \
                 VALUES ('{tenant}', now() - interval '{days_old} days', 'user', 'u', 'U', \
                   '{entity}', gen_random_uuid()::text, '{operation}', '{days_old} {entity}')"
            ))
            .await
    }

    /// Each entry left, as "tenant subject".
    async fn left(&mut self) -> Result<Vec<String>, diesel::result::Error> {
        lines(
            &mut self.admin,
            "SELECT t.name || ' ' || c.subject AS line FROM change_log c \
             JOIN tenants t ON t.id = c.tenant_id ORDER BY 1",
        )
        .await
    }
}

/// REQ-AUD-008: old history is removed after the retention period.
#[tokio::test]
async fn old_entries_of_every_tenant_are_removed_and_deletion_records_stay() -> TestResult {
    let mut f = fixture().await?;
    db::set_change_log_retention(&f.owner_url, Some(90)).await?;
    for tenant in [ACME, GLOBEX] {
        f.change(tenant, 91, "stage", "create").await?;
        f.change(tenant, 89, "stage", "create").await?;
    }
    f.change(ACME, 3650, "project", "delete").await?;
    f.change(ACME, 3650, "project", "create").await?;
    assert_eq!(f.retention.remove_batch(100).await?, 3);
    assert_eq!(
        f.left().await?,
        ["acme 3650 project", "acme 89 stage", "globex 89 stage"]
    );
    assert_eq!(f.retention.remove_batch(100).await?, 0);
    f.db.drop().await
}

#[tokio::test]
async fn a_batch_removes_no_more_than_asked() -> TestResult {
    let mut f = fixture().await?;
    db::set_change_log_retention(&f.owner_url, Some(30)).await?;
    for tenant in [ACME, ACME, GLOBEX, GLOBEX, GLOBEX] {
        f.change(tenant, 40, "stage", "create").await?;
    }
    assert_eq!(f.retention.remove_batch(3).await?, 3);
    assert_eq!(f.retention.remove_batch(3).await?, 2);
    assert_eq!(f.retention.remove_batch(3).await?, 0);
    for bad in [0, 10_001] {
        assert!(f.retention.remove_batch(bad).await.is_err(), "{bad}");
    }
    let missing = lines(&mut f.app, "SELECT purge_change_log(NULL)::text AS line").await;
    assert!(
        missing.is_err() || missing.is_ok_and(|l| l.is_empty()),
        "a missing limit removes nothing"
    );
    f.db.drop().await
}

/// REQ-AUD-008: without a retention period everything is kept.
#[tokio::test]
async fn without_a_period_everything_is_kept() -> TestResult {
    let mut f = fixture().await?;
    f.change(ACME, 3650, "stage", "create").await?;
    assert_eq!(f.retention.remove_batch(100).await?, 0);
    // A period that is taken back removes nothing either.
    db::set_change_log_retention(&f.owner_url, Some(30)).await?;
    db::set_change_log_retention(&f.owner_url, None).await?;
    let direct = lines(&mut f.app, "SELECT purge_change_log(100)::text AS line").await?;
    assert_eq!(direct, ["0"]);
    assert_eq!(f.left().await?, ["acme 3650 stage"]);
    f.db.drop().await
}

#[tokio::test]
async fn the_application_role_cannot_delete_history_or_set_the_period() -> TestResult {
    let mut f = fixture().await?;
    db::set_change_log_retention(&f.owner_url, Some(90)).await?;
    for statement in [
        "DELETE FROM change_log",
        "UPDATE retention_settings SET keep_days = 30",
        "DELETE FROM retention_settings",
        "INSERT INTO retention_settings (keep_days) VALUES (30)",
    ] {
        let refused = f.app.batch_execute(statement).await;
        assert!(
            refused.is_err_and(|e| e.to_string().contains("permission denied")),
            "{statement}"
        );
    }
    // The function leaves the caller's tenant as it was.
    f.app
        .batch_execute(&format!(
            "SELECT set_config('app.tenant_id', '{ACME}', false)"
        ))
        .await?;
    lines(&mut f.app, "SELECT purge_change_log(100)::text AS line").await?;
    let tenant = lines(
        &mut f.app,
        "SELECT current_setting('app.tenant_id') AS line",
    )
    .await?;
    assert_eq!(tenant, [ACME]);
    // The migration adds no way around row-level security.
    let policies = lines(
        &mut f.admin,
        "SELECT policyname::text AS line FROM pg_policies WHERE tablename = 'change_log' ORDER BY 1",
    )
    .await?;
    assert_eq!(policies, ["owner_search", "tenant_isolation"]);
    assert_eq!(db::lint_schema(&f.db.url).await?, Vec::<String>::new());
    f.db.drop().await
}

async fn eventually(done: impl Fn() -> bool) -> TestResult {
    for _ in 0..500 {
        if done() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Err("it did not happen".into())
}

/// The worker's loop: batch after batch, again later, and again after a failure.
#[tokio::test]
async fn the_worker_loop_removes_in_batches_and_survives_a_failure() -> TestResult {
    let mut f = fixture().await?;
    db::set_change_log_retention(&f.owner_url, Some(30)).await?;
    for _ in 0..5 {
        f.change(ACME, 40, "stage", "create").await?;
    }
    f.admin
        .batch_execute("REVOKE EXECUTE ON FUNCTION purge_change_log(integer) FROM tracersaurus_app")
        .await?;
    let stats = f.retention.stats();
    let retention = f.retention.clone();
    let task = tokio::spawn(async move {
        retention
            .run(RetentionSchedule {
                batch: 2,
                pause: Duration::from_millis(1),
                every: Duration::from_millis(50),
                retry: Duration::from_millis(20),
            })
            .await;
    });
    eventually(|| stats.failures() > 0).await?;
    f.admin
        .batch_execute("GRANT EXECUTE ON FUNCTION purge_change_log(integer) TO tracersaurus_app")
        .await?;
    eventually(|| stats.purged() == 5).await?;
    // A later round finds what has grown old meanwhile.
    f.change(ACME, 40, "stage", "create").await?;
    eventually(|| stats.purged() == 6).await?;
    task.abort();
    assert!(f.left().await?.is_empty());
    f.db.drop().await
}
