//! Packages against a real Postgres, as the application role (task T6.1,
//! REQ-PURL-001, REQ-PURL-002): one row per key and tenant, the fallback key,
//! the schema's own consistency check, and tenant isolation.

mod common;

use std::time::Duration;

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    packages::{PackageRepository, Packages},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgPackageRepository, PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    key: String,
    #[diesel(sql_type = Text)]
    tenant: String,
}

async fn fixture() -> Result<(TestDb, Packages, TenantId, TenantId), Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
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
    let repo: std::sync::Arc<dyn PackageRepository> =
        std::sync::Arc::new(PgPackageRepository::new(pool));
    Ok((db, Packages::new(repo), acme, globex))
}

async fn rows(db: &TestDb) -> Result<Vec<Row>, Box<dyn std::error::Error>> {
    let mut owner = db.owner().await?;
    Ok(
        sql_query("SELECT key, tenant_id::text AS tenant FROM packages ORDER BY key, tenant_id")
            .load(&mut owner)
            .await?,
    )
}

#[tokio::test]
async fn purls_that_differ_only_in_qualifiers_are_one_row() -> TestResult {
    let (db, packages, acme, _) = fixture().await?;
    let a = packages
        .register(
            &acme,
            Some("pkg:npm/lodash@4.17.21?package-id=abc"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    let b = packages
        .register(
            &acme,
            Some("pkg:NPM/lodash@4.17.21?x=1"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    assert_eq!(a.id, b.id);
    assert_eq!(rows(&db).await?.len(), 1);
    db.drop().await
}

#[tokio::test]
async fn concurrent_registrations_of_one_key_make_one_row() -> TestResult {
    let (db, packages, acme, _) = fixture().await?;
    let calls = (0..8).map(|_| {
        let packages = packages.clone();
        let acme = acme.clone();
        tokio::spawn(async move {
            packages
                .register(
                    &acme,
                    Some("pkg:cargo/serde@1.0.0"),
                    "library",
                    "serde",
                    "1.0.0",
                )
                .await
        })
    });
    let mut ids = std::collections::BTreeSet::new();
    for call in calls {
        ids.insert(call.await??.id);
    }
    assert_eq!(ids.len(), 1);
    assert_eq!(rows(&db).await?.len(), 1);
    db.drop().await
}

#[tokio::test]
async fn the_same_purl_in_two_tenants_is_two_rows_and_each_sees_only_its_own() -> TestResult {
    let (db, packages, acme, globex) = fixture().await?;
    let a = packages
        .register(
            &acme,
            Some("pkg:npm/lodash@4.17.21"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    let b = packages
        .register(
            &globex,
            Some("pkg:npm/lodash@4.17.21"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    assert_ne!(a.id, b.id);
    let all = rows(&db).await?;
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|r| r.key == "pkg:npm/lodash@4.17.21"));
    assert_ne!(all[0].tenant, all[1].tenant);
    db.drop().await
}

#[tokio::test]
async fn a_component_without_a_purl_gets_the_fallback_key_and_is_flagged() -> TestResult {
    let (db, packages, acme, _) = fixture().await?;
    let a = packages
        .register(&acme, None, "library", "left-pad", "1.3.0")
        .await?;
    let b = packages
        .register(&acme, None, "library", "left-pad", "1.3.0")
        .await?;
    assert_eq!(a.id, b.id);
    let mut owner = db.owner().await?;
    #[derive(QueryableByName)]
    struct Flag {
        #[diesel(sql_type = Text)]
        key: String,
        #[diesel(sql_type = diesel::sql_types::Bool)]
        missing: bool,
    }
    let flags: Vec<Flag> = sql_query("SELECT key, purl_missing AS missing FROM packages")
        .load(&mut owner)
        .await?;
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].key, "nopurl:library/left-pad@1.3.0");
    assert!(flags[0].missing);
    db.drop().await
}

#[tokio::test]
async fn the_schema_refuses_a_purl_flag_that_contradicts_the_purl() -> TestResult {
    let (db, _, acme, _) = fixture().await?;
    let mut owner = db.owner().await?;
    let inserted = sql_query(format!(
        "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name) \
         VALUES ('{}', 'k', NULL, false, 'library', 'k')",
        acme.as_str()
    ))
    .execute(&mut owner)
    .await;
    assert!(inserted.is_err());
    db.drop().await
}
