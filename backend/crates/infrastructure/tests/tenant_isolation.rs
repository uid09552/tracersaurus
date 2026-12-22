//! Tenant isolation is a database guarantee (task T1.4, ADR 0002): row-level
//! security with FORCE, an application role that owns nothing, one wrapper
//! that sets the tenant, and a lint over the schema.

mod common;

use std::time::Duration;

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Bool},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_domain::TenantId;
use tracersaurus_infrastructure::db::{self, DbSettings, TenantWork};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const TENANT_A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const TENANT_B: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    yes: bool,
}

async fn exec(conn: &mut AsyncPgConnection, sql: &str) -> Result<usize, diesel::result::Error> {
    sql_query(sql).execute(conn).await
}

async fn count(conn: &mut AsyncPgConnection, table: &str) -> Result<i64, diesel::result::Error> {
    let row: Count = sql_query(format!("SELECT count(*) AS n FROM {table}"))
        .get_result(conn)
        .await?;
    Ok(row.n)
}

fn tenant(id: &str) -> Result<TenantId, Box<dyn std::error::Error>> {
    Ok(TenantId::new(id)?)
}

fn app_pool(url: &str, size: u32) -> Result<db::Pool, db::DbError> {
    db::pool(&DbSettings {
        url: url.to_owned(),
        pool_size: size,
        connect_timeout: Duration::from_secs(2),
    })
}

/// A migrated database with a tenant table `widgets` holding one row per tenant.
async fn fixture() -> Result<(TestDb, String), Box<dyn std::error::Error>> {
    let database = TestDb::create().await?;
    db::migrate(&database.url).await?;
    let mut owner = database.owner().await?;
    exec(
        &mut owner,
        "CREATE TABLE widgets (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL, name text NOT NULL)",
    )
    .await?;
    exec(&mut owner, "SELECT enable_tenant_rls('widgets')").await?;
    for (id, name) in [(TENANT_A, "a1"), (TENANT_B, "b1")] {
        exec(
            &mut owner,
            &format!("INSERT INTO tenants (id, name) VALUES ('{id}', 'tenant-{name}')"),
        )
        .await?;
    }
    let app_url = database.app_url().await?;
    // Seed through the wrapper, the way the application writes.
    let pool = app_pool(&app_url, 2)?;
    for (id, name) in [(TENANT_A, "a1"), (TENANT_B, "b1")] {
        db::with_tenant(&pool, &tenant(id)?, |conn| {
            async move {
                exec(
                    conn,
                    &format!("INSERT INTO widgets (tenant_id, name) VALUES ('{id}', '{name}')"),
                )
                .await
            }
            .boxed()
        })
        .await?;
    }
    Ok((database, app_url))
}

#[tokio::test]
async fn a_query_with_no_tenant_returns_zero_rows() -> TestResult {
    let (database, app_url) = fixture().await?;
    let pool = app_pool(&app_url, 1)?;

    let mut conn = pool.get().await?;
    assert_eq!(
        count(&mut conn, "widgets").await?,
        0,
        "fresh connection, no tenant set"
    );
    drop(conn);

    // The same pooled connection after a tenant transaction: the setting must not stick.
    db::with_tenant(&pool, &tenant(TENANT_A)?, |conn| {
        async move { count(conn, "widgets").await }.boxed()
    })
    .await?;
    let mut conn = pool.get().await?;
    assert_eq!(
        count(&mut conn, "widgets").await?,
        0,
        "after a tenant transaction"
    );
    drop(conn);
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn a_tenant_sees_only_its_own_rows() -> TestResult {
    let (database, app_url) = fixture().await?;
    let pool = app_pool(&app_url, 2)?;

    for (id, expected) in [(TENANT_A, "a1"), (TENANT_B, "b1")] {
        let names: Vec<String> = db::with_tenant(&pool, &tenant(id)?, |conn| {
            async move {
                #[derive(QueryableByName)]
                struct Name {
                    #[diesel(sql_type = diesel::sql_types::Text)]
                    name: String,
                }
                let rows: Vec<Name> = sql_query("SELECT name FROM widgets").load(conn).await?;
                Ok(rows.into_iter().map(|r| r.name).collect())
            }
            .boxed()
        })
        .await?;
        assert_eq!(names, [expected]);
    }
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn a_tenant_cannot_write_another_tenants_rows() -> TestResult {
    let (database, app_url) = fixture().await?;
    let pool = app_pool(&app_url, 2)?;

    // Inserting a row for tenant B while acting as A is refused by WITH CHECK.
    let insert = db::with_tenant(&pool, &tenant(TENANT_A)?, |conn| {
        async move {
            exec(
                conn,
                &format!("INSERT INTO widgets (tenant_id, name) VALUES ('{TENANT_B}', 'sneaky')"),
            )
            .await
        }
        .boxed()
    })
    .await;
    assert!(insert.is_err(), "cross-tenant insert must fail");

    // Updating or deleting B's row while acting as A touches nothing.
    let (updated, deleted) = db::with_tenant(&pool, &tenant(TENANT_A)?, |conn| {
        async move {
            let updated = exec(conn, "UPDATE widgets SET name = 'pwned' WHERE name = 'b1'").await?;
            let deleted = exec(conn, "DELETE FROM widgets WHERE name = 'b1'").await?;
            Ok((updated, deleted))
        }
        .boxed()
    })
    .await?;
    assert_eq!((updated, deleted), (0, 0));

    // Moving an own row into another tenant is refused as well.
    let moved = db::with_tenant(&pool, &tenant(TENANT_A)?, |conn| {
        async move {
            exec(
                conn,
                &format!("UPDATE widgets SET tenant_id = '{TENANT_B}'"),
            )
            .await
        }
        .boxed()
    })
    .await;
    assert!(moved.is_err(), "moving a row to another tenant must fail");

    let b_rows = db::with_tenant(&pool, &tenant(TENANT_B)?, |conn| {
        async move { count(conn, "widgets").await }.boxed()
    })
    .await?;
    assert_eq!(b_rows, 1, "tenant B's data is untouched");
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn the_wrapper_rolls_back_when_the_work_fails() -> TestResult {
    let (database, app_url) = fixture().await?;
    let pool = app_pool(&app_url, 1)?;

    let failed = db::with_tenant(&pool, &tenant(TENANT_A)?, |conn| {
        async move {
            exec(
                conn,
                &format!("INSERT INTO widgets (tenant_id, name) VALUES ('{TENANT_A}', 'half')"),
            )
            .await?;
            exec(conn, "SELECT nonsense FROM nowhere").await
        }
        .boxed()
    })
    .await;
    assert!(failed.is_err());

    let rows = db::with_tenant(&pool, &tenant(TENANT_A)?, |conn| {
        async move { count(conn, "widgets").await }.boxed()
    })
    .await?;
    assert_eq!(rows, 1, "the half-done insert was rolled back");
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn database_errors_do_not_leak_sql_or_names() -> TestResult {
    let (database, app_url) = fixture().await?;
    let pool = app_pool(&app_url, 1)?;

    let error = db::with_tenant(&pool, &tenant(TENANT_A)?, |conn| {
        async move { exec(conn, "SELECT secret_column FROM secret_table").await }.boxed()
    })
    .await
    .err()
    .map(|e| format!("{e} {e:?}"))
    .unwrap_or_default();
    assert!(!error.is_empty());
    assert!(
        !error.contains("secret_table") && !error.contains("secret_column"),
        "{error}"
    );
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn the_application_role_cannot_change_the_schema() -> TestResult {
    let (database, app_url) = fixture().await?;
    let pool = app_pool(&app_url, 1)?;
    let mut conn = pool.get().await?;

    for statement in [
        "CREATE TABLE intruder (id int)",
        "ALTER TABLE tenants ADD COLUMN extra text",
        "DROP TABLE widgets",
        "ALTER TABLE widgets DISABLE ROW LEVEL SECURITY",
        "ALTER TABLE widgets NO FORCE ROW LEVEL SECURITY",
        "DROP POLICY tenant_isolation ON widgets",
        "TRUNCATE tenants",
        "DELETE FROM tenants",
        "UPDATE tenants SET name = 'taken-over'",
        "ALTER ROLE CURRENT_USER BYPASSRLS",
    ] {
        assert!(
            exec(&mut conn, statement).await.is_err(),
            "{statement} must be refused"
        );
    }
    let flags: Flag = sql_query(
        "SELECT NOT (rolsuper OR rolbypassrls OR rolcreaterole OR rolcreatedb) AS yes \
         FROM pg_roles WHERE rolname = CURRENT_USER",
    )
    .get_result(&mut conn)
    .await?;
    assert!(
        flags.yes,
        "the application role must have no special attributes"
    );
    drop(conn);
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn the_application_role_can_register_and_read_tenants() -> TestResult {
    let (database, app_url) = fixture().await?;
    let pool = app_pool(&app_url, 1)?;
    let mut conn = pool.get().await?;

    exec(
        &mut conn,
        "INSERT INTO tenants (name, display_name) VALUES ('acme', 'Acme Inc')",
    )
    .await?;
    assert_eq!(count(&mut conn, "tenants").await?, 3);
    for bad in ["A", "ab", "_acme", "acme-", "1acme", "acme_", "x y z"] {
        let result = exec(
            &mut conn,
            &format!("INSERT INTO tenants (name) VALUES ('{bad}')"),
        )
        .await;
        assert!(result.is_err(), "tenant name {bad:?} must be rejected");
    }
    assert!(
        exec(&mut conn, "INSERT INTO tenants (name) VALUES ('acme')")
            .await
            .is_err(),
        "names are unique"
    );
    drop(conn);
    drop(pool);
    database.drop().await
}

#[tokio::test]
async fn force_binds_the_table_owner_too() -> TestResult {
    let (database, _) = fixture().await?;
    let mut conn = database.owner().await?;
    // A superuser bypasses row-level security whatever the table says, so
    // act as an ordinary role that owns the table, as a migration role would.
    let owner = format!("owner_{}", database.name);
    exec(&mut conn, &format!("CREATE ROLE {owner} NOSUPERUSER")).await?;
    exec(&mut conn, &format!("ALTER TABLE widgets OWNER TO {owner}")).await?;
    exec(&mut conn, &format!("SET ROLE {owner}")).await?;
    assert_eq!(
        count(&mut conn, "widgets").await?,
        0,
        "FORCE applies to the owner"
    );

    exec(&mut conn, "ALTER TABLE widgets NO FORCE ROW LEVEL SECURITY").await?;
    assert_eq!(
        count(&mut conn, "widgets").await?,
        2,
        "without FORCE the owner would see everything"
    );
    exec(&mut conn, "RESET ROLE").await?;
    drop(conn);
    database.drop().await
}

// ---- schema lint -----------------------------------------------------------

async fn lint_with(setup: &[&str]) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let database = TestDb::create().await?;
    db::migrate(&database.url).await?;
    let mut owner = database.owner().await?;
    for statement in setup {
        exec(&mut owner, statement).await?;
    }
    drop(owner);
    let violations = db::lint_schema(&database.url).await?;
    database.drop().await?;
    Ok(violations)
}

#[tokio::test]
async fn the_lint_passes_on_a_clean_schema_and_on_a_protected_table() -> TestResult {
    assert_eq!(lint_with(&[]).await?, Vec::<String>::new());
    let violations = lint_with(&[
        "CREATE TABLE gadgets (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL)",
        "SELECT enable_tenant_rls('gadgets')",
    ])
    .await?;
    assert_eq!(violations, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn the_lint_fails_on_a_table_without_a_policy() -> TestResult {
    let violations = lint_with(&[
        "CREATE TABLE gadgets (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL)",
        "ALTER TABLE gadgets ENABLE ROW LEVEL SECURITY",
        "ALTER TABLE gadgets FORCE ROW LEVEL SECURITY",
    ])
    .await?;
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(
        violations[0].contains("gadgets") && violations[0].contains("policy"),
        "{violations:?}"
    );
    Ok(())
}

#[tokio::test]
async fn the_lint_fails_on_each_missing_protection() -> TestResult {
    let cases: [(&[&str], &str); 4] = [
        (
            &["CREATE TABLE gadgets (id bigserial PRIMARY KEY, name text)"],
            "tenant_id",
        ),
        (
            &[
                "CREATE TABLE gadgets (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL)",
                "ALTER TABLE gadgets FORCE ROW LEVEL SECURITY",
            ],
            "row-level security is not enabled",
        ),
        (
            &[
                "CREATE TABLE gadgets (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL)",
                "ALTER TABLE gadgets ENABLE ROW LEVEL SECURITY",
            ],
            "FORCE",
        ),
        (
            &[
                "CREATE TABLE gadgets (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL)",
                "ALTER TABLE gadgets ENABLE ROW LEVEL SECURITY",
                "ALTER TABLE gadgets FORCE ROW LEVEL SECURITY",
                "CREATE POLICY open ON gadgets USING (true) WITH CHECK (true)",
            ],
            "policy",
        ),
    ];
    for (setup, expected) in cases {
        let violations = lint_with(setup).await?;
        assert!(
            violations
                .iter()
                .any(|v| v.contains("gadgets") && v.contains(expected)),
            "expected a violation about {expected:?}, got {violations:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn the_lint_fails_on_a_foreign_key_that_leaves_out_the_tenant() -> TestResult {
    let parent = [
        "CREATE TABLE parents (id bigint, tenant_id uuid NOT NULL, PRIMARY KEY (tenant_id, id), UNIQUE (id))",
        "SELECT enable_tenant_rls('parents')",
    ];
    let bad = lint_with(&[
        parent[0],
        parent[1],
        "CREATE TABLE children (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL, parent_id bigint REFERENCES parents (id))",
        "SELECT enable_tenant_rls('children')",
    ])
    .await?;
    assert!(
        bad.iter()
            .any(|v| v.contains("children") && v.contains("foreign key")),
        "{bad:?}"
    );

    let good = lint_with(&[
        parent[0],
        parent[1],
        "CREATE TABLE children (id bigserial PRIMARY KEY, tenant_id uuid NOT NULL, parent_id bigint, \
         FOREIGN KEY (tenant_id, parent_id) REFERENCES parents (tenant_id, id))",
        "SELECT enable_tenant_rls('children')",
    ])
    .await?;
    assert_eq!(good, Vec::<String>::new());
    Ok(())
}
