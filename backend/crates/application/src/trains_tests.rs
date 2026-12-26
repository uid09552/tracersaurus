//! Use-case tests for release trains, milestones and the timeline (REQ-TRN-001 to 012),
//! against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{EventKind, Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    services::{NewService, Services},
    stage_events::{NewStageEvent, StageEvents},
    testing::InMemoryProjects,
    trains::{
        MemberOutcome, TimelineQuery, TrainError, TrainPatch, TrainPut, TrainQuery, TrainSort,
        Trains,
    },
    versions::{VersionPut, Versions},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

#[derive(Default)]
struct Events(Mutex<Vec<AuditEvent>>);

impl AuditLog for Events {
    fn record(&self, event: &AuditEvent) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event.clone());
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
    trains: Trains,
    events: StageEvents,
    who: AuthContext,
    project: String,
    /// orders 1.0.0, orders 2.0.0, cart 1.0.0
    versions: [String; 3],
    stages: Vec<String>,
}

async fn world() -> World {
    // 2027-02-10 00:00:00 UTC
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_802_217_600)));
    let store = Arc::new(InMemoryProjects::default());
    let audit = Arc::new(Events::default());
    let who = context(ACME, "acme");
    let created = Projects::new(store.clone(), clock.clone(), audit.clone())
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
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let project = created.project.id.clone();
    let services = Services::new(store.clone(), clock.clone(), audit.clone());
    let versions = Versions::new(store.clone(), clock.clone(), audit.clone());
    let mut ids = Vec::new();
    let mut known: BTreeMap<&str, String> = BTreeMap::new();
    for (service, version) in [("orders", "1.0.0"), ("orders", "2.0.0"), ("cart", "1.0.0")] {
        let id = match known.get(service) {
            Some(id) => id.clone(),
            None => {
                let id = services
                    .create(
                        &who,
                        &project,
                        NewService {
                            name: service.to_owned(),
                            description: None,
                            purl: None,
                            tags: BTreeMap::new(),
                            version_rule: None,
                        },
                    )
                    .await
                    .unwrap_or_else(|e| unreachable!("{e:?}"))
                    .id;
                known.insert(service, id.clone());
                id
            }
        };
        let made = versions
            .put(&who, &id, version, None, VersionPut::default())
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .0;
        ids.push(made.id);
    }
    World {
        trains: Trains::new(store.clone(), store.clone(), clock.clone(), audit.clone()),
        events: StageEvents::new(store, clock, audit),
        who,
        project,
        stages: created.stages.iter().map(|s| s.id.clone()).collect(),
        versions: [ids[0].clone(), ids[1].clone(), ids[2].clone()],
    }
}

fn input(start: &str, end: &str) -> TrainPut {
    TrainPut {
        description: None,
        start_date: start.to_owned(),
        end_date: end.to_owned(),
    }
}

fn query() -> TrainQuery {
    TrainQuery {
        q: None,
        from: None,
        to: None,
        include_archived: false,
        sort: TrainSort::StartDate,
        descending: false,
        limit: 50,
        after: None,
    }
}

impl World {
    async fn train(&self, name: &str, start: &str, end: &str) -> String {
        self.trains
            .put(&self.who, &self.project, name, None, input(start, end))
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .0
            .id
    }
}

#[tokio::test]
async fn a_train_is_created_then_left_unchanged() {
    let w = world().await;
    let (first, created) = w
        .trains
        .put(
            &w.who,
            &w.project,
            "2027.03",
            None,
            input("2027-02-01", "2027-03-31"),
        )
        .await
        .unwrap();
    assert!(created);
    let (again, created) = w
        .trains
        .put(
            &w.who,
            &w.project,
            "2027.03",
            None,
            input("2027-02-01", "2027-03-31"),
        )
        .await
        .unwrap();
    assert!(!created);
    assert_eq!(first, again);
    let (moved, created) = w
        .trains
        .put(
            &w.who,
            &w.project,
            "2027.03",
            None,
            input("2027-02-01", "2027-04-15"),
        )
        .await
        .unwrap();
    assert!(!created);
    assert_ne!(moved.etag(), first.etag());
    assert_eq!(moved.end_date, "2027-04-15");
}

#[tokio::test]
async fn a_train_needs_a_valid_name_and_dates() {
    let w = world().await;
    for (name, start, end, pointer) in [
        ("2027.03", "2027-03-31", "2027-02-01", "/endDate"),
        ("2027.03", "2027-02-30", "2027-03-01", "/startDate"),
        (" bad", "2027-02-01", "2027-03-01", "#/path/name"),
    ] {
        let error = w
            .trains
            .put(&w.who, &w.project, name, None, input(start, end))
            .await
            .unwrap_err();
        let TrainError::Invalid(problems) = error else {
            unreachable!("{error:?}")
        };
        assert!(problems.iter().any(|p| p.pointer == pointer), "{pointer}");
    }
    let unknown = "50000000-0000-4000-8000-0000000000ff";
    let error = w
        .trains
        .put(
            &w.who,
            unknown,
            "x",
            None,
            input("2027-02-01", "2027-03-01"),
        )
        .await
        .unwrap_err();
    assert_eq!(error, TrainError::NotFound);
}

#[tokio::test]
async fn if_match_is_checked_on_put_and_required_on_update() {
    let w = world().await;
    let (train, _) = w
        .trains
        .put(
            &w.who,
            &w.project,
            "t",
            None,
            input("2027-02-01", "2027-03-01"),
        )
        .await
        .unwrap();
    let stale = w
        .trains
        .put(
            &w.who,
            &w.project,
            "t",
            Some("\"1\""),
            input("2027-02-01", "2027-03-02"),
        )
        .await
        .unwrap_err();
    assert_eq!(stale, TrainError::PreconditionFailed);
    let patch = TrainPatch {
        description: Some("Spring".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        w.trains
            .update(&w.who, &train.id, None, patch.clone())
            .await
            .unwrap_err(),
        TrainError::PreconditionRequired
    );
    let updated = w
        .trains
        .update(&w.who, &train.id, Some(&train.etag()), patch)
        .await
        .unwrap();
    assert_eq!(updated.description.as_deref(), Some("Spring"));
    let late = w
        .trains
        .update(
            &w.who,
            &train.id,
            Some(&train.etag()),
            TrainPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(late, TrainError::PreconditionFailed);
}

#[tokio::test]
async fn an_archived_train_takes_no_changes_and_is_hidden() {
    let w = world().await;
    let id = w.train("t", "2027-02-01", "2027-03-01").await;
    let train = w.trains.get(&w.who, &id).await.unwrap();
    let archived = w
        .trains
        .update(
            &w.who,
            &id,
            Some(&train.etag()),
            TrainPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(archived.archived);
    assert_eq!(
        w.trains
            .add_member(&w.who, &id, &w.versions[0])
            .await
            .unwrap_err(),
        TrainError::Archived
    );
    assert_eq!(
        w.trains
            .put_milestone(&w.who, &id, "m", None, "2027-02-20".to_owned())
            .await
            .unwrap_err(),
        TrainError::Archived
    );
    assert_eq!(
        w.trains
            .put(
                &w.who,
                &w.project,
                "t",
                None,
                input("2027-02-01", "2027-03-01")
            )
            .await
            .unwrap_err(),
        TrainError::Archived
    );
    assert!(
        w.trains
            .list(&w.who, &w.project, query())
            .await
            .unwrap()
            .is_empty()
    );
    let all = TrainQuery {
        include_archived: true,
        ..query()
    };
    assert_eq!(
        w.trains.list(&w.who, &w.project, all).await.unwrap().len(),
        1
    );
}

#[tokio::test]
async fn members_are_unique_per_service_and_idempotent() {
    let w = world().await;
    let id = w.train("t", "2027-02-01", "2027-03-01").await;
    assert_eq!(
        w.trains
            .add_member(&w.who, &id, &w.versions[0])
            .await
            .unwrap(),
        MemberOutcome::Added
    );
    assert_eq!(
        w.trains
            .add_member(&w.who, &id, &w.versions[0])
            .await
            .unwrap(),
        MemberOutcome::Already
    );
    let error = w
        .trains
        .add_member(&w.who, &id, &w.versions[1])
        .await
        .unwrap_err();
    let TrainError::Conflict(message) = error else {
        unreachable!("{error:?}")
    };
    assert!(
        message.contains("orders") && message.contains("1.0.0"),
        "{message}"
    );
    assert_eq!(
        w.trains
            .add_member(&w.who, &id, &w.versions[2])
            .await
            .unwrap(),
        MemberOutcome::Added
    );
    // Ordered by service name: cart, orders.
    let ids = w.trains.member_ids(&w.who, &id).await.unwrap();
    assert_eq!(ids, [w.versions[2].clone(), w.versions[0].clone()]);
    w.trains
        .remove_member(&w.who, &id, &w.versions[0])
        .await
        .unwrap();
    assert_eq!(
        w.trains
            .remove_member(&w.who, &id, &w.versions[0])
            .await
            .unwrap_err(),
        TrainError::NotFound
    );
    assert_eq!(
        w.trains
            .add_member(&w.who, &id, &w.versions[1])
            .await
            .unwrap(),
        MemberOutcome::Added
    );
}

#[tokio::test]
async fn a_version_lists_its_trains() {
    let w = world().await;
    let a = w.train("a", "2027-03-01", "2027-03-31").await;
    let b = w.train("b", "2027-02-01", "2027-02-28").await;
    for id in [&a, &b] {
        w.trains
            .add_member(&w.who, id, &w.versions[0])
            .await
            .unwrap();
    }
    let names: Vec<_> = w
        .trains
        .version_trains(&w.who, &w.versions[0])
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, ["b", "a"]);
}

#[tokio::test]
async fn trains_list_by_range_and_sort_with_paging() {
    let w = world().await;
    for (name, s, e) in [
        ("c", "2027-01-01", "2027-01-31"),
        ("a", "2027-02-01", "2027-02-28"),
        ("b", "2027-03-01", "2027-03-31"),
    ] {
        w.train(name, s, e).await;
    }
    let by_start: Vec<_> = w
        .trains
        .list(&w.who, &w.project, query())
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(by_start, ["c", "a", "b"]);
    let by_name = TrainQuery {
        sort: TrainSort::Name,
        descending: true,
        ..query()
    };
    let names: Vec<_> = w
        .trains
        .list(&w.who, &w.project, by_name)
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, ["c", "b", "a"]);
    let overlapping = TrainQuery {
        from: Some("2027-02-15".to_owned()),
        to: Some("2027-03-05".to_owned()),
        ..query()
    };
    let names: Vec<_> = w
        .trains
        .list(&w.who, &w.project, overlapping)
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, ["a", "b"]);
    let page = TrainQuery {
        limit: 1,
        ..query()
    };
    let first = w
        .trains
        .list(&w.who, &w.project, page.clone())
        .await
        .unwrap();
    assert_eq!(first.len(), 2);
    let next = TrainQuery {
        after: Some((first[0].start_date.clone(), first[0].id.clone())),
        ..page
    };
    assert_eq!(
        w.trains.list(&w.who, &w.project, next).await.unwrap()[0].name,
        "a"
    );
    let half = TrainQuery {
        from: Some("2027-02-15".to_owned()),
        ..query()
    };
    assert!(matches!(
        w.trains.list(&w.who, &w.project, half).await.unwrap_err(),
        TrainError::Invalid(_)
    ));
}

#[tokio::test]
async fn milestones_are_put_by_name_and_ordered_by_date() {
    let w = world().await;
    let id = w.train("t", "2027-02-01", "2027-03-31").await;
    let (made, created) = w
        .trains
        .put_milestone(
            &w.who,
            &id,
            "Go/No-Go",
            Some("go-no-go".to_owned()),
            "2027-03-20".to_owned(),
        )
        .await
        .unwrap();
    assert!(created);
    let (_, created) = w
        .trains
        .put_milestone(&w.who, &id, "Code freeze", None, "2027-03-01".to_owned())
        .await
        .unwrap();
    assert!(created);
    let (same, created) = w
        .trains
        .put_milestone(
            &w.who,
            &id,
            "Go/No-Go",
            Some("go-no-go".to_owned()),
            "2027-03-20".to_owned(),
        )
        .await
        .unwrap();
    assert!(!created);
    assert_eq!(same, made);
    let names: Vec<_> = w
        .trains
        .milestones(&w.who, &id)
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, ["Code freeze", "Go/No-Go"]);
    let bad = w
        .trains
        .put_milestone(
            &w.who,
            &id,
            "x",
            Some("k".repeat(41)),
            "2027-13-01".to_owned(),
        )
        .await
        .unwrap_err();
    let TrainError::Invalid(problems) = bad else {
        unreachable!()
    };
    assert_eq!(problems.len(), 2);
    w.trains
        .delete_milestone(&w.who, &id, "Code freeze")
        .await
        .unwrap();
    assert_eq!(
        w.trains
            .delete_milestone(&w.who, &id, "Code freeze")
            .await
            .unwrap_err(),
        TrainError::NotFound
    );
}

#[tokio::test]
async fn milestone_state_and_late_flag_follow_the_rule() {
    // Today is 2027-02-10 (UTC).
    let w = world().await;
    let id = w.train("t", "2027-02-01", "2027-03-31").await;
    let today = w.trains.today();
    assert_eq!(today, "2027-02-10");
    for (planned, reached, late) in [
        ("2027-02-01", None, true),
        ("2027-02-20", None, false),
        ("2027-02-10", None, false),
        ("2027-02-05", Some("2027-02-05T16:00:00Z"), false),
        ("2027-02-05", Some("2027-02-06T00:01:00Z"), true),
    ] {
        w.trains
            .put_milestone(&w.who, &id, "m", None, planned.to_owned())
            .await
            .unwrap();
        // A milestone is reached once per case: use a fresh name per case.
        let name = format!("m-{planned}-{}", reached.unwrap_or("open"));
        w.trains
            .put_milestone(&w.who, &id, &name, None, planned.to_owned())
            .await
            .unwrap();
        let item = match reached {
            Some(at) => w
                .trains
                .reached(&w.who, &id, &name, Some(at), None)
                .await
                .unwrap(),
            None => w
                .trains
                .milestones(&w.who, &id)
                .await
                .unwrap()
                .into_iter()
                .find(|m| m.name == name)
                .unwrap(),
        };
        assert_eq!(item.reached(), reached.is_some());
        assert_eq!(item.late(&today), late, "{planned} {reached:?}");
    }
}

#[tokio::test]
async fn changing_the_reached_time_needs_a_reason() {
    let w = world().await;
    let id = w.train("t", "2027-02-01", "2027-03-31").await;
    w.trains
        .put_milestone(&w.who, &id, "m", None, "2027-02-05".to_owned())
        .await
        .unwrap();
    let first = w
        .trains
        .reached(&w.who, &id, "m", Some("2027-02-05T16:00:00Z"), None)
        .await
        .unwrap();
    // The same time again changes nothing; no time at all keeps the recorded one.
    assert_eq!(
        w.trains
            .reached(&w.who, &id, "m", Some("2027-02-05T16:00:00Z"), None)
            .await
            .unwrap(),
        first
    );
    assert_eq!(
        w.trains
            .reached(&w.who, &id, "m", None, None)
            .await
            .unwrap(),
        first
    );
    let error = w
        .trains
        .reached(&w.who, &id, "m", Some("2027-02-06T10:00:00Z"), None)
        .await
        .unwrap_err();
    assert!(matches!(error, TrainError::Invalid(_)));
    let moved = w
        .trains
        .reached(
            &w.who,
            &id,
            "m",
            Some("2027-02-06T10:00:00Z"),
            Some("wrong day"),
        )
        .await
        .unwrap();
    assert_eq!(
        moved.reached_at,
        Some(UNIX_EPOCH + Duration::from_secs(1_801_908_000))
    );
    assert!(matches!(
        w.trains
            .reached(&w.who, &id, "m", Some("yesterday"), None)
            .await
            .unwrap_err(),
        TrainError::Invalid(_)
    ));
    assert_eq!(
        w.trains
            .reached(&w.who, &id, "nope", None, None)
            .await
            .unwrap_err(),
        TrainError::NotFound
    );
    // Without a time the server time is used for the first recording.
    w.trains
        .put_milestone(&w.who, &id, "n", None, "2027-02-05".to_owned())
        .await
        .unwrap();
    let now = w
        .trains
        .reached(&w.who, &id, "n", None, None)
        .await
        .unwrap();
    assert_eq!(
        now.reached_at,
        Some(UNIX_EPOCH + Duration::from_secs(1_802_217_600))
    );
}

async fn plan(w: &World, version: &str, stage: &str, date: &str, key: &str) {
    w.events
        .record(
            &w.who,
            version,
            Some(key),
            NewStageEvent {
                stage_id: stage.to_owned(),
                kind: EventKind::Planned,
                planned_date: Some(date.to_owned()),
                actual_at: None,
                reason: None,
                supersedes: None,
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
}

fn range(from: &str, to: &str) -> TimelineQuery {
    TimelineQuery {
        from: from.to_owned(),
        to: to.to_owned(),
        project_id: None,
        train_id: None,
        service_id: None,
        include_archived: false,
        limit: 0,
    }
}

#[tokio::test]
async fn the_timeline_gives_bars_milestones_and_stage_windows() {
    let w = world().await;
    let id = w.train("2027.03", "2027-02-01", "2027-03-31").await;
    w.train("later", "2027-08-01", "2027-08-31").await;
    w.trains
        .add_member(&w.who, &id, &w.versions[0])
        .await
        .unwrap();
    w.trains
        .add_member(&w.who, &id, &w.versions[2])
        .await
        .unwrap();
    w.trains
        .put_milestone(&w.who, &id, "Code freeze", None, "2027-03-01".to_owned())
        .await
        .unwrap();
    plan(
        &w,
        &w.versions[0],
        &w.stages[0],
        "2027-02-08",
        "key-00000001",
    )
    .await;
    plan(
        &w,
        &w.versions[2],
        &w.stages[0],
        "2027-02-15",
        "key-00000002",
    )
    .await;
    w.events
        .record(
            &w.who,
            &w.versions[0],
            Some("key-00000003"),
            NewStageEvent {
                stage_id: w.stages[2].clone(),
                kind: EventKind::Released,
                planned_date: None,
                actual_at: Some("2027-02-20T09:00:00Z".to_owned()),
                reason: None,
                supersedes: None,
            },
        )
        .await
        .unwrap();
    let timeline = w
        .trains
        .timeline(&w.who, range("2027-02-01", "2027-03-31"))
        .await
        .unwrap();
    assert!(!timeline.truncated);
    assert_eq!(timeline.items.len(), 1);
    let item = &timeline.items[0];
    assert_eq!(item.train.name, "2027.03");
    assert_eq!(item.milestones.len(), 1);
    let windows: Vec<_> = item
        .windows
        .iter()
        .map(|w| (w.stage_id.clone(), w.from.as_str(), w.to.as_str()))
        .collect();
    assert_eq!(
        windows,
        [
            (w.stages[0].clone(), "2027-02-08", "2027-02-15"),
            (w.stages[2].clone(), "2027-02-20", "2027-02-20"),
        ]
    );
    // A service filter keeps only trains with a member of that service.
    let none = TimelineQuery {
        service_id: Some("50000000-0000-4000-8000-0000000000ff".to_owned()),
        ..range("2027-01-01", "2027-12-31")
    };
    assert!(
        w.trains
            .timeline(&w.who, none)
            .await
            .unwrap()
            .items
            .is_empty()
    );
}

#[tokio::test]
async fn the_timeline_range_is_limited() {
    let w = world().await;
    for (from, to) in [
        ("2027-03-01", "2027-02-01"),
        ("2027-01-01", "2028-03-01"),
        ("soon", "2027-02-01"),
    ] {
        let error = w
            .trains
            .timeline(&w.who, range(from, to))
            .await
            .unwrap_err();
        assert!(matches!(error, TrainError::Invalid(_)), "{from} {to}");
    }
    w.trains
        .timeline(&w.who, range("2027-01-01", "2027-12-31"))
        .await
        .unwrap();
}

#[tokio::test]
async fn another_tenant_sees_nothing() {
    let w = world().await;
    let id = w.train("t", "2027-02-01", "2027-03-31").await;
    w.trains
        .add_member(&w.who, &id, &w.versions[0])
        .await
        .unwrap();
    w.trains
        .put_milestone(&w.who, &id, "m", None, "2027-02-05".to_owned())
        .await
        .unwrap();
    let stranger = context(OTHER, "globex");
    assert_eq!(
        w.trains.get(&stranger, &id).await.unwrap_err(),
        TrainError::NotFound
    );
    assert_eq!(
        w.trains.member_ids(&stranger, &id).await.unwrap_err(),
        TrainError::NotFound
    );
    assert_eq!(
        w.trains.milestones(&stranger, &id).await.unwrap_err(),
        TrainError::NotFound
    );
    assert_eq!(
        w.trains
            .add_member(&stranger, &id, &w.versions[2])
            .await
            .unwrap_err(),
        TrainError::NotFound
    );
    assert_eq!(
        w.trains
            .reached(&stranger, &id, "m", None, None)
            .await
            .unwrap_err(),
        TrainError::NotFound
    );
    assert_eq!(
        w.trains
            .version_trains(&stranger, &w.versions[0])
            .await
            .unwrap_err(),
        TrainError::NotFound
    );
    assert_eq!(
        w.trains
            .list(&stranger, &w.project, query())
            .await
            .unwrap_err(),
        TrainError::NotFound
    );
    assert!(
        w.trains
            .timeline(&stranger, range("2027-01-01", "2027-12-31"))
            .await
            .unwrap()
            .items
            .is_empty()
    );
}
