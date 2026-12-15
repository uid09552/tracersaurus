//! Quota usage counts against a real Postgres, as the application role
//! (task T1.15): counts are per tenant and follow the rows.

mod common;

use std::time::{Duration, UNIX_EPOCH};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    quotas::{QuotaUsage, Resource},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgQuotaUsage, PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    projects: PgProjectRepository,
    usage: PgQuotaUsage,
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
        projects: PgProjectRepository::new(pool.clone()),
        usage: PgQuotaUsage::new(pool),
        acme,
        globex,
    })
}

fn record(name: &str) -> ProjectRecord {
    ProjectRecord {
        name: name.to_owned(),
        description: Some("A project".to_owned()),
        labels: vec!["payments".to_owned(), "web".to_owned()],
        stages: vec!["dev".to_owned(), "qa".to_owned(), "prod".to_owned()],
        actor: Actor {
            kind: ActorKind::User,
            id: "u-1".to_owned(),
            display_name: "Release Manager".to_owned(),
        },
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_000_123_456),
    }
}

#[tokio::test]
async fn counts_follow_the_rows_of_one_tenant() -> TestResult {
    let f = fixture().await?;
    assert_eq!(f.usage.used(&f.acme, Resource::Projects).await, Ok(0));
    f.projects
        .create(&f.acme, record("alpha"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.projects
        .create(&f.acme, record("beta"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.projects
        .create(&f.globex, record("gamma"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(f.usage.used(&f.acme, Resource::Projects).await, Ok(2));
    assert_eq!(f.usage.used(&f.globex, Resource::Projects).await, Ok(1));
    for resource in [Resource::Services, Resource::Sboms, Resource::SbomBytes] {
        assert_eq!(f.usage.used(&f.acme, resource).await, Ok(0), "{resource:?}");
    }
    let mut owner = f.db.owner().await?;
    for (tenant, content) in [(&f.acme, "aaaa"), (&f.acme, "bbbbbb"), (&f.globex, "c")] {
        sql_query(format!(
            "INSERT INTO sbom_files (tenant_id, content, media_type) \
             VALUES ('{}', '{content}'::bytea, 'application/spdx+json')",
            tenant.as_str()
        ))
        .execute(&mut owner)
        .await?;
    }
    assert_eq!(f.usage.used(&f.acme, Resource::SbomBytes).await, Ok(10));
    assert_eq!(f.usage.used(&f.globex, Resource::SbomBytes).await, Ok(1));
    f.db.drop().await?;
    Ok(())
}
