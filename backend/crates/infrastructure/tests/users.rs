//! Users and the tenant lookup against a real Postgres, as the application
//! role (task T1.5, REQ-AUTH-006, REQ-AUTH-010).

mod common;

use std::{sync::Arc, time::Duration};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{Principal, UserDirectory},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgTenantRepository, PgUserDirectory,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    display_name: String,
    #[diesel(sql_type = Text)]
    role: String,
    #[diesel(sql_type = Text)]
    issuer: String,
    #[diesel(sql_type = diesel::sql_types::Bool)]
    seen_moved: bool,
}

fn principal(
    issuer: &str,
    subject: &str,
    name: &str,
    role: Role,
) -> Result<Principal, Box<dyn std::error::Error>> {
    Ok(Principal {
        issuer: issuer.to_owned(),
        subject: subject.to_owned(),
        display_name: name.to_owned(),
        tenant: TenantName::new("acme")?,
        role,
    })
}

struct Fixture {
    db: TestDb,
    directory: Arc<PgUserDirectory>,
    acme: TenantId,
    globex: TenantId,
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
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
    Ok(Fixture {
        db,
        directory: Arc::new(PgUserDirectory::new(pool)),
        acme,
        globex,
    })
}

async fn rows(f: &Fixture, subject: &str) -> Result<Vec<Row>, Box<dyn std::error::Error>> {
    let mut owner = f.db.owner().await?;
    Ok(sql_query(format!(
        "SELECT display_name, role, issuer, role_seen_at > created_at AS seen_moved \
         FROM users WHERE subject = '{subject}' ORDER BY issuer"
    ))
    .load(&mut owner)
    .await?)
}

#[tokio::test]
async fn finds_tenants_by_name() -> TestResult {
    let f = fixture().await?;
    let found = f.directory.tenant_id(&TenantName::new("acme")?).await;
    assert_eq!(found, Ok(Some(f.acme.clone())));
    assert_eq!(
        f.directory.tenant_id(&TenantName::new("nobody")?).await,
        Ok(None)
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn tenant_lookup_is_exact_for_new_names() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    sql_query("INSERT INTO tenants (name) VALUES ('Acme'), ('org_AbC123')")
        .execute(&mut owner)
        .await?;
    let upper = f.directory.tenant_id(&TenantName::new("Acme")?).await;
    assert!(matches!(upper, Ok(Some(ref id)) if id != &f.acme));
    assert_eq!(
        f.directory.tenant_id(&TenantName::new("org_abc123")?).await,
        Ok(None)
    );
    assert!(
        f.directory
            .tenant_id(&TenantName::new("org_AbC123")?)
            .await
            .map_err(|error| format!("{error:?}"))?
            .is_some()
    );
    drop(owner);
    f.db.drop().await
}

#[tokio::test]
async fn the_first_login_creates_the_user_and_later_ones_reuse_it() -> TestResult {
    let f = fixture().await?;
    let p = principal("https://idp", "alice", "Alice", Role::User)?;
    let first = f
        .directory
        .record_login(&f.acme, &p)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let second = f
        .directory
        .record_login(&f.acme, &p)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(first, second, "the same record");
    assert_eq!(first.len(), 36);
    assert_eq!(rows(&f, "alice").await?.len(), 1);
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn display_name_and_role_follow_the_latest_token() -> TestResult {
    let f = fixture().await?;
    let first = principal("https://idp", "alice", "Alice", Role::User)?;
    f.directory
        .record_login(&f.acme, &first)
        .await
        .map_err(|e| format!("{e:?}"))?;
    tokio::time::sleep(Duration::from_millis(20)).await;
    let later = principal("https://idp", "alice", "Alice B.", Role::Viewer)?;
    f.directory
        .record_login(&f.acme, &later)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let rows = rows(&f, "alice").await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].display_name.as_str(), rows[0].role.as_str()),
        ("Alice B.", "viewer")
    );
    assert!(rows[0].seen_moved, "role_seen_at moved forward");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn the_same_subject_of_another_issuer_or_tenant_is_another_user() -> TestResult {
    let f = fixture().await?;
    let a = principal("https://idp-a", "alice", "Alice", Role::User)?;
    let b = principal("https://idp-b", "alice", "Alice", Role::User)?;
    let id_a = f
        .directory
        .record_login(&f.acme, &a)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let id_b = f
        .directory
        .record_login(&f.acme, &b)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let id_g = f
        .directory
        .record_login(&f.globex, &a)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(id_a != id_b && id_a != id_g && id_b != id_g);
    let rows = rows(&f, "alice").await?;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].issuer, "https://idp-a");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn twenty_concurrent_first_requests_create_one_user() -> TestResult {
    let f = fixture().await?;
    let p = principal("https://idp", "alice", "Alice", Role::User)?;
    let mut tasks = Vec::new();
    for _ in 0..20 {
        let (directory, acme, p) = (f.directory.clone(), f.acme.clone(), p.clone());
        tasks.push(tokio::spawn(async move {
            directory.record_login(&acme, &p).await
        }));
    }
    let mut ids = std::collections::BTreeSet::new();
    for task in tasks {
        ids.insert(task.await?.map_err(|e| format!("{e:?}"))?);
    }
    assert_eq!(ids.len(), 1, "everyone got the same record");
    assert_eq!(rows(&f, "alice").await?.len(), 1);
    f.db.drop().await?;
    Ok(())
}
