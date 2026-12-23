//! The change history against a real Postgres, as the application role
//! (ADR 0023): every write is recorded with old and new values and the person,
//! it cannot be changed, and tenants do not see each other's.

mod common;

use std::time::Duration;

use diesel::sql_query;
use diesel_async::SimpleAsyncConnection;
use tracersaurus_application::{
    acting::acting,
    history::{ChangeItem, ChangeQuery, HistoryRepository},
    projects::{Actor, ActorKind},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgHistoryRepository, PgTenantRepository,
    db::{self, DbSettings, TenantWork},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PROJECT: &str = "00000000-0000-4000-8000-000000000001";
const SERVICE: &str = "00000000-0000-4000-8000-000000000002";
const VERSION: &str = "00000000-0000-4000-8000-000000000003";
const STAGE: &str = "00000000-0000-4000-8000-000000000004";
const FIRST: &str = "00000000-0000-4000-8000-000000000005";
const SECOND: &str = "00000000-0000-4000-8000-000000000006";
const WHO: &str = "'user', 'u-1', 'Release Manager'";

#[derive(diesel::QueryableByName)]
struct Count {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    n: i64,
}

struct Fixture {
    db: TestDb,
    pool: db::Pool,
    history: PgHistoryRepository,
    acme: TenantId,
    globex: TenantId,
}

impl Fixture {
    async fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let database = TestDb::create().await?;
        db::migrate(&database.url).await?;
        let pool = db::pool(&DbSettings {
            url: database.app_url().await?,
            pool_size: 4,
            connect_timeout: Duration::from_secs(5),
        })?;
        let tenants = PgTenantRepository::new(pool.clone());
        let mut ids = Vec::new();
        for name in ["acme", "globex"] {
            let tenant = tenants
                .create(&NewTenant {
                    name: TenantName::new(name)?,
                    display_name: None,
                })
                .await
                .map_err(|e| format!("{e:?}"))?;
            ids.push(tenant.id);
        }
        let history = PgHistoryRepository::new(pool.clone());
        let globex = ids.pop().ok_or("no tenant")?;
        let acme = ids.pop().ok_or("no tenant")?;
        Ok(Self {
            db: database,
            pool,
            history,
            acme,
            globex,
        })
    }

    /// Runs statements for acme as the person `name`.
    async fn write(&self, name: &str, statements: String) -> TestResult {
        let actor = Actor {
            kind: ActorKind::User,
            id: "u-1".to_owned(),
            display_name: name.to_owned(),
        };
        acting(
            actor,
            db::with_tenant(&self.pool, &self.acme, move |conn| {
                async move { conn.batch_execute(&statements).await }.boxed()
            }),
        )
        .await?;
        Ok(())
    }

    async fn list(
        &self,
        tenant: &TenantId,
        query: ChangeQuery,
    ) -> Result<Vec<ChangeItem>, Box<dyn std::error::Error>> {
        let query = ChangeQuery {
            limit: 100,
            ..query
        };
        Ok(self
            .history
            .list(tenant, &query)
            .await
            .map_err(|e| format!("{e:?}"))?)
    }

    async fn seed(&self) -> TestResult {
        let actor = "created_by_kind, created_by_id, created_by_name";
        self.write(
            "Ada",
            format!(
                "INSERT INTO projects (id, tenant_id, name, {actor})
                   VALUES ('{PROJECT}', current_tenant_id(), 'shop', {WHO});
                 INSERT INTO stages (id, tenant_id, project_id, name, position, {actor})
                   VALUES ('{STAGE}', current_tenant_id(), '{PROJECT}', 'prod', 0, {WHO});
                 INSERT INTO services (id, tenant_id, project_id, name, {actor})
                   VALUES ('{SERVICE}', current_tenant_id(), '{PROJECT}', 'orders', {WHO});
                 INSERT INTO service_versions (id, tenant_id, project_id, service_id, version,
                     release_notes, sort_parseable, sort_key, {actor})
                   VALUES ('{VERSION}', current_tenant_id(), '{PROJECT}', '{SERVICE}', '1.0.0',
                     'first', true, '1', {WHO});
                 INSERT INTO stage_events (id, tenant_id, project_id, service_version_id, stage_id,
                     kind, planned_date, source, recorded_at, recorded_by_kind, recorded_by_id,
                     recorded_by_name)
                   VALUES ('{FIRST}', current_tenant_id(), '{PROJECT}', '{VERSION}', '{STAGE}',
                     'planned', '2027-02-01', 'manual', now(), {WHO});"
            ),
        )
        .await
    }
}

fn change(item: &ChangeItem, field: &str) -> (String, String) {
    let text = |i: usize| match &item.changes[field][i] {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    (text(0), text(1))
}

fn pair(old: &str, new: &str) -> (String, String) {
    (old.to_owned(), new.to_owned())
}

#[tokio::test]
async fn req_aud_001_and_002_an_overwritten_version_and_a_moved_date_show_old_and_new() -> TestResult
{
    let f = Fixture::new().await?;
    f.seed().await?;
    f.write(
        "Grace",
        format!(
            "UPDATE service_versions SET release_notes = 'second', updated_at = now()
               WHERE id = '{VERSION}';
             INSERT INTO stage_events (id, tenant_id, project_id, service_version_id, stage_id,
                 kind, planned_date, reason, supersedes, source, recorded_at, recorded_by_kind,
                 recorded_by_id, recorded_by_name)
               VALUES ('{SECOND}', current_tenant_id(), '{PROJECT}', '{VERSION}', '{STAGE}',
                 'planned', '2027-03-15', 'moved', '{FIRST}', 'manual', now(), {WHO});"
        ),
    )
    .await?;

    let of_version = f
        .list(
            &f.acme,
            ChangeQuery {
                service_version_id: Some(VERSION.to_owned()),
                ..ChangeQuery::default()
            },
        )
        .await?;
    let [moved, overwritten, planned, registered] = of_version.as_slice() else {
        return Err(format!("unexpected: {of_version:?}").into());
    };
    assert_eq!(moved.entity, "stageEvent");
    assert_eq!(moved.operation, "update");
    assert_eq!(moved.actor_name, "Grace");
    assert_eq!(moved.subject, "shop / orders 1.0.0 prod");
    assert_eq!(
        change(moved, "planned_date"),
        pair("2027-02-01", "2027-03-15")
    );
    assert_eq!(change(moved, "reason"), pair("null", "moved"));
    assert_eq!(overwritten.entity, "serviceVersion");
    assert_eq!(overwritten.operation, "update");
    assert_eq!(
        change(overwritten, "release_notes"),
        pair("first", "second")
    );
    assert!(overwritten.changes.get("updated_at").is_none());
    assert_eq!(planned.operation, "create");
    assert_eq!(registered.actor_name, "Ada");

    let found = f
        .list(
            &f.acme,
            ChangeQuery {
                q: Some("grace".to_owned()),
                entity: Some("serviceVersion".to_owned()),
                ..ChangeQuery::default()
            },
        )
        .await?;
    assert_eq!(found.len(), 1);
    let literal = f
        .list(
            &f.acme,
            ChangeQuery {
                q: Some("%".to_owned()),
                ..ChangeQuery::default()
            },
        )
        .await?;
    assert!(literal.is_empty(), "the search text is not a pattern");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn req_aud_005_history_cannot_be_changed_and_stays_in_its_tenant() -> TestResult {
    let f = Fixture::new().await?;
    f.seed().await?;
    for statement in [
        "DELETE FROM change_log",
        "UPDATE change_log SET actor_name = 'x'",
        "INSERT INTO change_log (tenant_id, actor_kind, actor_id, actor_name, entity, record_key,
           operation, subject) VALUES (current_tenant_id(), 'user', 'x', 'x', 'project', 'x',
           'create', 'x')",
    ] {
        let refused = db::with_tenant(&f.pool, &f.acme, move |conn| {
            async move { diesel_async::RunQueryDsl::execute(sql_query(statement), conn).await }
                .boxed()
        })
        .await;
        assert!(refused.is_err(), "{statement}");
    }
    assert_eq!(f.list(&f.acme, ChangeQuery::default()).await?.len(), 5);
    assert!(f.list(&f.globex, ChangeQuery::default()).await?.is_empty());
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn req_aud_006_a_purged_project_leaves_only_the_record_of_its_deletion() -> TestResult {
    let f = Fixture::new().await?;
    f.seed().await?;
    f.write(
        "Ada",
        format!(
            "UPDATE projects SET archived = true,
               updated_at = TIMESTAMPTZ 'epoch' + INTERVAL '1000 microseconds'
               WHERE id = '{PROJECT}';"
        ),
    )
    .await?;
    f.write(
        "Grace",
        format!(
            "SELECT purge_project('{PROJECT}',
               TIMESTAMPTZ 'epoch' + INTERVAL '1000 microseconds');"
        ),
    )
    .await?;
    let left = f.list(&f.acme, ChangeQuery::default()).await?;
    let [deleted] = left.as_slice() else {
        return Err(format!("unexpected: {left:?}").into());
    };
    assert_eq!(deleted.operation, "delete");
    assert_eq!(deleted.entity, "project");
    assert_eq!(deleted.subject, "shop");
    assert_eq!(deleted.actor_name, "Grace");
    // Not only hidden from the tenant: the old entries are gone from the table.
    let mut owner = f.db.owner().await?;
    let count: Count = diesel_async::RunQueryDsl::get_result(
        sql_query("SELECT count(*) AS n FROM change_log"),
        &mut owner,
    )
    .await?;
    assert_eq!(count.n, 1);
    f.db.drop().await?;
    Ok(())
}

#[derive(diesel::QueryableByName)]
struct Line {
    #[diesel(sql_type = diesel::sql_types::Text)]
    line: String,
}

/// The IDs the search function gives for `pattern`, called directly.
async fn ids(f: &Fixture, tenant: &TenantId, pattern: &str) -> Result<i64, db::DbError> {
    let pattern = pattern.to_owned();
    let count: Count = db::with_tenant(&f.pool, tenant, move |conn| {
        async move {
            diesel_async::RunQueryDsl::get_result(
                sql_query(
                    "SELECT count(*) AS n FROM search_change_log($1, NULL, NULL, NULL, NULL, \
                     NULL, NULL, NULL, 100)",
                )
                .bind::<diesel::sql_types::Text, _>(pattern),
                conn,
            )
            .await
        }
        .boxed()
    })
    .await?;
    Ok(count.n)
}

#[tokio::test]
async fn req_aud_005_the_search_function_stays_in_the_tenant() -> TestResult {
    let f = Fixture::new().await?;
    f.seed().await?;
    assert_eq!(ids(&f, &f.acme, "%orders%").await?, 3);
    assert_eq!(ids(&f, &f.globex, "%orders%").await?, 0);
    let found = f
        .list(
            &f.globex,
            ChangeQuery {
                q: Some("orders".to_owned()),
                ..ChangeQuery::default()
            },
        )
        .await?;
    assert!(found.is_empty(), "{found:?}");

    // Without a tenant it finds nothing, even for a role that sees every row.
    let mut owner = f.db.owner().await?;
    let none: Count = diesel_async::RunQueryDsl::get_result(
        sql_query(
            "SELECT count(*) AS n FROM search_change_log('%', NULL, NULL, NULL, NULL, NULL, \
             NULL, NULL, 100)",
        ),
        &mut owner,
    )
    .await?;
    assert_eq!(none.n, 0);
    f.db.drop().await?;
    Ok(())
}

/// The other tests migrate as a superuser, whom row-level security never
/// binds. In production the owner is an ordinary role.
#[tokio::test]
async fn an_ordinary_owner_can_use_the_search_index() -> TestResult {
    let database = TestDb::create().await?;
    let role = format!("owner_{}", database.name);
    let mut admin = database.owner().await?;
    admin
        .batch_execute(&format!(
            "CREATE ROLE {role} LOGIN PASSWORD 'test' NOSUPERUSER CREATEROLE;
             ALTER DATABASE {} OWNER TO {role};",
            database.name
        ))
        .await?;
    let (_, host_and_db) = database.url.rsplit_once('@').ok_or("no user in the URL")?;
    let url = format!("postgres://{role}:test@{host_and_db}");
    db::migrate(&url).await?;

    admin
        .batch_execute(&format!("SET ROLE {role}; SET enable_seqscan = off;"))
        .await?;
    let plan: Vec<Line> = diesel_async::RunQueryDsl::load(
        sql_query(
            "SELECT policyname || ' ' || cmd || ' ' || roles::text AS line FROM pg_policies \
             WHERE tablename = 'change_log' ORDER BY 1",
        ),
        &mut admin,
    )
    .await?;
    let policies: Vec<&str> = plan.iter().map(|l| l.line.as_str()).collect();
    let search = format!("owner_search SELECT {{{role}}}");
    assert_eq!(policies, [search.as_str(), "tenant_isolation ALL {public}"]);

    let plan = explain(&mut admin).await?;
    assert!(plan.contains("change_log_search_idx"), "{plan}");
    // The same statement as the application role must not get past the policy.
    admin
        .batch_execute("RESET ROLE; SET ROLE tracersaurus_app;")
        .await?;
    let plan = explain(&mut admin).await?;
    assert!(plan.contains("app.tenant_id"), "{plan}");
    drop(admin);
    database.drop().await
}

async fn explain(
    conn: &mut diesel_async::AsyncPgConnection,
) -> Result<String, Box<dyn std::error::Error>> {
    #[derive(diesel::QueryableByName)]
    struct Plan {
        #[diesel(sql_type = diesel::sql_types::Text, column_name = "QUERY PLAN")]
        line: String,
    }
    let lines: Vec<Plan> = diesel_async::RunQueryDsl::load(
        sql_query("EXPLAIN SELECT id FROM change_log WHERE search LIKE '%orders%'"),
        conn,
    )
    .await?;
    Ok(lines
        .into_iter()
        .map(|l| l.line)
        .collect::<Vec<_>>()
        .join("\n"))
}
