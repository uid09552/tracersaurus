//! Use-case tests for the schedule (REQ-SCH-001 to 004), against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{EventKind, Role, StageState, TenantId, TenantName, parse_rfc3339};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, Clock, FixedClock},
    projects::{NewProject, Projects},
    schedule::{Schedule, ScheduleError, SchedulePage, ScheduleQuery, ScheduleSort},
    services::{NewService, Services},
    stage_events::{NewStageEvent, StageEvents},
    testing::InMemoryProjects,
    versions::{VersionPatch, VersionPut, Versions},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";
/// 2027-01-20T10:00:00Z.
const TODAY: u64 = 1_800_439_200;

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

/// Every call is one second later, so events recorded in a test have distinct times.
struct Ticking(AtomicU64);

impl Clock for Ticking {
    fn now(&self) -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.0.fetch_add(1, Ordering::SeqCst))
    }
}

fn context(tenant: &str, name: &str) -> AuthContext {
    AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(tenant).unwrap_or_else(|_| unreachable!()),
        tenant: TenantName::new(name).unwrap_or_else(|_| unreachable!()),
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    }
}

struct World {
    services: Services,
    versions: Versions,
    events: StageEvents,
    schedule: Schedule,
    who: AuthContext,
    project: String,
    /// The default stages: "dev", "test", "staging", "prod" or whatever the defaults are, in order.
    stages: Vec<String>,
    key: std::cell::Cell<u32>,
}

async fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(Ticking(AtomicU64::new(1_800_000_000)));
    let who = context(ACME, "acme");
    let project = Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))
        .create(
            &who,
            NewProject {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: None,
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .project
        .id;
    let stages = store
        .stages_of(&project)
        .into_iter()
        .map(|s| s.id)
        .collect();
    World {
        services: Services::new(store.clone(), clock.clone(), Arc::new(Quiet)),
        versions: Versions::new(store.clone(), clock.clone(), Arc::new(Quiet)),
        events: StageEvents::new(store.clone(), clock, Arc::new(Quiet)),
        schedule: Schedule::new(
            store,
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(TODAY))),
        ),
        who,
        project,
        stages,
        key: std::cell::Cell::new(0),
    }
}

impl World {
    async fn service(&self, name: &str) -> String {
        self.services
            .create(
                &self.who,
                &self.project,
                NewService {
                    name: name.to_owned(),
                    description: None,
                    purl: None,
                    tags: BTreeMap::new(),
                    version_rule: None,
                },
            )
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .id
    }

    async fn version(&self, service: &str, version: &str) -> String {
        self.versions
            .put(&self.who, service, version, None, VersionPut::default())
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .0
            .id
    }

    async fn record(&self, version: &str, event: NewStageEvent) -> String {
        self.key.set(self.key.get() + 1);
        self.events
            .record(
                &self.who,
                version,
                Some(&format!("schedule-test-key-{}", self.key.get())),
                event,
            )
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .event
            .id
    }

    async fn planned(&self, version: &str, stage: usize, date: &str) -> String {
        self.record(
            version,
            event(&self.stages[stage], EventKind::Planned, Some(date), None),
        )
        .await
    }

    async fn released(&self, version: &str, stage: usize, at: &str) -> String {
        self.record(
            version,
            event(&self.stages[stage], EventKind::Released, None, Some(at)),
        )
        .await
    }

    async fn between(&self, from: &str, to: &str) -> SchedulePage {
        self.get(ScheduleQuery::range(from, to)).await
    }

    async fn get(&self, query: ScheduleQuery) -> SchedulePage {
        self.schedule
            .get(&self.who, query)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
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

impl SchedulePage {
    /// `service version / stage index`, in the order of the page.
    fn names(&self) -> Vec<String> {
        self.items
            .iter()
            .map(|i| format!("{} {}/{}", i.service_name, i.version, i.stage_name))
            .collect()
    }
}

#[tokio::test]
async fn late_follows_the_glossary_table() {
    let w = world().await;
    let s = w.service("orders").await;
    let cases = [
        ("1.0.0", Some("2027-01-15"), None, true),
        ("1.0.1", Some("2027-01-25"), None, false),
        ("1.0.2", Some("2027-01-20"), None, false),
        (
            "1.0.3",
            Some("2027-01-15"),
            Some("2027-01-15T23:59:00Z"),
            false,
        ),
        (
            "1.0.4",
            Some("2027-01-15"),
            Some("2027-01-16T00:01:00Z"),
            true,
        ),
        (
            "1.0.5",
            Some("2027-01-15"),
            Some("2027-01-14T10:00:00Z"),
            false,
        ),
        ("1.0.6", None, Some("2027-01-16T09:30:00Z"), false),
    ];
    for (version, planned, released, _) in cases {
        let id = w.version(&s, version).await;
        if let Some(date) = planned {
            w.planned(&id, 2, date).await;
        }
        if let Some(at) = released {
            w.released(&id, 2, at).await;
        }
    }
    let page = w.between("2027-01-01", "2027-01-31").await;
    for (version, _, _, late) in cases {
        let item = page
            .items
            .iter()
            .find(|i| i.version == version)
            .unwrap_or_else(|| unreachable!("no entry for {version}"));
        assert_eq!(item.late, late, "{version}");
    }
}

#[tokio::test]
async fn both_ends_of_the_range_are_inclusive() {
    let w = world().await;
    let s = w.service("orders").await;
    let c = w.service("cart").await;
    let v = w.version(&s, "3.4.0").await;
    let cart = w.version(&c, "2.0.0").await;
    w.planned(&v, 0, "2027-01-01").await;
    w.released(&v, 2, "2027-01-31T23:00:00Z").await;
    w.planned(&cart, 2, "2027-02-01").await;
    let page = w.between("2027-01-01", "2027-01-31").await;
    assert_eq!(page.items.len(), 2, "{:?}", page.names());
    assert!(page.items.iter().all(|i| i.service_name == "orders"));
    let prod = page.items.iter().find(|i| i.release_of_record);
    assert_eq!(prod.map(|i| i.state), Some(StageState::Released));
    assert_eq!(prod.map(|i| i.project_name.as_str()), Some("shop"));
}

#[tokio::test]
async fn one_entry_per_version_and_stage_from_live_events() {
    let w = world().await;
    let s = w.service("orders").await;
    let v = w.version(&s, "3.4.0").await;
    let first = w.planned(&v, 2, "2027-01-10").await;
    let mut again = event(&w.stages[2], EventKind::Planned, Some("2027-01-14"), None);
    again.supersedes = Some(first);
    again.reason = Some("moved".to_owned());
    w.record(&v, again).await;
    w.released(&v, 2, "2027-01-16T09:30:00Z").await;
    let page = w.between("2027-01-01", "2027-01-31").await;
    assert_eq!(page.items.len(), 1, "{:?}", page.names());
    let item = &page.items[0];
    assert_eq!(item.state, StageState::Released);
    assert_eq!(item.planned_date.as_deref(), Some("2027-01-14"));
    assert!(item.actual_at.is_some());
}

#[tokio::test]
async fn filters_narrow_the_entries() {
    let w = world().await;
    let o = w.service("orders").await;
    let c = w.service("cart").await;
    let orders = w.version(&o, "3.4.0").await;
    let cart = w.version(&c, "2.0.0").await;
    w.released(&orders, 2, "2027-01-16T09:30:00Z").await;
    w.planned(&cart, 0, "2027-01-18").await;
    let names = |page: SchedulePage| page.names();
    let q = || ScheduleQuery::range("2027-01-01", "2027-01-31");
    let by_service = ScheduleQuery {
        service_id: Some(c.clone()),
        ..q()
    };
    assert_eq!(names(w.get(by_service).await), ["cart 2.0.0/dev"]);
    let by_stage = ScheduleQuery {
        stage_id: Some(w.stages[2].clone()),
        ..q()
    };
    assert_eq!(names(w.get(by_stage).await), ["orders 3.4.0/prod"]);
    let by_state = ScheduleQuery {
        state: Some(StageState::Planned),
        ..q()
    };
    assert_eq!(names(w.get(by_state).await), ["cart 2.0.0/dev"]);
    let by_version = ScheduleQuery {
        version: Some("3.4.0".to_owned()),
        ..q()
    };
    assert_eq!(names(w.get(by_version).await), ["orders 3.4.0/prod"]);
    let late = ScheduleQuery {
        late: Some(true),
        ..q()
    };
    assert_eq!(names(w.get(late).await), ["cart 2.0.0/dev"]);
    let not_late = ScheduleQuery {
        late: Some(false),
        ..q()
    };
    assert_eq!(names(w.get(not_late).await), ["orders 3.4.0/prod"]);
    let by_project = ScheduleQuery {
        project_id: Some(w.project.clone()),
        ..q()
    };
    assert_eq!(w.get(by_project).await.items.len(), 2);
    let elsewhere = ScheduleQuery {
        project_id: Some("00000000-0000-4000-8000-000000000000".to_owned()),
        ..q()
    };
    assert!(w.get(elsewhere).await.items.is_empty());
}

#[tokio::test]
async fn text_search_is_a_literal_case_insensitive_substring() {
    let w = world().await;
    let o = w.service("Orders-API").await;
    let c = w.service("cart").await;
    let orders = w.version(&o, "3.4.0").await;
    let cart = w.version(&c, "2.0.0").await;
    w.planned(&orders, 2, "2027-01-18").await;
    w.planned(&cart, 2, "2027-01-18").await;
    let q = |text: &str| ScheduleQuery {
        q: Some(text.to_owned()),
        ..ScheduleQuery::range("2027-01-01", "2027-01-31")
    };
    assert_eq!(w.get(q("orders-a")).await.items.len(), 1);
    assert_eq!(w.get(q("SHOP")).await.items.len(), 2, "project name");
    assert_eq!(w.get(q("2.0")).await.items.len(), 1, "version");
    assert_eq!(w.get(q("pro")).await.items.len(), 2, "stage name");
    assert!(w.get(q(".*")).await.items.is_empty(), "no patterns");
    assert!(w.get(q("%%")).await.items.is_empty(), "no wildcards");
}

#[tokio::test]
async fn sorted_by_date_by_default_and_by_other_fields_on_request() {
    let w = world().await;
    let o = w.service("orders").await;
    let c = w.service("cart").await;
    let orders = w.version(&o, "3.4.0").await;
    let cart = w.version(&c, "2.0.0").await;
    w.released(&orders, 2, "2027-01-16T09:30:00Z").await;
    w.planned(&cart, 0, "2027-01-05").await;
    let q = ScheduleQuery::range("2027-01-01", "2027-01-31");
    assert_eq!(
        w.get(q.clone()).await.names(),
        ["cart 2.0.0/dev", "orders 3.4.0/prod"]
    );
    let desc = ScheduleQuery {
        descending: true,
        ..q.clone()
    };
    assert_eq!(
        w.get(desc).await.names(),
        ["orders 3.4.0/prod", "cart 2.0.0/dev"]
    );
    let by_service = ScheduleQuery {
        sort: ScheduleSort::ServiceName,
        ..q.clone()
    };
    assert_eq!(
        w.get(by_service).await.names(),
        ["cart 2.0.0/dev", "orders 3.4.0/prod"]
    );
    let by_version = ScheduleQuery {
        sort: ScheduleSort::Version,
        descending: true,
        ..q
    };
    assert_eq!(
        w.get(by_version).await.names(),
        ["orders 3.4.0/prod", "cart 2.0.0/dev"]
    );
}

#[tokio::test]
async fn pages_follow_each_other_without_gaps_or_repeats() {
    let w = world().await;
    let s = w.service("orders").await;
    for n in 0..5 {
        let v = w.version(&s, &format!("1.0.{n}")).await;
        // The same date for all: the tie is broken by version and stage.
        w.planned(&v, 2, "2027-01-18").await;
    }
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = w
            .get(ScheduleQuery {
                limit: 2,
                after: after.clone(),
                ..ScheduleQuery::range("2027-01-01", "2027-01-31")
            })
            .await;
        seen.extend(page.names());
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(seen.len(), 5, "{seen:?}");
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 5, "{seen:?}");
}

#[tokio::test]
async fn a_cursor_of_another_shape_is_refused() {
    let w = world().await;
    let result = w
        .schedule
        .get(
            &w.who,
            ScheduleQuery {
                after: Some(vec!["only-one".to_owned()]),
                ..ScheduleQuery::range("2027-01-01", "2027-01-31")
            },
        )
        .await;
    assert_eq!(result.err(), Some(ScheduleError::BadCursor));
}

#[tokio::test]
async fn ranges_that_are_reversed_or_too_long_are_refused() {
    let w = world().await;
    for (from, to) in [
        ("2027-01-31", "2027-01-01"),
        ("2027-01-01", "2028-02-05"),
        ("2027-01-01", "not-a-date"),
    ] {
        let result = w.schedule.get(&w.who, ScheduleQuery::range(from, to)).await;
        assert!(
            matches!(result, Err(ScheduleError::Invalid(_))),
            "{from}..{to}: {result:?}"
        );
    }
    // 400 days is the longest range: from the 1st to 400 days later, both inclusive.
    let longest = w
        .schedule
        .get(&w.who, ScheduleQuery::range("2027-01-01", "2028-02-05"))
        .await;
    assert!(longest.is_err(), "401 days");
    let ok = w
        .schedule
        .get(&w.who, ScheduleQuery::range("2027-01-01", "2028-02-04"))
        .await;
    assert!(ok.is_ok(), "400 days: {ok:?}");
}

#[tokio::test]
async fn archived_versions_only_appear_when_asked_for() {
    let w = world().await;
    let s = w.service("orders").await;
    let v = w.version(&s, "3.4.0").await;
    w.planned(&v, 2, "2027-01-18").await;
    let item = w
        .versions
        .get(&w.who, &v)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    w.versions
        .update(
            &w.who,
            &v,
            Some(&item.etag()),
            VersionPatch {
                archived: Some(true),
                ..VersionPatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(w.between("2027-01-01", "2027-01-31").await.items.is_empty());
    let with = ScheduleQuery {
        include_archived: true,
        ..ScheduleQuery::range("2027-01-01", "2027-01-31")
    };
    let page = w.get(with).await;
    assert_eq!(page.items.len(), 1);
    assert!(page.items[0].archived);
}

#[tokio::test]
async fn another_tenant_sees_nothing() {
    let w = world().await;
    let s = w.service("orders").await;
    let v = w.version(&s, "3.4.0").await;
    w.planned(&v, 2, "2027-01-18").await;
    assert_eq!(w.between("2027-01-01", "2027-01-31").await.items.len(), 1);
    let stranger = context(OTHER, "other");
    let page = w
        .schedule
        .get(&stranger, ScheduleQuery::range("2027-01-01", "2027-01-31"))
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(page.items.is_empty());
}

#[tokio::test]
async fn a_rolled_back_release_keeps_its_date_and_says_when() {
    let w = world().await;
    let s = w.service("orders").await;
    let v = w.version(&s, "2.5.0").await;
    w.released(&v, 2, "2027-01-10T09:30:00Z").await;
    let mut back = event(
        &w.stages[2],
        EventKind::RolledBack,
        None,
        Some("2027-01-12T11:00:00Z"),
    );
    back.reason = Some("errors".to_owned());
    w.record(&v, back).await;
    let page = w.between("2027-01-01", "2027-01-31").await;
    let item = &page.items[0];
    assert_eq!(item.state, StageState::Released);
    assert_eq!(item.actual_at, parse_rfc3339("2027-01-10T09:30:00Z"));
    assert_eq!(item.rolled_back_at, parse_rfc3339("2027-01-12T11:00:00Z"));
}
