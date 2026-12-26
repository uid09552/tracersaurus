//! Use-case tests for stage events (REQ-EVT-001 to 010), against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tracersaurus_domain::{EventKind, Role, StageState, TenantId, TenantName, parse_rfc3339};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    services::{NewService, Services},
    stage_events::{
        EventSource, NewStageEvent, Recorded, StageEventError, StageEventItem,
        StageEventRepository, StageEvents, statuses,
    },
    stage_rules::{Requirement, RuleInput, StageRuleRepository},
    testing::InMemoryProjects,
    versions::{VersionPut, Versions},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";
const KEY: &str = "pipeline-run-0001";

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
    store: Arc<InMemoryProjects>,
    events: StageEvents,
    audit: Arc<Events>,
    who: AuthContext,
    service: String,
    version: String,
    /// The stages of the project, in order.
    stages: Vec<(String, String, bool)>,
}

async fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let audit = Arc::new(Events::default());
    let who = context(ACME, "acme");
    let project = Projects::new(store.clone(), clock.clone(), audit.clone())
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
    let service = Services::new(store.clone(), clock.clone(), audit.clone())
        .create(
            &who,
            &project,
            NewService {
                name: "orders".to_owned(),
                description: None,
                purl: None,
                tags: BTreeMap::new(),
                version_rule: None,
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .id;
    let version = Versions::new(store.clone(), clock.clone(), audit.clone())
        .put(&who, &service, "1.0.0", None, VersionPut::default())
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .0
        .id;
    let stages = store
        .stages_of(&project)
        .into_iter()
        .map(|s| (s.id, s.name, s.release_of_record))
        .collect();
    World {
        events: StageEvents::new(store.clone(), clock, audit.clone()),
        store,
        audit,
        who,
        service,
        version,
        stages,
    }
}

impl World {
    fn stage(&self, index: usize) -> String {
        self.stages[index].0.clone()
    }

    fn record_stage(&self) -> String {
        self.stages
            .iter()
            .find(|s| s.2)
            .map(|s| s.0.clone())
            .unwrap_or_else(|| unreachable!())
    }

    async fn record(&self, key: &str, input: NewStageEvent) -> Result<Recorded, StageEventError> {
        self.events
            .record(&self.who, &self.version, Some(key), input)
            .await
    }

    async fn history(&self) -> Vec<StageEventItem> {
        self.store
            .list(&self.who.tenant_id, &self.version, None, None, 100)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
    }

    async fn mandatory(&self, stage: &str) {
        self.store
            .replace(
                &self.who.tenant_id,
                &self.service,
                0,
                vec![RuleInput {
                    stage_id: stage.to_owned(),
                    requirement: Requirement::Mandatory,
                }],
            )
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
    }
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

fn skipped(stage: &str, reason: &str) -> NewStageEvent {
    NewStageEvent {
        kind: EventKind::Skipped,
        reason: Some(reason.to_owned()),
        ..released(stage, None)
    }
}

fn correcting(old: &StageEventItem, mut input: NewStageEvent) -> NewStageEvent {
    input.supersedes = Some(old.id.clone());
    input.reason = Some("wrong time".to_owned());
    input
}

fn problem_pointers(error: StageEventError) -> Vec<String> {
    match error {
        StageEventError::Invalid(problems) => problems.into_iter().map(|p| p.pointer).collect(),
        other => unreachable!("{other:?}"),
    }
}

#[tokio::test]
async fn a_release_without_a_time_gets_the_server_time() {
    let w = world().await;
    let stage = w.record_stage();
    let done = w.record(KEY, released(&stage, None)).await.unwrap();
    assert!(!done.replayed);
    assert_eq!(done.event.kind, EventKind::Released);
    assert_eq!(done.event.source, EventSource::Manual);
    assert_eq!(done.event.actual_at, Some(done.event.recorded_at));
    assert_eq!(done.event.recorded_by.id, "user-in-acme");
    assert_eq!(w.audit.0.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn a_release_keeps_the_time_the_pipeline_reports() {
    let w = world().await;
    let stage = w.record_stage();
    let done = w
        .record(KEY, released(&stage, Some("2026-12-01T10:00:00+01:00")))
        .await
        .unwrap();
    assert_eq!(
        done.event.actual_at,
        Some(UNIX_EPOCH + Duration::from_secs(1_796_115_600))
    );
}

#[tokio::test]
async fn the_shape_of_each_kind_is_checked() {
    let w = world().await;
    let stage = w.stage(0);
    let mut cases = vec![
        (
            NewStageEvent {
                planned_date: None,
                ..planned(&stage, "2026-12-01")
            },
            "/plannedDate",
        ),
        (planned(&stage, "2026-02-30"), "/plannedDate"),
        (
            NewStageEvent {
                actual_at: Some("2026-12-01T10:00:00Z".to_owned()),
                ..planned(&stage, "2026-12-01")
            },
            "/actualAt",
        ),
        (released(&stage, Some("yesterday")), "/actualAt"),
        (
            NewStageEvent {
                reason: None,
                ..skipped(&stage, "x")
            },
            "/reason",
        ),
        (
            NewStageEvent {
                supersedes: Some(stage.clone()),
                ..released(&stage, None)
            },
            "/reason",
        ),
        (released("not-an-id", None), "/stageId"),
    ];
    cases.push((skipped(&stage, &"x".repeat(1001)), "/reason"));
    for (input, pointer) in cases {
        let error = w.record(KEY, input).await.unwrap_err();
        assert!(
            problem_pointers(error).contains(&pointer.to_owned()),
            "{pointer}"
        );
    }
    assert!(w.history().await.is_empty());
}

#[tokio::test]
async fn the_key_must_be_8_to_128_characters() {
    let w = world().await;
    let stage = w.stage(0);
    for key in [None, Some(""), Some("short"), Some(&"k".repeat(129)[..])] {
        let error = w
            .events
            .record(&w.who, &w.version, key, released(&stage, None))
            .await
            .unwrap_err();
        assert_eq!(error, StageEventError::BadKey);
    }
}

#[tokio::test]
async fn the_same_key_with_the_same_request_returns_the_original() {
    let w = world().await;
    let stage = w.record_stage();
    let first = w.record(KEY, released(&stage, None)).await.unwrap();
    let again = w.record(KEY, released(&stage, None)).await.unwrap();
    assert!(again.replayed);
    assert_eq!(again.event, first.event);
    // A replay writes nothing, so it leaves no audit entry either.
    assert_eq!(w.audit.0.lock().unwrap().len(), 4);
    assert_eq!(w.history().await.len(), 1);
}

#[tokio::test]
async fn the_same_key_with_another_request_conflicts() {
    let w = world().await;
    let stage = w.stage(0);
    w.record(KEY, planned(&stage, "2026-12-01")).await.unwrap();
    let error = w
        .record(KEY, planned(&stage, "2026-12-02"))
        .await
        .unwrap_err();
    assert!(matches!(error, StageEventError::Conflict(_)));
    assert_eq!(w.history().await.len(), 1);
}

#[tokio::test]
async fn one_live_release_per_version_and_stage() {
    let w = world().await;
    let stage = w.record_stage();
    w.record(
        "key-00000001",
        released(&stage, Some("2026-12-01T10:00:00Z")),
    )
    .await
    .unwrap();
    // Even the same time, and a skip as well, are refused.
    for input in [
        released(&stage, Some("2026-12-01T10:00:00Z")),
        released(&stage, None),
        skipped(&stage, "not needed"),
    ] {
        let error = w.record("key-00000002", input).await.unwrap_err();
        assert!(matches!(error, StageEventError::Conflict(_)), "{error:?}");
    }
    assert_eq!(w.history().await.len(), 1);
}

#[tokio::test]
async fn a_correction_supersedes_the_release() {
    let w = world().await;
    let stage = w.record_stage();
    let first = w
        .record(
            "key-00000001",
            released(&stage, Some("2026-12-01T10:00:00Z")),
        )
        .await
        .unwrap()
        .event;
    let second = w
        .record(
            "key-00000002",
            correcting(&first, released(&stage, Some("2026-12-01T09:00:00Z"))),
        )
        .await
        .unwrap()
        .event;
    assert_eq!(second.supersedes.as_deref(), Some(first.id.as_str()));
    let history = w.history().await;
    assert_eq!(history.len(), 2);
    assert_eq!(
        history[0].superseded_by.as_deref(),
        Some(second.id.as_str())
    );
    assert_eq!(history[1].superseded_by, None);
    // Superseded already: a second correction of the same event conflicts.
    let error = w
        .record(
            "key-00000003",
            correcting(&first, released(&stage, Some("2026-12-01T08:00:00Z"))),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, StageEventError::Conflict(_)));
}

#[tokio::test]
async fn a_correction_must_name_an_event_of_the_same_version_and_stage() {
    let w = world().await;
    let (a, b) = (w.stage(0), w.stage(1));
    let other_stage = w
        .record(KEY, planned(&a, "2026-12-01"))
        .await
        .unwrap()
        .event;
    let error = w
        .record(
            "key-00000002",
            correcting(&other_stage, planned(&b, "2026-12-02")),
        )
        .await
        .unwrap_err();
    assert_eq!(problem_pointers(error), ["/supersedes"]);
    let unknown = NewStageEvent {
        supersedes: Some("40000000-0000-4000-8000-0000000000ff".to_owned()),
        reason: Some("typo".to_owned()),
        ..planned(&a, "2026-12-02")
    };
    let error = w.record("key-00000003", unknown).await.unwrap_err();
    assert_eq!(problem_pointers(error), ["/supersedes"]);
}

#[tokio::test]
async fn a_release_can_be_replaced_by_a_skip_through_a_correction() {
    let w = world().await;
    let stage = w.stage(0);
    let first = w
        .record("key-00000001", released(&stage, None))
        .await
        .unwrap()
        .event;
    let skip = correcting(&first, skipped(&stage, "released by mistake"));
    w.record("key-00000002", skip).await.unwrap();
    let overview = w
        .store
        .overview(&w.who.tenant_id, &w.version)
        .await
        .unwrap()
        .unwrap();
    let (items, _) = statuses(&overview);
    assert_eq!(items[0].state, StageState::Skipped);
}

#[tokio::test]
async fn a_mandatory_stage_cannot_be_skipped_and_the_problem_lists_the_others() {
    let w = world().await;
    let stage = w.stage(0);
    w.mandatory(&stage).await;
    let error = w.record(KEY, skipped(&stage, "no time")).await.unwrap_err();
    let StageEventError::Invalid(problems) = error else {
        unreachable!()
    };
    assert_eq!(problems[0].pointer, "/kind");
    for (_, name, _) in w.stages.iter().skip(1) {
        assert!(problems[0].message.contains(name.as_str()), "{name}");
    }
    assert!(
        !problems[0]
            .message
            .contains(&format!(": {}", w.stages[0].1))
    );
    // An optional stage can be skipped; the rule at that time is kept.
    let done = w
        .record("key-00000002", skipped(&w.stage(1), "no time"))
        .await
        .unwrap();
    assert_eq!(done.event.requirement_at_event, Some(Requirement::Optional));
}

#[tokio::test]
async fn an_archived_version_takes_no_events() {
    let w = world().await;
    let versions = Versions::new(
        w.store.clone(),
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000))),
        w.audit.clone(),
    );
    let stage = w.stage(0);
    let current = versions.get(&w.who, &w.version).await.unwrap();
    let archived = versions
        .update(
            &w.who,
            &w.version,
            Some(&current.etag()),
            crate::versions::VersionPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(archived.archived);
    let error = w
        .record(KEY, planned(&stage, "2026-12-01"))
        .await
        .unwrap_err();
    assert!(matches!(error, StageEventError::Conflict(_)));
}

#[tokio::test]
async fn an_inactive_or_unknown_stage_is_a_422_on_the_stage() {
    let w = world().await;
    let unknown = "50000000-0000-4000-8000-000000000001";
    let error = w
        .record(KEY, planned(unknown, "2026-12-01"))
        .await
        .unwrap_err();
    assert_eq!(problem_pointers(error), ["/stageId"]);
}

#[tokio::test]
async fn an_unknown_version_is_not_found_and_another_tenant_sees_nothing() {
    let w = world().await;
    let stage = w.stage(0);
    w.record(KEY, planned(&stage, "2026-12-01")).await.unwrap();
    let stranger = context(OTHER, "globex");
    let error = w
        .events
        .record(
            &stranger,
            &w.version,
            Some(KEY),
            planned(&stage, "2026-12-01"),
        )
        .await
        .unwrap_err();
    assert_eq!(error, StageEventError::NotFound);
    let error = w
        .events
        .list(&stranger, &w.version, None, None, 10)
        .await
        .unwrap_err();
    assert_eq!(error, StageEventError::NotFound);
    let error = w
        .events
        .record(
            &w.who,
            "not-an-id",
            Some(KEY),
            planned(&stage, "2026-12-01"),
        )
        .await
        .unwrap_err();
    assert_eq!(error, StageEventError::NotFound);
}

#[tokio::test]
async fn the_history_is_oldest_first_and_filters_by_stage() {
    let w = world().await;
    let (a, b) = (w.stage(0), w.stage(1));
    w.record("key-00000001", planned(&a, "2026-12-01"))
        .await
        .unwrap();
    w.record("key-00000002", planned(&b, "2026-12-02"))
        .await
        .unwrap();
    w.record("key-00000003", planned(&a, "2026-12-03"))
        .await
        .unwrap();
    let all = w
        .events
        .list(&w.who, &w.version, None, None, 10)
        .await
        .unwrap();
    let dates: Vec<_> = all
        .iter()
        .filter_map(|e| e.planned_date.as_deref())
        .collect();
    assert_eq!(dates, ["2026-12-01", "2026-12-02", "2026-12-03"]);
    let only_a = w
        .events
        .list(&w.who, &w.version, Some(&a), None, 10)
        .await
        .unwrap();
    assert_eq!(only_a.len(), 2);
    // The clock is fixed, yet every event of the version gets a later time than the one before.
    assert!(all.windows(2).all(|p| p[0].recorded_at < p[1].recorded_at));
    // After the first event, with the limit of one, one more shows there is a next page.
    let cursor = (all[0].sort_key(), all[0].id.clone());
    let page = w
        .events
        .list(&w.who, &w.version, None, Some(cursor), 1)
        .await
        .unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!(page[0].id, all[1].id);
}

#[tokio::test]
async fn a_bad_cursor_or_stage_filter_is_refused() {
    let w = world().await;
    let error = w
        .events
        .list(
            &w.who,
            &w.version,
            None,
            Some(("x".to_owned(), "y".to_owned())),
            10,
        )
        .await
        .unwrap_err();
    assert_eq!(error, StageEventError::BadCursor);
    let error = w
        .events
        .list(&w.who, &w.version, Some("nope"), None, 10)
        .await
        .unwrap_err();
    assert!(matches!(error, StageEventError::Invalid(_)));
}

#[tokio::test]
async fn the_status_follows_the_history_and_gives_the_release_time() {
    let w = world().await;
    let (first, record) = (w.stage(0), w.record_stage());
    w.record("key-00000001", planned(&first, "2026-12-01"))
        .await
        .unwrap();
    w.record(
        "key-00000002",
        released(&record, Some("2026-12-05T08:00:00Z")),
    )
    .await
    .unwrap();
    let overview = w
        .store
        .overview(&w.who.tenant_id, &w.version)
        .await
        .unwrap()
        .unwrap();
    let (items, released_at) = statuses(&overview);
    assert_eq!(items.len(), w.stages.len());
    let planned_item = items.iter().find(|i| i.stage_id == first).unwrap();
    assert_eq!(planned_item.state, StageState::Planned);
    assert_eq!(planned_item.planned_date.as_deref(), Some("2026-12-01"));
    let done = items.iter().find(|i| i.stage_id == record).unwrap();
    assert_eq!(done.state, StageState::Released);
    assert_eq!(
        released_at,
        Some(UNIX_EPOCH + Duration::from_secs(1_796_457_600))
    );
    assert!(items.iter().any(|i| i.state == StageState::NotPlanned));
}

#[tokio::test]
async fn the_status_of_an_unknown_version_is_not_found() {
    let w = world().await;
    let stranger = context(OTHER, "globex");
    assert_eq!(
        w.events.status(&stranger, &w.version).await.unwrap_err(),
        StageEventError::NotFound
    );
}

// ---- rollbacks (REQ-EVT-011 to 013) ----

const RELEASE: &str = "2027-01-10T08:00:00Z";
const ROLLBACK: &str = "2027-01-12T08:00:00Z";

fn rolled_back(stage: &str, at: Option<&str>) -> NewStageEvent {
    NewStageEvent {
        kind: EventKind::RolledBack,
        reason: Some("checkout errors".to_owned()),
        ..released(stage, at)
    }
}

impl World {
    async fn put(&self, n: u32, input: NewStageEvent) -> StageEventItem {
        self.record(&format!("rollback-key-{n}"), input)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .event
    }

    async fn conflicts(&self, n: u32, input: NewStageEvent) {
        let before = self.history().await;
        let answer = self.record(&format!("rollback-key-{n}"), input).await;
        assert!(
            matches!(answer, Err(StageEventError::Conflict(_))),
            "{answer:?}"
        );
        assert_eq!(self.history().await, before);
    }

    /// State, newest release and rollback time of the stage.
    async fn at_stage(&self, stage: &str) -> (StageState, Option<SystemTime>, Option<SystemTime>) {
        let (items, _) = self
            .events
            .status(&self.who, &self.version)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        items
            .into_iter()
            .find(|s| s.stage_id == stage)
            .map(|s| (s.state, s.actual_at, s.rolled_back_at))
            .unwrap_or_else(|| unreachable!("no stage"))
    }
}

fn time(text: &str) -> Option<SystemTime> {
    parse_rfc3339(text)
}

#[tokio::test]
async fn a_rollback_keeps_the_state_and_the_release_time() {
    let w = world().await;
    let prod = w.record_stage();
    w.put(1, released(&prod, Some(RELEASE))).await;
    let back = w.put(2, rolled_back(&prod, Some(ROLLBACK))).await;
    assert_eq!(back.actual_at, time(ROLLBACK));
    assert_eq!(back.requirement_at_event, None);
    assert_eq!(
        w.at_stage(&prod).await,
        (StageState::Released, time(RELEASE), time(ROLLBACK))
    );
    let (_, released_at) = w
        .events
        .status(&w.who, &w.version)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(released_at, time(RELEASE));
    // Released again, without `supersedes`; the release time moves.
    let again = w.put(3, released(&prod, None)).await;
    assert_eq!(
        w.at_stage(&prod).await,
        (StageState::Released, again.actual_at, None)
    );
}

#[tokio::test]
async fn a_rollback_needs_a_reason_and_is_not_in_the_future() {
    let w = world().await;
    let prod = w.record_stage();
    w.put(1, released(&prod, Some(RELEASE))).await;
    let mut input = rolled_back(&prod, None);
    input.reason = None;
    let error = w.record("rollback-key-2", input).await.unwrap_err();
    assert_eq!(problem_pointers(error), ["/reason"]);
    let mut input = rolled_back(&prod, None);
    input.planned_date = Some("2027-02-01".to_owned());
    let error = w.record("rollback-key-3", input).await.unwrap_err();
    assert_eq!(problem_pointers(error), ["/plannedDate"]);
    // The server time is 2027-01-15T08:00:00Z.
    let input = rolled_back(&prod, Some("2027-01-15T08:00:01Z"));
    let error = w.record("rollback-key-4", input).await.unwrap_err();
    assert_eq!(problem_pointers(error), ["/actualAt"]);
    let back = w.put(5, rolled_back(&prod, None)).await;
    assert_eq!(back.actual_at, Some(back.recorded_at));
}

#[tokio::test]
async fn releases_and_rollbacks_alternate() {
    let w = world().await;
    let prod = w.record_stage();
    // Nothing to roll back.
    w.conflicts(1, rolled_back(&prod, None)).await;
    let release = w.put(2, released(&prod, Some(RELEASE))).await;
    // Before the release, and a second release while published.
    w.conflicts(3, rolled_back(&prod, Some("2027-01-09T08:00:00Z")))
        .await;
    w.conflicts(4, released(&prod, Some("2027-01-11T08:00:00Z")))
        .await;
    w.conflicts(5, released(&prod, Some(RELEASE))).await;
    w.put(6, rolled_back(&prod, Some(ROLLBACK))).await;
    // Twice; the release moved behind its rollback, or to the same time; a
    // second release with the time of the first; the release turned into a plan.
    w.conflicts(7, rolled_back(&prod, Some("2027-01-13T08:00:00Z")))
        .await;
    for (n, at) in [(8, "2027-01-13T08:00:00Z"), (9, ROLLBACK)] {
        let moved = correcting(&release, released(&prod, Some(at)));
        w.conflicts(n, moved).await;
    }
    w.conflicts(10, released(&prod, Some(RELEASE))).await;
    let retracted = correcting(&release, planned(&prod, "2027-02-01"));
    w.conflicts(11, retracted).await;
    w.conflicts(12, skipped(&prod, "not needed")).await;
}

#[tokio::test]
async fn a_wrong_rollback_is_corrected() {
    let w = world().await;
    let prod = w.record_stage();
    w.put(1, released(&prod, Some(RELEASE))).await;
    let back = w.put(2, rolled_back(&prod, Some(ROLLBACK))).await;
    // A wrong time: moving it to the time of the release is accepted.
    let moved = w
        .put(3, correcting(&back, rolled_back(&prod, Some(RELEASE))))
        .await;
    assert_eq!(w.at_stage(&prod).await.2, time(RELEASE));
    // It never happened: only a release with the time of the release it ended.
    let other = correcting(&moved, released(&prod, Some("2027-01-09T08:00:00Z")));
    w.conflicts(4, other).await;
    let undone = w
        .put(5, correcting(&moved, released(&prod, Some(RELEASE))))
        .await;
    assert_eq!(
        w.at_stage(&prod).await,
        (StageState::Released, time(RELEASE), None)
    );
    // The two count as one: one rollback ends both.
    w.conflicts(6, released(&prod, None)).await;
    w.conflicts(7, correcting(&undone, skipped(&prod, "no")))
        .await;
    w.put(8, rolled_back(&prod, None)).await;
    assert!(w.at_stage(&prod).await.2.is_some());
}

#[tokio::test]
async fn a_later_release_is_superseded_before_a_false_rollback() {
    let w = world().await;
    let prod = w.record_stage();
    w.put(1, released(&prod, Some(RELEASE))).await;
    let back = w.put(2, rolled_back(&prod, Some(ROLLBACK))).await;
    let later = w
        .put(3, released(&prod, Some("2027-01-13T08:00:00Z")))
        .await;
    w.conflicts(4, correcting(&back, released(&prod, Some(RELEASE))))
        .await;
    w.put(5, correcting(&later, planned(&prod, "2027-02-01")))
        .await;
    w.put(6, correcting(&back, released(&prod, Some(RELEASE))))
        .await;
    assert_eq!(
        w.at_stage(&prod).await,
        (StageState::Released, time(RELEASE), None)
    );
}

#[tokio::test]
async fn a_plan_after_a_rollback_keeps_the_state() {
    let w = world().await;
    let prod = w.record_stage();
    w.put(1, released(&prod, Some(RELEASE))).await;
    w.put(2, rolled_back(&prod, Some(ROLLBACK))).await;
    w.put(3, planned(&prod, "2027-02-01")).await;
    assert_eq!(
        w.at_stage(&prod).await,
        (StageState::Released, time(RELEASE), time(ROLLBACK))
    );
}

#[tokio::test]
async fn of_two_rollbacks_at_once_one_succeeds() {
    let w = world().await;
    let prod = w.record_stage();
    w.put(1, released(&prod, Some(RELEASE))).await;
    let (a, b) = tokio::join!(
        w.record("rollback-key-a", rolled_back(&prod, None)),
        w.record("rollback-key-b", rolled_back(&prod, None)),
    );
    assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1);
}
