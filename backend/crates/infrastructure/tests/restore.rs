//! Backup and restore (task T9.3): a custom-format `pg_dump` restored into a
//! new database carries the data, the row-level security policies and the
//! grants, so the service works on it without a further step.

mod common;

use std::time::{Duration, UNIX_EPOCH};

use diesel::{QueryableByName, sql_query, sql_types::BigInt};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind, ProjectQuery, ProjectRecord, ProjectRepository, SortField},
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
    projects: PgProjectRepository,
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
        projects: PgProjectRepository::new(pool),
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

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

fn run(program: &str, args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let output = std::process::Command::new(program).args(args).output()?;
    if !output.status.success() {
        return Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(())
}

#[tokio::test]
async fn a_dump_restores_into_a_working_database() -> TestResult {
    let f = fixture().await?;
    for name in ["alpha", "beta"] {
        f.projects
            .create(&f.acme, record(name))
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    f.projects
        .create(&f.globex, record("gamma"))
        .await
        .map_err(|e| format!("{e:?}"))?;

    let file = std::env::temp_dir().join(format!("{}.dump", f.db.name));
    let file_name = file.to_str().ok_or("temp path")?;
    run(
        "pg_dump",
        &[
            "--format=custom",
            "--no-owner",
            "--file",
            file_name,
            &f.db.url,
        ],
    )?;

    // The restore target: an empty database on the same server.
    let target = TestDb::create().await?;
    run(
        "pg_restore",
        &[
            "--exit-on-error",
            "--no-owner",
            "--dbname",
            &target.url,
            file_name,
        ],
    )?;
    std::fs::remove_file(&file)?;

    // The data is there, and the migrations are known: migrating again changes nothing.
    let mut owner = target.owner().await?;
    for (table, expected) in [("projects", 3), ("stages", 9), ("tenants", 2)] {
        let count: Count = sql_query(format!("SELECT count(*) AS n FROM {table}"))
            .get_result(&mut owner)
            .await?;
        assert_eq!(count.n, expected, "{table}");
    }
    assert!(db::migrate(&target.url).await?.is_empty());

    // Row-level security came with it: as the application role, a tenant sees its own rows only.
    sql_query(format!(
        "CREATE ROLE app_{0} LOGIN PASSWORD 'test' IN ROLE tracersaurus_app",
        target.name
    ))
    .execute(&mut owner)
    .await?;
    let (_, rest) = target.url.split_once("://").ok_or("url")?;
    let (_, host_and_db) = rest.rsplit_once('@').unwrap_or(("", rest));
    let pool = db::pool(&DbSettings {
        url: format!("postgres://app_{}:test@{host_and_db}", target.name),
        pool_size: 2,
        connect_timeout: Duration::from_secs(2),
    })?;
    let restored = PgProjectRepository::new(pool);
    let all = ProjectQuery {
        q: None,
        name: None,
        labels: vec![],
        archived: false,
        sort: SortField::Name,
        descending: false,
        limit: 50,
        after: None,
    };
    let acme = restored
        .list(&f.acme, &all)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let globex = restored
        .list(&f.globex, &all)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(acme.len(), 2);
    assert_eq!(globex.len(), 1);

    sql_query(format!("DROP ROLE app_{}", target.name))
        .execute(&mut owner)
        .await
        .ok();
    target.drop().await?;
    f.db.drop().await?;
    Ok(())
}
