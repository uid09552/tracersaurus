//! Reads of many items run a number of SQL statements that does not grow with
//! the number of items (#265). Its own test binary: the statement counter is
//! installed for every connection of the process.

mod common;

use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use diesel::{
    QueryableByName,
    connection::{Instrumentation, InstrumentationEvent, set_default_instrumentation},
    sql_query,
    sql_types::Text,
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    acting::acting,
    projects::{Actor, ActorKind, ProjectRepository},
    release_overview::ReleaseOverviewRepository,
    stage_events::StageEventRepository,
    tenants::{NewTenant, TenantRepository},
    trains::{TimelineQuery, TrainRepository},
    versions::VersionRepository,
};
use tracersaurus_domain::TenantName;
use tracersaurus_infrastructure::{
    PgProjectRepository, PgReleaseOverviewRepository, PgStageEventRepository, PgTenantRepository,
    PgTrainRepository, PgVersionRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

static STATEMENTS: AtomicUsize = AtomicUsize::new(0);

fn counter() -> Option<Box<dyn Instrumentation>> {
    Some(Box::new(|event: InstrumentationEvent<'_>| {
        if matches!(event, InstrumentationEvent::StartQuery { .. }) {
            STATEMENTS.fetch_add(1, Ordering::SeqCst);
        }
    }))
}

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

/// How many statements `read` ran.
async fn statements<T, E: std::fmt::Debug>(
    read: impl Future<Output = Result<T, E>>,
) -> Result<(T, usize), Box<dyn std::error::Error>> {
    let before = STATEMENTS.load(Ordering::SeqCst);
    let value = read.await.map_err(|e| format!("{e:?}"))?;
    Ok((value, STATEMENTS.load(Ordering::SeqCst) - before))
}

#[tokio::test]
async fn reads_of_many_items_do_not_run_a_statement_per_item() -> TestResult {
    set_default_instrumentation(counter)?;
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 1,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenant = PgTenantRepository::new(pool.clone())
        .create(&NewTenant {
            name: TenantName::new("trips")?,
            display_name: None,
        })
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    let t = tenant.as_str();
    let actor = "'user', 'u', 'U'";
    let mut owner = db.owner().await?;
    // Ten services with a version each, and three trains of all of them.
    for statement in [
        format!(
            "INSERT INTO projects (tenant_id, name, created_by_kind, created_by_id, created_by_name) \
             VALUES ('{t}', 'shop', {actor})"
        ),
        format!(
            "INSERT INTO services (tenant_id, project_id, name, created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'svc-' || g, {actor} FROM projects p, generate_series(1, 10) g"
        ),
        format!(
            "INSERT INTO service_versions (tenant_id, project_id, service_id, version, sort_parseable, sort_key, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', s.project_id, s.id, '1.0', true, '1.0', {actor} FROM services s"
        ),
        format!(
            "INSERT INTO stages (tenant_id, project_id, name, position, release_of_record, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'prod', 1, true, {actor} FROM projects p"
        ),
        format!(
            "INSERT INTO release_trains (tenant_id, project_id, name, start_date, end_date, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{t}', p.id, 'R' || g, date '2027-01-01', date '2027-01-31', {actor} \
             FROM projects p, generate_series(1, 3) g"
        ),
        format!(
            "INSERT INTO train_members (tenant_id, project_id, train_id, service_version_id, service_id, added_by_kind, added_by_id, added_by_name) \
             SELECT '{t}', r.project_id, r.id, v.id, v.service_id, {actor} FROM release_trains r, service_versions v"
        ),
    ] {
        sql_query(statement).execute(&mut owner).await?;
    }
    let versions: Vec<String> =
        sql_query("SELECT id::text AS id FROM service_versions ORDER BY id")
            .load::<Id>(&mut owner)
            .await?
            .into_iter()
            .map(|row| row.id)
            .collect();
    let trains: Vec<String> = sql_query("SELECT id::text AS id FROM release_trains ORDER BY name")
        .load::<Id>(&mut owner)
        .await?
        .into_iter()
        .map(|row| row.id)
        .collect();

    let events = PgStageEventRepository::new(pool.clone());
    let (one, of_one) = statements(events.overviews(&tenant, &versions[..1])).await?;
    let (all, of_all) = statements(events.overviews(&tenant, &versions)).await?;
    assert_eq!((one.len(), all.len()), (1, 10));
    assert!(all.values().all(|overview| overview.stages.len() == 1));
    assert_eq!(of_all, of_one, "overviews of 10 versions and of 1");

    let overview = PgReleaseOverviewRepository::new(pool.clone());
    let (_, of_one) = statements(overview.heads(&tenant, &versions[..1])).await?;
    let (all, of_all) = statements(overview.heads(&tenant, &versions)).await?;
    assert_eq!(all.len(), 10);
    assert_eq!(of_all, of_one, "release heads of 10 versions and of 1");
    let (_, of_one) = statements(overview.links(&tenant, &versions[..1])).await?;
    let (_, of_all) = statements(overview.links(&tenant, &versions)).await?;
    assert_eq!(of_all, of_one, "release links of 10 versions and of 1");

    let repository = PgVersionRepository::new(pool.clone());
    let (one, of_one) = statements(repository.get_many(&tenant, &versions[..1])).await?;
    let (all, of_all) = statements(repository.get_many(&tenant, &versions)).await?;
    assert_eq!((one.len(), all.len()), (1, 10));
    assert_eq!(of_all, of_one, "10 versions and 1");

    let repository = PgTrainRepository::new(pool.clone());
    let query = |train_id: Option<String>| TimelineQuery {
        from: "2027-01-01".to_owned(),
        to: "2027-01-31".to_owned(),
        project_id: None,
        train_id,
        service_id: None,
        include_archived: false,
        limit: 50,
    };
    let (one, of_one) =
        statements(repository.timeline(&tenant, &query(Some(trains[0].clone())))).await?;
    let (all, of_all) = statements(repository.timeline(&tenant, &query(None))).await?;
    assert_eq!((one.len(), all.len()), (1, 3));
    assert!(all.iter().all(|row| row.member_ids.len() == 10));
    assert_eq!(of_all, of_one, "the timeline of 3 trains and of 1");

    // #269: the settings of a transaction are one statement, so reading a
    // project is: the pool's check, BEGIN, the settings, the query, COMMIT.
    let projects = PgProjectRepository::new(pool.clone());
    let project: Vec<Id> = sql_query("SELECT id::text AS id FROM projects")
        .load(&mut owner)
        .await?;
    let id = &project.first().ok_or("no project")?.id;
    let reader = Actor {
        kind: ActorKind::User,
        id: "u".to_owned(),
        display_name: "U".to_owned(),
    };
    for (who, read) in [
        (
            "an actor",
            acting(reader, statements(projects.get(&tenant, id))).await?,
        ),
        ("no actor", statements(projects.get(&tenant, id)).await?),
    ] {
        assert!(read.0.is_some(), "{who}");
        assert_eq!(read.1, 5, "{who}");
    }

    drop(owner);
    db.drop().await
}
