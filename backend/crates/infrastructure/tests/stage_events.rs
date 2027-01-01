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
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl, SimpleAsyncConnection};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependents::DependentRepository,
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    stage_events::{NewStageEvent, StageEventError, StageEventRepository, StageEvents},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{
    EventFacts, EventKind, Role, StageState, TenantId, TenantName, alternates, publications,
    sort_key, unix_micros,
};
use tracersaurus_infrastructure::{
    PgDependentRepository, PgProjectRepository, PgServiceRepository, PgStageEventRepository,
    PgTenantRepository, PgVersionRepository, TracingAuditLog,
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
    fixture_owned_by(None).await
}

/// `owner` is the URL that migrates, for a test that needs an ordinary owner.
async fn fixture_owned_by(owner: Option<TestDb>) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (db, owner_url) = match owner {
        Some(db) => {
            let url = ordinary_owner(&db).await?;
            (db, url)
        }
        None => {
            let db = TestDb::create().await?;
            let url = db.url.clone();
            (db, url)
        }
    };
    db::migrate(&owner_url).await?;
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

/// Makes an ordinary role the owner of the database, as in production: the
/// other tests migrate as a superuser, whom row-level security never binds.
async fn ordinary_owner(db: &TestDb) -> Result<String, Box<dyn std::error::Error>> {
    let role = format!("owner_{}", db.name);
    db.owner()
        .await?
        .batch_execute(&format!(
            "CREATE ROLE {role} LOGIN PASSWORD 'test' NOSUPERUSER CREATEROLE;
             ALTER DATABASE {} OWNER TO {role};",
            db.name
        ))
        .await?;
    let (_, host_and_db) = db.url.rsplit_once('@').ok_or("no user in the URL")?;
    Ok(format!("postgres://{role}:test@{host_and_db}"))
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

// ---- rollbacks (REQ-EVT-011 to 013) ----

fn rolled_back(stage: &str, at: Option<&str>) -> NewStageEvent {
    NewStageEvent {
        kind: EventKind::RolledBack,
        reason: Some("checkout errors".to_owned()),
        ..released(stage, at)
    }
}

impl Fixture {
    async fn put(&self, n: usize, event: NewStageEvent) -> Result<String, StageEventError> {
        self.events
            .record(
                &self.acme,
                &self.version,
                Some(&format!("rollback-{n:08}")),
                event,
            )
            .await
            .map(|r| r.event.id)
    }
}

async fn cells(
    conn: &mut AsyncPgConnection,
    query: String,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let rows: Vec<Stored> = sql_query(query).load(conn).await?;
    Ok(rows.into_iter().map(|r| r.cell).collect())
}

/// `stage released-at rolled-back-at` of every stored publication.
async fn stored_publications(
    conn: &mut AsyncPgConnection,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    cells(
        conn,
        "SELECT stage_id::text || ' ' || (extract(epoch from released_at) * 1000000)::bigint \
           || ' ' || coalesce((extract(epoch from rolled_back_at) * 1000000)::bigint::text, '-') \
           AS cell FROM stage_publications ORDER BY 1"
            .to_owned(),
    )
    .await
}

/// The publications and the newest releases, as the domain derives them.
async fn derived_publications(
    f: &Fixture,
) -> Result<(Vec<String>, Vec<String>), Box<dyn std::error::Error>> {
    let history = f
        .events
        .list(&f.acme, &f.version, None, None, 1000)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let (mut periods, mut newest) = (Vec::new(), Vec::new());
    for stage in [&f.dev, &f.prod] {
        let facts: Vec<EventFacts> = history
            .iter()
            .filter(|e| &e.stage_id == stage)
            .map(|e| EventFacts {
                kind: e.kind,
                planned_date: e.planned_date.clone(),
                actual_at: e.actual_at,
                recorded_at: e.recorded_at,
                superseded: e.superseded_by.is_some(),
            })
            .collect();
        assert!(alternates(&facts), "{facts:?}");
        let found = publications(&facts);
        for p in &found {
            periods.push(format!(
                "{stage} {} {}",
                unix_micros(p.released_at),
                p.rolled_back_at
                    .map_or("-".to_owned(), |at| unix_micros(at).to_string())
            ));
        }
        if let Some(last) = found.last() {
            newest.push(format!("{stage} {}", unix_micros(last.released_at)));
        }
    }
    periods.sort();
    newest.sort();
    Ok((periods, newest))
}

#[tokio::test]
async fn the_stored_publications_follow_the_domain_for_random_histories() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    // A fixed seed: the same histories on every run.
    let mut seed = 0x5eed_u64;
    let mut pick = move |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        usize::try_from(seed >> 33).unwrap_or_default() % n
    };
    let (mut ids, mut rollbacks, mut corrections) = (Vec::new(), 0, 0);
    for n in 0..1500 {
        let stage = if pick(4) == 0 { &f.dev } else { &f.prod };
        // Few times, so that equal ones happen.
        let at = format!("2027-01-0{}T08:00:00Z", 1 + pick(6));
        // Without a time it is the server's, later than all the fixed ones.
        let at = (pick(3) > 0).then_some(at.as_str());
        let mut event = match pick(8) {
            0..=2 => released(stage, at),
            3..=6 => rolled_back(stage, at),
            _ => planned(stage, "2027-02-01"),
        };
        if !ids.is_empty() && pick(3) == 0 {
            // Mostly a recent event, which is more often still live.
            let back = pick(ids.len().min(4));
            event.supersedes = ids.get(ids.len() - 1 - back).cloned();
            event.reason = Some("correction".to_owned());
        }
        let (kind, corrects) = (event.kind, event.supersedes.is_some());
        let Ok(id) = f.put(n, event).await else {
            continue;
        };
        ids.push(id);
        rollbacks += usize::from(kind == EventKind::RolledBack);
        corrections += usize::from(corrects);
        let (periods, newest) = derived_publications(&f).await?;
        assert_eq!(stored_publications(&mut owner).await?, periods, "after {n}");
        let released = cells(
            &mut owner,
            "SELECT stage_id::text || ' ' || (extract(epoch from actual_at) * 1000000)::bigint \
               AS cell FROM stage_status WHERE state = 'released' ORDER BY 1"
                .to_owned(),
        )
        .await?;
        assert_eq!(released, newest, "after {n}");
    }
    assert!(
        rollbacks > 20 && corrections > 10,
        "{rollbacks} {corrections}"
    );
    // Archiving the version is copied to both derived tables.
    sql_query("UPDATE service_versions SET archived = true")
        .execute(&mut owner)
        .await?;
    let rows: Vec<Count> = sql_query(
        "SELECT (SELECT count(*) FROM stage_publications WHERE NOT archived) \
              + (SELECT count(*) FROM stage_status WHERE NOT archived) AS n",
    )
    .load(&mut owner)
    .await?;
    assert_eq!(rows[0].n, 0);
    f.db.drop().await
}

#[tokio::test]
async fn concurrent_rollbacks_leave_exactly_one() -> TestResult {
    let f = fixture().await?;
    f.put(0, released(&f.prod, Some("2027-01-05T08:00:00Z")))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let calls: Vec<_> = (1..9)
        .map(|n| f.put(n, rolled_back(&f.prod, None)))
        .collect();
    let results = join_all(calls).await;
    let won = results.iter().filter(|r| r.is_ok()).count();
    let conflicts = results
        .iter()
        .filter(|r| matches!(r, Err(StageEventError::Conflict(_))))
        .count();
    assert_eq!((won, conflicts), (1, 7), "{results:?}");
    let mut owner = f.db.owner().await?;
    assert_eq!(stored_publications(&mut owner).await?.len(), 1);
    f.db.drop().await
}

#[tokio::test]
async fn the_database_refuses_an_incomplete_rollback() -> TestResult {
    let f = fixture().await?;
    f.put(0, released(&f.prod, Some("2027-01-05T08:00:00Z")))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut owner = f.db.owner().await?;
    for (reason, actual_at, planned) in [
        ("NULL", "now()", "NULL"),
        ("'x'", "NULL", "NULL"),
        ("'x'", "now()", "DATE '2027-01-01'"),
    ] {
        let refused = sql_query(format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, \
               reason, actual_at, planned_date, source, recorded_at, recorded_by_kind, \
               recorded_by_id, recorded_by_name) \
             SELECT tenant_id, project_id, service_version_id, stage_id, 'rolledBack', {reason}, \
               {actual_at}, {planned}, source, now(), recorded_by_kind, recorded_by_id, \
               recorded_by_name FROM stage_events"
        ))
        .execute(&mut owner)
        .await;
        assert!(refused.is_err(), "{reason} {actual_at} {planned}");
    }
    f.db.drop().await
}

#[tokio::test]
async fn publications_are_isolated_and_read_only_for_the_application() -> TestResult {
    let f = fixture().await?;
    f.put(0, released(&f.prod, Some("2027-01-05T08:00:00Z")))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut app = AsyncPgConnection::establish(&f.app_url).await?;
    let count = "SELECT count(*) AS n FROM stage_publications";
    for (tenant, expected) in [
        (None, 0),
        (Some(&f.globex.tenant_id), 0),
        (Some(&f.acme.tenant_id), 1),
    ] {
        if let Some(tenant) = tenant {
            app.batch_execute(&format!(
                "SELECT set_config('app.tenant_id', '{tenant}', false)"
            ))
            .await?;
        }
        let rows: Vec<Count> = sql_query(count).load(&mut app).await?;
        assert_eq!(rows[0].n, expected, "{tenant:?}");
    }
    for statement in [
        "INSERT INTO stage_publications SELECT * FROM stage_publications",
        "UPDATE stage_publications SET rolled_back_at = now()",
        "DELETE FROM stage_publications",
    ] {
        let refused = sql_query(statement).execute(&mut app).await;
        assert!(
            refused.is_err_and(|e| e.to_string().contains("permission denied")),
            "{statement}"
        );
    }
    f.db.drop().await
}

#[tokio::test]
async fn permanent_project_deletion_removes_rolled_back_releases() -> TestResult {
    let f = fixture().await?;
    f.put(0, released(&f.prod, Some("2027-01-05T08:00:00Z")))
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.put(1, rolled_back(&f.prod, None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut owner = f.db.owner().await?;
    owner
        .batch_execute(&format!(
            "SELECT set_config('app.tenant_id', '{}', false); UPDATE projects SET archived = true",
            f.acme.tenant_id
        ))
        .await?;
    let outcome = cells(
        &mut owner,
        "SELECT purge_project(id, coalesce(updated_at, created_at)) AS cell FROM projects"
            .to_owned(),
    )
    .await?;
    assert_eq!(outcome, ["deleted"]);
    assert!(stored_publications(&mut owner).await?.is_empty());
    f.db.drop().await
}

#[tokio::test]
async fn the_rollback_migration_fills_for_an_ordinary_owner_and_keeps_history() -> TestResult {
    let f = fixture_owned_by(Some(TestDb::create().await?)).await?;
    let down = include_str!("../../../migrations/2027-01-06-000000_stage_rollback/down.sql");
    let up = include_str!("../../../migrations/2027-01-06-000000_stage_rollback/up.sql");
    let (_, host_and_db) = f.db.url.rsplit_once('@').ok_or("no user in the URL")?;
    let url = format!("postgres://owner_{}:test@{host_and_db}", f.db.name);
    let mut owner = AsyncPgConnection::establish(&url).await?;
    let mut all = f.db.owner().await?;
    f.put(0, released(&f.dev, Some("2027-01-04T08:00:00Z")))
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.put(1, released(&f.prod, Some("2027-01-05T08:00:00Z")))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let filled = stored_publications(&mut all).await?;
    assert_eq!(filled.len(), 2);
    owner.batch_execute(down).await?;
    owner.batch_execute(up).await?;
    assert_eq!(stored_publications(&mut all).await?, filled);
    // History is not deleted: with a rollback recorded the migration stays.
    f.put(2, rolled_back(&f.prod, None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(owner.batch_execute(down).await.is_err());
    assert_eq!(stored_publications(&mut all).await?.len(), 2);
    drop(owner);
    f.db.drop().await
}

/// REQ-PKG-011: what was published at a time, from the publication periods:
/// released at or before it, not rolled back at or before it, per tenant.
#[tokio::test]
async fn the_publications_at_a_time() -> TestResult {
    let f = fixture().await?;
    let hour = |h: u64| UNIX_EPOCH + Duration::from_secs(1_790_000_000 + h * 3600);
    for (n, (kind, at)) in [(EventKind::Released, 1), (EventKind::RolledBack, 3)]
        .into_iter()
        .enumerate()
    {
        let input = NewStageEvent {
            stage_id: f.prod.clone(),
            kind,
            planned_date: None,
            actual_at: Some(tracersaurus_domain::rfc3339(hour(at))),
            reason: Some("because".to_owned()),
            supersedes: None,
        };
        f.events
            .record(
                &f.acme,
                &f.version,
                Some(&format!("published-at-{n}")),
                input,
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    let pool = db::pool(&DbSettings {
        url: f.app_url.clone(),
        pool_size: 2,
        connect_timeout: Duration::from_secs(2),
    })?;
    let dependents = PgDependentRepository::new(pool);
    let ids = vec![f.version.clone()];
    for (at, published) in [(0, false), (1, true), (2, true), (3, false), (4, false)] {
        let found = dependents
            .published_at(&f.acme.tenant_id, &ids, hour(at))
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(found.contains_key(&f.version), published, "at hour {at}");
        if let Some((stages, released_at)) = found.get(&f.version) {
            assert_eq!(stages.len(), 1);
            assert_eq!(stages[0].stage_id, f.prod);
            assert_eq!(stages[0].actual_at, Some(hour(1)));
            assert_eq!(*released_at, Some(hour(1)), "prod is the release of record");
        }
    }
    let other = dependents
        .published_at(&f.globex.tenant_id, &ids, hour(2))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(other.is_empty(), "another tenant sees nothing");
    f.db.drop().await?;
    Ok(())
}
