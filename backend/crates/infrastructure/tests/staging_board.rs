//! The staging board against a real Postgres, as the application role (task T4.4,
//! REQ-BOARD-001 to 003): the newest release and the next planned version per
//! service and stage, corrections, rules, archived versions, paging and tenant isolation.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    stage_events::{NewStageEvent, StageEvents},
    stage_rules::{Requirement, RuleInput, StageRuleRepository},
    staging_board::{Board, BoardError, BoardQuery, StagingBoard},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{EventKind, Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgServiceRepository, PgStageEventRepository, PgStageRepository,
    PgStageRuleRepository, PgStagingBoardRepository, PgTenantRepository, PgVersionRepository,
    TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    board: StagingBoard,
    events: StageEvents,
    versions: PgVersionRepository,
    services: PgServiceRepository,
    rules: PgStageRuleRepository,
    acme: AuthContext,
    globex: AuthContext,
    project: String,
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
    let events = PgStageEventRepository::new(pool.clone());
    Ok(Fixture {
        board: StagingBoard::new(
            Arc::new(PgStageRepository::new(pool.clone())),
            Arc::new(PgStagingBoardRepository::new(pool.clone())),
        ),
        events: StageEvents::new(
            Arc::new(events),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000))),
            Arc::new(TracingAuditLog),
        ),
        versions: PgVersionRepository::new(pool.clone()),
        services: PgServiceRepository::new(pool.clone()),
        rules: PgStageRuleRepository::new(pool),
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        project: created.project.id.clone(),
        db,
        dev,
        prod,
    })
}

impl Fixture {
    async fn service(&self, name: &str) -> Result<String, Box<dyn std::error::Error>> {
        Ok(self
            .services
            .create(
                &self.acme.tenant_id,
                ServiceRecord {
                    project_id: self.project.clone(),
                    name: name.to_owned(),
                    description: None,
                    purl: None,
                    tags: BTreeMap::new(),
                    version_rule: None,
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(1_800_000_000_000_000),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id)
    }

    async fn version(
        &self,
        service: &str,
        version: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        Ok(self
            .versions
            .create(
                &self.acme.tenant_id,
                VersionRecord {
                    service_id: service.to_owned(),
                    version: version.to_owned(),
                    sort: sort_key(version),
                    release_notes: None,
                    tags: BTreeMap::new(),
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(1_800_000_000_000_000),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id)
    }

    async fn record(
        &self,
        version: &str,
        key: &str,
        event: NewStageEvent,
    ) -> Result<String, Box<dyn std::error::Error>> {
        Ok(self
            .events
            .record(&self.acme, version, Some(key), event)
            .await
            .map_err(|e| format!("{e:?}"))?
            .event
            .id)
    }

    async fn get(&self, query: BoardQuery) -> Result<Board, Box<dyn std::error::Error>> {
        Ok(self
            .board
            .get(&self.acme, &self.project, query)
            .await
            .map_err(|e| format!("{e:?}"))?)
    }
}

fn event(stage: &str, kind: EventKind, date: Option<&str>, at: Option<&str>) -> NewStageEvent {
    NewStageEvent {
        stage_id: stage.to_owned(),
        kind,
        planned_date: date.map(str::to_owned),
        actual_at: at.map(str::to_owned),
        reason: None,
        supersedes: None,
    }
}

fn cell<'a>(
    board: &'a Board,
    service: &str,
    stage: usize,
) -> Result<&'a tracersaurus_application::staging_board::BoardCell, Box<dyn std::error::Error>> {
    Ok(&board
        .rows
        .iter()
        .find(|r| r.service_name == service)
        .ok_or("no row")?
        .cells[stage])
}

#[tokio::test]
async fn the_board_follows_the_golden_rules_for_released_and_planned() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let v330 = f.version(&orders, "3.3.0").await?;
    let v340 = f.version(&orders, "3.4.0").await?;
    let v350 = f.version(&orders, "3.5.0").await?;
    let v341 = f.version(&orders, "3.4.1").await?;
    // prod: 3.5.0's release is corrected into a plan, so 3.4.0 stays the newest release
    f.record(
        &v330,
        "key-00000001",
        event(
            &f.prod,
            EventKind::Released,
            None,
            Some("2027-01-02T10:00:00Z"),
        ),
    )
    .await?;
    f.record(
        &v340,
        "key-00000002",
        event(
            &f.prod,
            EventKind::Released,
            None,
            Some("2027-01-16T09:30:00Z"),
        ),
    )
    .await?;
    let wrong = f
        .record(
            &v350,
            "key-00000003",
            event(
                &f.prod,
                EventKind::Released,
                None,
                Some("2027-01-20T08:00:00Z"),
            ),
        )
        .await?;
    let mut correction = event(&f.prod, EventKind::Planned, Some("2027-02-01"), None);
    correction.supersedes = Some(wrong);
    correction.reason = Some("not shipped".to_owned());
    f.record(&v350, "key-00000004", correction).await?;
    // dev: equal times go to the higher version
    f.record(
        &v340,
        "key-00000005",
        event(
            &f.dev,
            EventKind::Released,
            None,
            Some("2027-01-10T08:00:00Z"),
        ),
    )
    .await?;
    f.record(
        &v341,
        "key-00000006",
        event(
            &f.dev,
            EventKind::Released,
            None,
            Some("2027-01-10T08:00:00Z"),
        ),
    )
    .await?;
    let board = f.get(BoardQuery::default()).await?;
    assert_eq!(board.stages.len(), 2);
    let prod = cell(&board, "orders", 1)?;
    assert_eq!(
        prod.latest_released.as_ref().map(|r| r.version.as_str()),
        Some("3.4.0")
    );
    assert_eq!(
        prod.next_planned
            .as_ref()
            .map(|p| (p.version.as_str(), p.planned_date.as_str())),
        Some(("3.5.0", "2027-02-01"))
    );
    let dev = cell(&board, "orders", 0)?;
    assert_eq!(
        dev.latest_released.as_ref().map(|r| r.version.as_str()),
        Some("3.4.1")
    );
    assert!(dev.next_planned.is_none());
    f.db.drop().await
}

#[tokio::test]
async fn rules_archived_services_archived_versions_and_paging() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    f.service("cart").await?;
    let legacy = f.service("legacy").await?;
    f.rules
        .replace(
            &f.acme.tenant_id,
            &orders,
            0,
            vec![RuleInput {
                stage_id: f.prod.clone(),
                requirement: Requirement::Mandatory,
            }],
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let v1 = f.version(&orders, "1.0.0").await?;
    let v2 = f.version(&orders, "2.0.0").await?;
    f.record(
        &v1,
        "key-00000011",
        event(
            &f.prod,
            EventKind::Released,
            None,
            Some("2027-01-01T10:00:00Z"),
        ),
    )
    .await?;
    f.record(
        &v2,
        "key-00000012",
        event(
            &f.prod,
            EventKind::Released,
            None,
            Some("2027-01-02T10:00:00Z"),
        ),
    )
    .await?;
    // archive "legacy" and version 2.0.0 through the owner connection
    {
        use diesel::{sql_query, sql_types::Text};
        use diesel_async::RunQueryDsl;
        let mut conn = f.db.owner().await?;
        sql_query("UPDATE services SET archived = true WHERE id = $1::uuid")
            .bind::<Text, _>(legacy)
            .execute(&mut conn)
            .await?;
        sql_query("UPDATE service_versions SET archived = true WHERE id = $1::uuid")
            .bind::<Text, _>(v2)
            .execute(&mut conn)
            .await?;
    }
    let board = f.get(BoardQuery::default()).await?;
    let names: Vec<&str> = board.rows.iter().map(|r| r.service_name.as_str()).collect();
    assert_eq!(names, ["cart", "orders"]);
    assert_eq!(
        cell(&board, "orders", 1)?.requirement,
        Requirement::Mandatory
    );
    assert_eq!(cell(&board, "cart", 1)?.requirement, Requirement::Optional);
    assert_eq!(
        cell(&board, "orders", 1)?
            .latest_released
            .as_ref()
            .map(|r| r.version.as_str()),
        Some("1.0.0")
    );
    let all = f
        .get(BoardQuery {
            include_archived: true,
            ..BoardQuery::default()
        })
        .await?;
    assert_eq!(
        cell(&all, "orders", 1)?
            .latest_released
            .as_ref()
            .map(|r| r.version.as_str()),
        Some("2.0.0")
    );
    let first = f
        .get(BoardQuery {
            limit: 1,
            ..BoardQuery::default()
        })
        .await?;
    assert_eq!(first.rows.len(), 1);
    let second = f
        .get(BoardQuery {
            limit: 1,
            after: first.next.clone(),
            ..BoardQuery::default()
        })
        .await?;
    assert_eq!(second.rows[0].service_name, "orders");
    assert!(second.next.is_none());
    f.db.drop().await
}

#[tokio::test]
async fn another_tenant_gets_not_found_and_sees_nothing() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let v = f.version(&orders, "1.0.0").await?;
    f.record(
        &v,
        "key-00000021",
        event(
            &f.prod,
            EventKind::Released,
            None,
            Some("2027-01-01T10:00:00Z"),
        ),
    )
    .await?;
    let answer = f
        .board
        .get(&f.globex, &f.project, BoardQuery::default())
        .await;
    assert_eq!(answer.err(), Some(BoardError::NotFound));
    f.db.drop().await
}

/// REQ-BOARD-004: a rolled back version gives way to the one still published.
#[tokio::test]
async fn a_rolled_back_version_is_not_the_latest() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let old = f.version(&orders, "2.4.0").await?;
    let new = f.version(&orders, "2.5.0").await?;
    for (n, (version, at)) in [
        (&old, "2027-01-02T10:00:00Z"),
        (&new, "2027-01-10T09:30:00Z"),
    ]
    .into_iter()
    .enumerate()
    {
        let released = event(&f.prod, EventKind::Released, None, Some(at));
        f.record(version, &format!("key-0000000{n}"), released)
            .await?;
    }
    for (version, key, expected) in [
        (&new, "key-00000010", Some("2.4.0")),
        (&old, "key-00000011", None),
    ] {
        let mut back = event(&f.prod, EventKind::RolledBack, None, None);
        back.reason = Some("errors".to_owned());
        f.record(version, key, back).await?;
        let board = f.get(BoardQuery::default()).await?;
        let latest = cell(&board, "orders", 1)?.latest_released.as_ref();
        assert_eq!(latest.map(|r| r.version.as_str()), expected);
    }
    f.db.drop().await
}
