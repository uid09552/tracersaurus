//! Stages against a real Postgres, as the application role (task T3.1,
//! REQ-STAGE-001 to 007), including callers that race for the same project.

mod common;

use std::time::{Duration, UNIX_EPOCH};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use tokio::task::JoinSet;
use tracersaurus_application::{
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    stages::{StageChange, StageError, StageItem, StageRepository},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgStageRepository, PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    stages: PgStageRepository,
    acme: TenantId,
    globex: TenantId,
    project: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

fn at(micros: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_micros(1_800_000_000_000_000 + micros)
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 16,
        connect_timeout: Duration::from_secs(5),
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
    let projects = PgProjectRepository::new(pool.clone());
    let created = projects
        .create(
            &acme,
            ProjectRecord {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: vec!["dev".to_owned(), "qa".to_owned(), "prod".to_owned()],
                actor: actor(),
                at: at(0),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(Fixture {
        db,
        stages: PgStageRepository::new(pool),
        acme,
        globex,
        project: created.project.id,
    })
}

async fn list(f: &Fixture, archived: bool) -> Result<Vec<StageItem>, Box<dyn std::error::Error>> {
    Ok(f.stages
        .list(&f.acme, &f.project, archived)
        .await
        .map_err(|e| format!("{e:?}"))?)
}

fn names(items: &[StageItem]) -> Vec<&str> {
    items.iter().map(|s| s.name.as_str()).collect()
}

/// Runs the calls at the same time, as separate tasks, and returns their results.
async fn together<T: Send + 'static>(
    calls: Vec<impl std::future::Future<Output = T> + Send + 'static>,
) -> Vec<T> {
    let mut set = JoinSet::new();
    for call in calls {
        set.spawn(call);
    }
    let mut out = Vec::new();
    while let Some(done) = set.join_next().await {
        out.extend(done);
    }
    out
}

fn flag() -> StageChange {
    StageChange {
        release_of_record: Some(true),
        ..StageChange::default()
    }
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = Text)]
    n: String,
}

async fn count(f: &Fixture, condition: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut owner = f.db.owner().await?;
    let rows: Vec<Count> = sql_query(format!(
        "SELECT count(*)::text AS n FROM stages WHERE {condition}"
    ))
    .load(&mut owner)
    .await?;
    Ok(rows.into_iter().next().ok_or("no row")?.n)
}

#[tokio::test]
async fn stages_are_listed_added_renamed_and_archived() -> TestResult {
    let f = fixture().await?;
    let items = list(&f, false).await?;
    assert_eq!(names(&items), ["dev", "qa", "prod"]);
    assert_eq!(
        items
            .iter()
            .map(|s| s.release_of_record)
            .collect::<Vec<_>>(),
        [false, false, true]
    );
    assert_eq!(items[0].created_by.display_name, "Release Manager");

    let canary = f
        .stages
        .create(&f.acme, &f.project, "canary", actor(), at(1))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((canary.position, canary.release_of_record), (3, false));
    assert_eq!(
        f.stages
            .create(&f.acme, &f.project, "QA", actor(), at(2))
            .await,
        Err(StageError::Conflict(
            "a stage with this name already exists"
        ))
    );

    let rename = StageChange {
        name: Some("test".to_owned()),
        ..StageChange::default()
    };
    let qa = f
        .stages
        .update(&f.acme, &f.project, &items[1].id, rename, at(3))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (qa.id.as_str(), qa.name.as_str()),
        (items[1].id.as_str(), "test")
    );
    assert_eq!(qa.updated_at, Some(at(3)));

    let archive = StageChange {
        archived: Some(true),
        ..StageChange::default()
    };
    f.stages
        .update(&f.acme, &f.project, &canary.id, archive, at(4))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(names(&list(&f, false).await?), ["dev", "test", "prod"]);
    assert_eq!(
        names(&list(&f, true).await?),
        ["dev", "test", "prod", "canary"]
    );
    // The name of an archived stage is free again.
    assert!(
        f.stages
            .create(&f.acme, &f.project, "canary", actor(), at(5))
            .await
            .is_ok()
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn the_flag_moves_and_the_flagged_stage_stays_active() -> TestResult {
    let f = fixture().await?;
    let items = list(&f, false).await?;
    let archive = StageChange {
        archived: Some(true),
        ..StageChange::default()
    };
    assert!(matches!(
        f.stages
            .update(&f.acme, &f.project, &items[2].id, archive.clone(), at(1))
            .await,
        Err(StageError::Conflict(_))
    ));
    let moved = f
        .stages
        .update(&f.acme, &f.project, &items[1].id, flag(), at(2))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(moved.release_of_record);
    let after = list(&f, false).await?;
    assert_eq!(
        after
            .iter()
            .filter(|s| s.release_of_record)
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["qa"]
    );
    assert!(
        f.stages
            .update(&f.acme, &f.project, &items[2].id, archive, at(3))
            .await
            .is_ok()
    );
    assert_eq!(count(&f, "release_of_record").await?, "1");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn concurrent_flag_moves_leave_exactly_one_flagged_stage() -> TestResult {
    let f = fixture().await?;
    let mut ids = Vec::new();
    for i in 0..9 {
        let s = f
            .stages
            .create(&f.acme, &f.project, &format!("s{i}"), actor(), at(i))
            .await
            .map_err(|e| format!("{e:?}"))?;
        ids.push(s.id);
    }
    let moves = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let (stages, tenant, project, id) = (
                f.stages.clone(),
                f.acme.clone(),
                f.project.clone(),
                id.clone(),
            );
            async move {
                stages
                    .update(&tenant, &project, &id, flag(), at(100 + i as u64))
                    .await
            }
        })
        .collect();
    for result in together(moves).await {
        result.map_err(|e| format!("{e:?}"))?;
    }
    assert_eq!(count(&f, "release_of_record").await?, "1");
    assert_eq!(count(&f, "release_of_record AND NOT archived").await?, "1");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn concurrent_adds_stop_at_twenty_active_stages() -> TestResult {
    let f = fixture().await?;
    let adds = (0..30)
        .map(|i| {
            let (stages, tenant, project) = (f.stages.clone(), f.acme.clone(), f.project.clone());
            async move {
                stages
                    .create(&tenant, &project, &format!("n{i}"), actor(), at(i))
                    .await
            }
        })
        .collect();
    let results = together(adds).await;
    let ok = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(ok, 17, "{results:?}");
    assert!(
        results
            .iter()
            .filter(|r| r.is_err())
            .all(|r| matches!(r, Err(StageError::Invalid(_))))
    );
    assert_eq!(count(&f, "NOT archived").await?, "20");
    // No two active stages share a position.
    assert_eq!(count(&f, "NOT archived AND position >= 20").await?, "0");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn reorder_sets_the_whole_order_or_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let ids: Vec<String> = list(&f, false).await?.into_iter().map(|s| s.id).collect();
    let order = vec![ids[2].clone(), ids[0].clone(), ids[1].clone()];
    let done = f
        .stages
        .reorder(&f.acme, &f.project, order, at(1))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(names(&done), ["prod", "dev", "qa"]);
    assert_eq!(names(&list(&f, false).await?), ["prod", "dev", "qa"]);
    for bad in [
        vec![ids[0].clone()],
        vec![
            ids[0].clone(),
            ids[0].clone(),
            ids[1].clone(),
            ids[2].clone(),
        ],
    ] {
        assert!(matches!(
            f.stages.reorder(&f.acme, &f.project, bad, at(2)).await,
            Err(StageError::Invalid(_))
        ));
    }
    assert_eq!(names(&list(&f, false).await?), ["prod", "dev", "qa"]);
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let items = list(&f, false).await?;
    assert_eq!(
        f.stages.list(&f.globex, &f.project, false).await,
        Err(StageError::NotFound)
    );
    assert_eq!(
        f.stages
            .create(&f.globex, &f.project, "x", actor(), at(1))
            .await,
        Err(StageError::NotFound)
    );
    let rename = StageChange {
        name: Some("x".to_owned()),
        ..StageChange::default()
    };
    assert_eq!(
        f.stages
            .update(&f.globex, &f.project, &items[0].id, rename, at(2))
            .await,
        Err(StageError::NotFound)
    );
    let ids: Vec<String> = items.iter().map(|s| s.id.clone()).collect();
    assert_eq!(
        f.stages.reorder(&f.globex, &f.project, ids, at(3)).await,
        Err(StageError::NotFound)
    );
    assert_eq!(names(&list(&f, false).await?), ["dev", "qa", "prod"]);
    f.db.drop().await?;
    Ok(())
}
