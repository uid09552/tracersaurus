//! Stage events against a real Postgres, as the application role (task T4.2,
//! REQ-EVT-001 to 010): storage and derived status, the idempotency key, the
//! one live release per version and stage under concurrent writers, the
//! append-only tables and tenant isolation by row-level security.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::{QueryableByName, sql_query, sql_types::BigInt};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    stage_events::{NewStageEvent, StageEventError, StageEventRepository, StageEvents},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{EventKind, Role, StageState, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgServiceRepository, PgStageEventRepository, PgTenantRepository,
    PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    app_url: String,
    repository: PgStageEventRepository,
    events: StageEvents,
    acme: AuthContext,
    globex: AuthContext,
    version: String,
    dev: String,
    prod: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: tenant,
        tenant: TenantName::new(name)?,
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    })
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let app_url = db.app_url().await?;
    let pool = db::pool(&DbSettings {
        url: app_url.clone(),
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
    let at = UNIX_EPOCH + Duration::from_micros(1_800_000_000_000_000);
    let created = PgProjectRepository::new(pool.clone())
        .create(
            &acme,
            ProjectRecord {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: vec!["dev".to_owned(), "prod".to_owned()],
                actor: actor(),
                at,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let stage = |name: &str| -> Result<String, Box<dyn std::error::Error>> {
        Ok(created
            .stages
            .iter()
            .find(|s| s.name == name)
            .ok_or("stage missing")?
            .id
            .clone())
    };
    let (dev, prod) = (stage("dev")?, stage("prod")?);
    let service = PgServiceRepository::new(pool.clone())
        .create(
            &acme,
            ServiceRecord {
                project_id: created.project.id.clone(),
                name: "orders".to_owned(),
                description: None,
                purl: None,
                tags: BTreeMap::new(),
                version_rule: None,
                actor: actor(),
                at,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    let version = PgVersionRepository::new(pool.clone())
        .create(
            &acme,
            VersionRecord {
                service_id: service,
                version: "1.0.0".to_owned(),
                sort: sort_key("1.0.0"),
                release_notes: None,
                tags: BTreeMap::new(),
                actor: actor(),
                at,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    let repository = PgStageEventRepository::new(pool);
    Ok(Fixture {
        db,
        app_url,
        events: StageEvents::new(
            Arc::new(repository.clone()),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000))),
            Arc::new(TracingAuditLog),
        ),
        repository,
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        version,
        dev,
        prod,
    })
}

fn released(stage: &str, at: Option<&str>) -> NewStageEvent {
    NewStageEvent {
        stage_id: stage.to_owned(),
        kind: EventKind::Released,
        planned_date: None,
        actual_at: at.map(str::to_owned),
        reason: None,
        supersedes: None,
    }
}

fn planned(stage: &str, date: &str) -> NewStageEvent {
    NewStageEvent {
        kind: EventKind::Planned,
        planned_date: Some(date.to_owned()),
        ..released(stage, None)
    }
}

#[tokio::test]
async fn events_are_stored_listed_oldest_first_and_give_the_status() -> TestResult {
    let f = fixture().await?;
    f.events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000001"),
            planned(&f.dev, "2026-12-01"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let first = f
        .events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000002"),
            released(&f.prod, Some("2026-12-05T08:00:00.123456Z")),
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .event;
    assert_eq!(
        first.actual_at,
        Some(UNIX_EPOCH + Duration::from_micros(1_796_457_600_123_456))
    );
    let all = f
        .events
        .list(&f.acme, &f.version, None, None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].planned_date.as_deref(), Some("2026-12-01"));
    assert!(all[0].recorded_at < all[1].recorded_at);
    let only_prod = f
        .events
        .list(&f.acme, &f.version, Some(&f.prod), None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(only_prod.len(), 1);
    let cursor = (all[0].sort_key(), all[0].id.clone());
    let page = f
        .events
        .list(&f.acme, &f.version, None, Some(cursor), 1)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, all[1].id);
    let (status, released_at) = f
        .events
        .status(&f.acme, &f.version)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let states: Vec<_> = status.iter().map(|s| s.state).collect();
    assert_eq!(states, [StageState::Planned, StageState::Released]);
    assert_eq!(released_at, first.actual_at);
    f.db.drop().await
}

#[tokio::test]
async fn many_overviews_in_one_read_match_the_single_ones() -> TestResult {
    let f = fixture().await?;
    f.events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000001"),
            planned(&f.dev, "2026-12-01"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let ids = [
        f.version.clone(),
        "00000000-0000-4000-8000-0000000000ff".to_owned(),
    ];
    let mut many = f
        .repository
        .overviews(&f.acme.tenant_id, &ids)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let single = f
        .repository
        .overview(&f.acme.tenant_id, &f.version)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(many.remove(&f.version), single);
    assert!(many.is_empty(), "an unknown version is left out");
    f.db.drop().await
}

#[tokio::test]
async fn a_correction_supersedes_and_the_history_keeps_both() -> TestResult {
    let f = fixture().await?;
    let first = f
        .events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000001"),
            released(&f.prod, Some("2026-12-05T08:00:00Z")),
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .event;
    let mut correction = released(&f.prod, Some("2026-12-05T07:00:00Z"));
    correction.supersedes = Some(first.id.clone());
    correction.reason = Some("wrong time".to_owned());
    let second = f
        .events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000002"),
            correction.clone(),
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .event;
    let all = f
        .events
        .list(&f.acme, &f.version, None, None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(all[0].superseded_by.as_deref(), Some(second.id.as_str()));
    assert_eq!(all[1].supersedes.as_deref(), Some(first.id.as_str()));
    // The same event cannot be corrected twice.
    let again = f
        .events
        .record(&f.acme, &f.version, Some("key-00000003"), correction)
        .await
        .err();
    assert!(matches!(again, Some(StageEventError::Conflict(_))));
    f.db.drop().await
}

#[tokio::test]
async fn the_same_key_replays_and_another_request_conflicts() -> TestResult {
    let f = fixture().await?;
    let input = planned(&f.dev, "2026-12-01");
    let first = f
        .events
        .record(&f.acme, &f.version, Some("key-00000001"), input.clone())
        .await
        .map_err(|e| format!("{e:?}"))?;
    let again = f
        .events
        .record(&f.acme, &f.version, Some("key-00000001"), input)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(again.replayed);
    assert_eq!(again.event, first.event);
    let other = f
        .events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000001"),
            planned(&f.dev, "2026-12-02"),
        )
        .await
        .err();
    assert!(matches!(other, Some(StageEventError::Conflict(_))));
    let all = f
        .events
        .list(&f.acme, &f.version, None, None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(all.len(), 1);
    f.db.drop().await
}

#[tokio::test]
async fn concurrent_releases_leave_exactly_one_live_release() -> TestResult {
    let f = fixture().await?;
    let mut calls = Vec::new();
    for n in 0..8 {
        let events = &f.events;
        let (who, version, prod) = (&f.acme, &f.version, &f.prod);
        calls.push(async move {
            events
                .record(
                    who,
                    version,
                    Some(&format!("key-{n:08}")),
                    released(prod, Some(&format!("2026-12-05T08:00:0{n}Z"))),
                )
                .await
        });
    }
    let results = join_all(calls).await;
    let won = results.iter().filter(|r| r.is_ok()).count();
    let conflicts = results
        .iter()
        .filter(|r| matches!(r, Err(StageEventError::Conflict(_))))
        .count();
    assert_eq!((won, conflicts), (1, 7), "{results:?}");
    let all = f
        .events
        .list(&f.acme, &f.version, None, None, 20)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(all.len(), 1);
    f.db.drop().await
}

/// Runs the futures at the same time on the test's task.
async fn join_all<T, F: std::future::Future<Output = T>>(calls: Vec<F>) -> Vec<T> {
    let mut out = Vec::new();
    let mut pinned: Vec<std::pin::Pin<Box<F>>> = calls.into_iter().map(Box::pin).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (i, call) in pinned.iter_mut().enumerate() {
            if out.len() <= i {
                out.resize_with(i + 1, || None);
            }
            if out[i].is_none() {
                match call.as_mut().poll(cx) {
                    std::task::Poll::Ready(value) => out[i] = Some(value),
                    std::task::Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    out.into_iter().flatten().collect()
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

#[tokio::test]
async fn the_application_role_cannot_change_or_delete_events() -> TestResult {
    let f = fixture().await?;
    f.events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000001"),
            planned(&f.dev, "2026-12-01"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut app = AsyncPgConnection::establish(&f.app_url).await?;
    for statement in [
        "UPDATE stage_events SET reason = 'x'",
        "DELETE FROM stage_events",
        "UPDATE stage_event_keys SET request = 'x'",
        "DELETE FROM stage_event_keys",
    ] {
        assert!(
            sql_query(statement).execute(&mut app).await.is_err(),
            "{statement}"
        );
    }
    let mut owner = f.db.owner().await?;
    let rows: Vec<Count> = sql_query("SELECT count(*) AS n FROM stage_events")
        .load(&mut owner)
        .await?;
    assert_eq!(rows[0].n, 1);
    f.db.drop().await
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    f.events
        .record(
            &f.acme,
            &f.version,
            Some("key-00000001"),
            planned(&f.dev, "2026-12-01"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let record = f
        .events
        .record(
            &f.globex,
            &f.version,
            Some("key-00000001"),
            planned(&f.dev, "2026-12-01"),
        )
        .await
        .err();
    assert_eq!(record, Some(StageEventError::NotFound));
    let list = f
        .events
        .list(&f.globex, &f.version, None, None, 10)
        .await
        .err();
    assert_eq!(list, Some(StageEventError::NotFound));
    let status = f.events.status(&f.globex, &f.version).await.err();
    assert_eq!(status, Some(StageEventError::NotFound));
    assert!(
        f.repository
            .overview(&f.globex.tenant_id, &f.version)
            .await
            .map_err(|e| format!("{e:?}"))?
            .is_none()
    );
    let many = f
        .repository
        .overviews(&f.globex.tenant_id, std::slice::from_ref(&f.version))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(many.is_empty(), "another tenant's version is left out");
    f.db.drop().await
}

#[derive(QueryableByName)]
struct Stored {
    #[diesel(sql_type = diesel::sql_types::Text)]
    cell: String,
}

/// What `stage_status` holds for the version, as `stage=state` pairs by stage.
async fn stored(f: &Fixture) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut owner = f.db.owner().await?;
    let rows: Vec<Stored> = sql_query(format!(
        "SELECT stage_id::text || '=' || state || coalesce('@' || planned_date::text, '') AS cell \
         FROM stage_status WHERE service_version_id = '{}' ORDER BY 1",
        f.version
    ))
    .load(&mut owner)
    .await?;
    Ok(rows.into_iter().map(|r| r.cell).collect())
}

/// The same, as the domain derives it from the events.
async fn derived(f: &Fixture) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let (status, _) = f
        .events
        .status(&f.acme, &f.version)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut cells: Vec<String> = status
        .iter()
        .filter_map(|s| {
            let state = match s.state {
                StageState::NotPlanned => return None,
                StageState::Planned => "planned",
                StageState::Released => "released",
                StageState::Skipped => "skipped",
            };
            let date = s.planned_date.as_ref().map(|d| format!("@{d}"));
            Some(format!(
                "{}={state}{}",
                s.stage_id,
                date.unwrap_or_default()
            ))
        })
        .collect();
    cells.sort();
    Ok(cells)
}

#[tokio::test]
async fn the_stored_stage_status_follows_the_derivation_rules() -> TestResult {
    let f = fixture().await?;
    let steps = [
        planned(&f.dev, "2026-12-01"),
        planned(&f.dev, "2026-12-09"),
        planned(&f.prod, "2026-12-20"),
        released(&f.dev, Some("2026-12-05T08:00:00Z")),
        planned(&f.dev, "2026-12-30"),
    ];
    let mut release = String::new();
    for (n, step) in steps.into_iter().enumerate() {
        let is_release = step.kind == EventKind::Released;
        let recorded = f
            .events
            .record(&f.acme, &f.version, Some(&format!("key-0000001{n}")), step)
            .await
            .map_err(|e| format!("{e:?}"))?;
        if is_release {
            release = recorded.event.id;
        }
        assert_eq!(stored(&f).await?, derived(&f).await?, "after step {n}");
    }
    // Correcting the release into a plan takes the release back.
    let mut correction = planned(&f.dev, "2027-01-15");
    correction.supersedes = Some(release);
    correction.reason = Some("not out yet".to_owned());
    f.events
        .record(&f.acme, &f.version, Some("key-00000020"), correction)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        stored(&f).await?,
        derived(&f).await?,
        "after the correction"
    );
    assert_eq!(stored(&f).await?.len(), 2);
    f.db.drop().await
}
