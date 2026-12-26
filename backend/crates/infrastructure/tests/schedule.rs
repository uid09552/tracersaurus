//! The schedule against a real Postgres, as the application role (task T5.1,
//! REQ-SCH-001 to 004): entries in a range from live events, filters, lateness,
//! archived versions and tenant isolation.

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
    schedule::{Schedule, SchedulePage, ScheduleQuery, ScheduleRepository, ScheduleScan},
    services::{ServiceRecord, ServiceRepository},
    stage_events::{NewStageEvent, StageEvents},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{EventKind, Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgScheduleRepository, PgServiceRepository, PgStageEventRepository,
    PgTenantRepository, PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

/// 2027-01-20T10:00:00Z.
const TODAY: u64 = 1_800_439_200;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    schedule: Schedule,
    repository: PgScheduleRepository,
    events: StageEvents,
    versions: PgVersionRepository,
    services: PgServiceRepository,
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
        repository: PgScheduleRepository::new(pool.clone()),
        schedule: Schedule::new(
            Arc::new(PgScheduleRepository::new(pool.clone())),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(TODAY))),
        ),
        events: StageEvents::new(
            Arc::new(events),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000))),
            Arc::new(TracingAuditLog),
        ),
        versions: PgVersionRepository::new(pool.clone()),
        services: PgServiceRepository::new(pool.clone()),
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

    async fn get(&self, query: ScheduleQuery) -> Result<SchedulePage, Box<dyn std::error::Error>> {
        Ok(self
            .schedule
            .get(&self.acme, query)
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

fn names(page: &SchedulePage) -> Vec<String> {
    page.items
        .iter()
        .map(|i| format!("{} {}/{}", i.service_name, i.version, i.stage_name))
        .collect()
}

#[tokio::test]
async fn the_range_is_inclusive_on_utc_days_and_uses_live_events() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let cart = f.service("cart").await?;
    let v = f.version(&orders, "3.4.0").await?;
    let c = f.version(&cart, "2.0.0").await?;
    let first = f
        .record(
            &v,
            "key-00000001",
            event(&f.prod, EventKind::Planned, Some("2027-01-10"), None),
        )
        .await?;
    let mut moved = event(&f.prod, EventKind::Planned, Some("2027-01-14"), None);
    moved.supersedes = Some(first);
    moved.reason = Some("moved".to_owned());
    f.record(&v, "key-00000002", moved).await?;
    f.record(
        &v,
        "key-00000003",
        event(
            &f.prod,
            EventKind::Released,
            None,
            Some("2027-01-31T23:00:00Z"),
        ),
    )
    .await?;
    f.record(
        &v,
        "key-00000004",
        event(&f.dev, EventKind::Planned, Some("2027-01-01"), None),
    )
    .await?;
    f.record(
        &c,
        "key-00000005",
        event(&f.prod, EventKind::Planned, Some("2027-02-01"), None),
    )
    .await?;
    f.record(
        &c,
        "key-00000006",
        event(
            &f.dev,
            EventKind::Released,
            None,
            Some("2027-02-01T00:00:00Z"),
        ),
    )
    .await?;
    let page = f
        .get(ScheduleQuery::range("2027-01-01", "2027-01-31"))
        .await?;
    assert_eq!(
        names(&page),
        ["orders 3.4.0/dev", "orders 3.4.0/prod"],
        "{page:?}"
    );
    let prod = &page.items[1];
    assert_eq!(prod.planned_date.as_deref(), Some("2027-01-14"));
    assert!(prod.release_of_record && prod.actual_at.is_some());
    assert!(prod.late, "released on 31 January, planned for the 14th");
    assert_eq!(prod.project_name, "shop");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn filters_sorting_and_paging_run_against_the_database() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let cart = f.service("cart").await?;
    let o = f.version(&orders, "3.4.0").await?;
    let c = f.version(&cart, "2.0.0").await?;
    f.record(
        &o,
        "key-00000001",
        event(
            &f.prod,
            EventKind::Released,
            None,
            Some("2027-01-16T09:30:00Z"),
        ),
    )
    .await?;
    f.record(
        &c,
        "key-00000002",
        event(&f.dev, EventKind::Planned, Some("2027-01-18"), None),
    )
    .await?;
    let q = || ScheduleQuery::range("2027-01-01", "2027-01-31");
    let by_service = f
        .get(ScheduleQuery {
            service_id: Some(cart.clone()),
            ..q()
        })
        .await?;
    assert_eq!(names(&by_service), ["cart 2.0.0/dev"]);
    let by_stage = f
        .get(ScheduleQuery {
            stage_id: Some(f.prod.clone()),
            ..q()
        })
        .await?;
    assert_eq!(names(&by_stage), ["orders 3.4.0/prod"]);
    let late = f
        .get(ScheduleQuery {
            late: Some(true),
            ..q()
        })
        .await?;
    assert_eq!(names(&late), ["cart 2.0.0/dev"]);
    let desc = f
        .get(ScheduleQuery {
            descending: true,
            ..q()
        })
        .await?;
    assert_eq!(names(&desc), ["cart 2.0.0/dev", "orders 3.4.0/prod"]);
    let first = f.get(ScheduleQuery { limit: 1, ..q() }).await?;
    assert_eq!(names(&first), ["orders 3.4.0/prod"]);
    let second = f
        .get(ScheduleQuery {
            limit: 1,
            after: first.next.clone(),
            ..q()
        })
        .await?;
    assert_eq!(names(&second), ["cart 2.0.0/dev"]);
    assert!(second.next.is_none());
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn archived_versions_are_left_out_unless_asked_for() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let v = f.version(&orders, "3.4.0").await?;
    f.record(
        &v,
        "key-00000001",
        event(&f.prod, EventKind::Planned, Some("2027-01-18"), None),
    )
    .await?;
    let q = || ScheduleQuery::range("2027-01-01", "2027-01-31");
    assert_eq!(f.get(q()).await?.items.len(), 1);
    {
        use diesel_async::RunQueryDsl;
        let mut owner = f.db.owner().await?;
        diesel::sql_query("UPDATE service_versions SET archived = true")
            .execute(&mut owner)
            .await?;
    }
    assert!(f.get(q()).await?.items.is_empty());
    let page = f
        .get(ScheduleQuery {
            include_archived: true,
            ..q()
        })
        .await?;
    assert_eq!(page.items.len(), 1);
    assert!(page.items[0].archived);
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn another_tenant_never_sees_the_entries() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let v = f.version(&orders, "3.4.0").await?;
    f.record(
        &v,
        "key-00000001",
        event(&f.prod, EventKind::Planned, Some("2027-01-18"), None),
    )
    .await?;
    let q = ScheduleQuery {
        project_id: Some(f.project.clone()),
        service_id: Some(orders.clone()),
        ..ScheduleQuery::range("2027-01-01", "2027-01-31")
    };
    assert_eq!(f.get(q.clone()).await?.items.len(), 1);
    let theirs = f
        .schedule
        .get(&f.globex, q)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(theirs.items.is_empty());
    f.db.drop().await?;
    Ok(())
}

/// `ScheduleRepository::scan` answers with at most `max_pairs + 1` pairs, the
/// last one telling the use case that there are too many.
#[tokio::test]
async fn the_scan_stops_one_pair_after_the_most_asked_for() -> TestResult {
    let f = fixture().await?;
    let service = f.service("orders").await?;
    for (n, version) in ["1.0.0", "1.1.0", "1.2.0"].into_iter().enumerate() {
        let id = f.version(&service, version).await?;
        let event = NewStageEvent {
            stage_id: f.prod.clone(),
            kind: EventKind::Planned,
            planned_date: Some("2027-02-01".to_owned()),
            actual_at: None,
            reason: None,
            supersedes: None,
        };
        f.record(&id, &format!("key-0000000{n}"), event).await?;
    }
    let scan = ScheduleScan {
        from: "2027-02-01".to_owned(),
        to: "2027-02-28".to_owned(),
        project_id: None,
        service_id: Some(service),
        stage_id: None,
        version: None,
        include_archived: false,
        max_pairs: 1,
    };
    let pairs = f
        .repository
        .scan(&f.acme.tenant_id, &scan)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(pairs.len(), 2);
    f.db.drop().await
}

/// REQ-SCH-015
#[tokio::test]
async fn a_rolled_back_release_keeps_its_date() -> TestResult {
    let f = fixture().await?;
    let orders = f.service("orders").await?;
    let v = f.version(&orders, "2.5.0").await?;
    let released = event(
        &f.prod,
        EventKind::Released,
        None,
        Some("2027-01-05T09:30:00Z"),
    );
    f.record(&v, "key-00000001", released).await?;
    let mut back = event(
        &f.prod,
        EventKind::RolledBack,
        None,
        Some("2027-01-06T11:00:00Z"),
    );
    back.reason = Some("errors".to_owned());
    f.record(&v, "key-00000002", back).await?;
    let page = f
        .get(ScheduleQuery::range("2027-01-01", "2027-01-31"))
        .await?;
    let item = page.items.first().ok_or("no entry")?;
    assert_eq!(
        item.actual_at,
        tracersaurus_domain::parse_rfc3339("2027-01-05T09:30:00Z")
    );
    assert_eq!(
        item.rolled_back_at,
        tracersaurus_domain::parse_rfc3339("2027-01-06T11:00:00Z")
    );
    f.db.drop().await
}
