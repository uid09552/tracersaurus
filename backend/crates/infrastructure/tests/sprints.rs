//! Project sprint schedule migration and tenant isolation (REQ-SPR-004).

mod common;

use std::time::Duration;

use diesel::{QueryableByName, sql_query, sql_types::BigInt};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind},
    sprints::{SprintError, SprintRepository},
};
use tracersaurus_domain::TenantId;
use tracersaurus_infrastructure::{
    PgSprintRepository,
    db::{self, DbSettings, TenantWork},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const B: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const PROJECT: &str = "11111111-1111-4111-8111-111111111111";

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

#[tokio::test]
async fn schedules_are_tenant_isolated_and_segments_are_checked_at_commit() -> TestResult {
    let database = TestDb::create().await?;
    db::migrate(&database.url).await?;
    let mut owner = database.owner().await?;
    sql_query(format!(
        "INSERT INTO tenants (id, name) VALUES ('{A}', 'tenant-a'), ('{B}', 'tenant-b')"
    ))
    .execute(&mut owner)
    .await?;
    sql_query(format!(
        "INSERT INTO projects (id, tenant_id, name, created_by_kind, created_by_id, created_by_name) \
         VALUES ('{PROJECT}', '{A}', 'shop', 'user', 'user', 'User')"
    ))
    .execute(&mut owner)
    .await?;
    drop(owner);

    let pool = db::pool(&DbSettings {
        url: database.app_url().await?,
        pool_size: 2,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenant_a = TenantId::new(A)?;
    let tenant_b = TenantId::new(B)?;
    db::with_tenant(&pool, &tenant_a, |conn| {
        async move {
            sql_query(format!(
                "INSERT INTO project_sprint_schedules \
                 (tenant_id, project_id, end_exclusive, revision, created_by_kind, created_by_id, created_by_name) \
                 VALUES ('{A}', '{PROJECT}', '2027-02-06', 1, 'user', 'user', 'User')"
            ))
            .execute(conn)
            .await?;
            sql_query(format!(
                "INSERT INTO project_sprint_segments (tenant_id, project_id, start_date, start_number, cycle_weeks) \
                 VALUES ('{A}', '{PROJECT}', '2027-01-06', 4, 3)"
            ))
            .execute(conn)
            .await?;
            Ok(())
        }
        .boxed()
    })
    .await?;

    let count = db::with_tenant(&pool, &tenant_b, |conn| {
        async move {
            sql_query("SELECT count(*) AS n FROM project_sprint_schedules")
                .get_result::<Count>(conn)
                .await
        }
        .boxed()
    })
    .await?;
    assert_eq!(count.n, 0);

    let invalid = db::with_tenant(&pool, &tenant_a, |conn| {
        async move {
            sql_query(format!(
                "INSERT INTO project_sprint_segments (tenant_id, project_id, start_date, start_number, cycle_weeks) \
                 VALUES ('{A}', '{PROJECT}', '2027-01-20', 5, 3)"
            ))
            .execute(conn)
            .await?;
            Ok(())
        }
        .boxed()
    })
    .await;
    assert!(invalid.is_err(), "a mid-sprint segment must fail at commit");

    let repository = PgSprintRepository::new(pool.clone());
    assert_eq!(repository.load(&tenant_b, PROJECT).await, Ok(None));
    let mut writer = database.owner().await?;
    sql_query("BEGIN").execute(&mut writer).await?;
    sql_query(format!(
        "SELECT id FROM projects WHERE id = '{PROJECT}' FOR UPDATE"
    ))
    .execute(&mut writer)
    .await?;
    let mut read = Box::pin(repository.load(&tenant_a, PROJECT));
    let waits_for_writer = tokio::time::timeout(Duration::from_millis(150), &mut read)
        .await
        .is_err();
    sql_query("COMMIT").execute(&mut writer).await?;
    if waits_for_writer {
        read.await.map_err(|error| format!("{error:?}"))?;
    }
    drop(writer);
    let before = repository
        .load(&tenant_a, PROJECT)
        .await
        .map_err(|error| format!("{error:?}"))?
        .ok_or("missing")?;
    let mut extended = before.schedule.clone().ok_or("no schedule")?;
    extended
        .extend("2027-03-06")
        .map_err(|error| format!("{error:?}"))?;
    let actor = Actor {
        kind: ActorKind::User,
        id: "user".into(),
        display_name: "User".into(),
    };
    let updated = repository
        .replace(
            &tenant_a,
            PROJECT,
            before.revision,
            extended.clone(),
            actor.clone(),
        )
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_ne!(before.revision, updated.revision);
    assert_eq!(updated.schedule, Some(extended.clone()));
    assert_eq!(
        repository
            .replace(&tenant_a, PROJECT, before.revision, extended, actor)
            .await,
        Err(SprintError::PreconditionFailed)
    );
    drop(pool);
    database.drop().await?;
    assert!(
        waits_for_writer,
        "reads must wait for a concurrent project writer"
    );
    Ok(())
}
