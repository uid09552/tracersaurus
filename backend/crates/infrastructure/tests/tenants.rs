//! The tenant repository against a real Postgres, connected as the
//! application role (task T1.13, ADR 0015).

mod common;

use std::time::Duration;

use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use tracersaurus_application::tenants::{NewTenant, TenantRepository, TenantStoreError};
use tracersaurus_domain::{TenantDisplayName, TenantName};
use tracersaurus_infrastructure::{
    PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn new(name: &str, display: Option<&str>) -> Result<NewTenant, Box<dyn std::error::Error>> {
    Ok(NewTenant {
        name: TenantName::new(name)?,
        display_name: display.map(TenantDisplayName::new).transpose()?,
    })
}

async fn repository(db: &TestDb) -> Result<PgTenantRepository, Box<dyn std::error::Error>> {
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 2,
        connect_timeout: Duration::from_secs(2),
    })?;
    Ok(PgTenantRepository::new(pool))
}

#[tokio::test]
async fn creates_lists_and_rejects_duplicates_as_the_application_role() -> TestResult {
    let db = TestDb::create().await?;
    let repo = repository(&db).await?;

    let acme = repo.create(&new("acme", Some("Acme Inc"))?).await;
    let acme = acme.map_err(|e| format!("{e:?}"))?;
    assert_eq!(acme.name.as_str(), "acme");
    assert_eq!(acme.display_name.as_deref(), Some("Acme Inc"));
    assert_eq!(acme.id.as_str().len(), 36);
    assert!(
        acme.created_at.len() == 20 && acme.created_at.ends_with('Z'),
        "{}",
        acme.created_at
    );

    let globex = repo.create(&new("globex", None)?).await;
    assert_eq!(globex.map_err(|e| format!("{e:?}"))?.display_name, None);

    assert_eq!(
        repo.create(&new("acme", Some("Again"))?).await,
        Err(TenantStoreError::AlreadyExists)
    );

    let names: Vec<String> = repo
        .list()
        .await
        .map_err(|e| format!("{e:?}"))?
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    assert_eq!(names, ["acme", "globex"]);

    // The duplicate changed nothing.
    let listed = repo.list().await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(listed[0].display_name.as_deref(), Some("Acme Inc"));
    // As the owner: exactly two rows, the duplicate left no trace.
    let mut owner = db.owner().await?;
    let rows: Vec<Count> = diesel::sql_query("SELECT count(*) AS n FROM tenants")
        .load(&mut owner)
        .await?;
    assert_eq!(rows.first().map(|c| c.n), Some(2));
    db.drop().await?;
    Ok(())
}

#[derive(diesel::QueryableByName)]
struct Count {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    n: i64,
}

#[tokio::test]
async fn expanded_names_are_distinct_and_invalid_names_are_rejected() -> TestResult {
    let db = TestDb::create().await?;
    let repo = repository(&db).await?;
    let mut owner = db.owner().await?;
    for name in ["acme", "Acme", "org_AbC123"] {
        diesel::sql_query("INSERT INTO tenants (name) VALUES ($1)")
            .bind::<diesel::sql_types::Text, _>(name)
            .execute(&mut owner)
            .await?;
    }
    for name in ["_acme", "acme_", "Äcme"] {
        let result = diesel::sql_query("INSERT INTO tenants (name) VALUES ($1)")
            .bind::<diesel::sql_types::Text, _>(name)
            .execute(&mut owner)
            .await;
        assert!(result.is_err(), "{name}");
    }
    let mut names: Vec<_> = repo
        .list()
        .await
        .map_err(|error| format!("{error:?}"))?
        .into_iter()
        .map(|tenant| tenant.name.to_string())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Acme", "acme", "org_AbC123"]);
    db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn rollback_refuses_new_names_and_preserves_old_tenants() -> TestResult {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let mut conn = db.owner().await?;
    diesel::sql_query("INSERT INTO tenants (name) VALUES ('acme'), ('org_AbC123')")
        .execute(&mut conn)
        .await?;
    let down =
        include_str!("../../../migrations/2026-12-29-000000_tenant_name_characters/down.sql");
    assert!(conn.batch_execute(down).await.is_err());
    diesel::sql_query("DELETE FROM tenants WHERE name = 'org_AbC123'")
        .execute(&mut conn)
        .await?;
    conn.batch_execute(down).await?;
    assert!(
        diesel::sql_query("INSERT INTO tenants (name) VALUES ('org_AbC123')")
            .execute(&mut conn)
            .await
            .is_err()
    );
    let up = include_str!("../../../migrations/2026-12-29-000000_tenant_name_characters/up.sql");
    conn.batch_execute(up).await?;
    let rows: Vec<Count> =
        diesel::sql_query("SELECT count(*) AS n FROM tenants WHERE name = 'acme'")
            .load(&mut conn)
            .await?;
    assert_eq!(rows.first().map(|row| row.n), Some(1));
    drop(conn);
    db.drop().await
}

#[tokio::test]
async fn an_unreachable_database_is_unavailable() -> TestResult {
    let pool = db::pool(&DbSettings {
        url: "postgres://nobody:x@127.0.0.1:1/none".to_owned(),
        pool_size: 1,
        connect_timeout: Duration::from_millis(300),
    })?;
    let repo = PgTenantRepository::new(pool);
    assert_eq!(repo.list().await, Err(TenantStoreError::Unavailable));
    Ok(())
}
