//! Use-case tests for the staging board (REQ-BOARD-001 to 006), against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tracersaurus_domain::{EventKind, Role, TenantId, TenantName, parse_rfc3339};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    services::{NewService, ServicePatch, Services},
    stage_events::{NewStageEvent, StageEvents},
    stage_rules::{Requirement, RuleInput, StageRuleRepository},
    stages::{StageChange, StageRepository},
    staging_board::{Board, BoardError, BoardQuery, StagingBoard},
    testing::InMemoryProjects,
    versions::{VersionPatch, VersionPut, Versions},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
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
    services: Services,
    versions: Versions,
    events: StageEvents,
    board: StagingBoard,
    who: AuthContext,
    project: String,
    /// The stages of the default project, in order.
    stages: Vec<String>,
    key: std::cell::Cell<u32>,
}

async fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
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
        board: StagingBoard::new(store.clone(), store.clone()),
        store,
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
                Some(&format!("board-test-key-{}", self.key.get())),
                event,
            )
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .event
            .id
    }

    async fn released(&self, version: &str, stage: usize, at: &str) -> String {
        self.record(
            version,
            event(&self.stages[stage], EventKind::Released, None, Some(at)),
        )
        .await
    }

    async fn planned(&self, version: &str, stage: usize, date: &str) -> String {
        self.record(
            version,
            event(&self.stages[stage], EventKind::Planned, Some(date), None),
        )
        .await
    }

    async fn get(&self) -> Board {
        self.get_with(BoardQuery::default()).await
    }

    async fn get_with(&self, query: BoardQuery) -> Board {
        self.board
            .get(&self.who, &self.project, query)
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

impl Board {
    fn cell(&self, service: &str, stage: usize) -> &crate::staging_board::BoardCell {
        let row = self
            .rows
            .iter()
            .find(|r| r.service_name == service)
            .unwrap_or_else(|| unreachable!("no row {service}"));
        &row.cells[stage]
    }

    fn released_version(&self, service: &str, stage: usize) -> Option<&str> {
        self.cell(service, stage)
            .latest_released
            .as_ref()
            .map(|r| r.version.as_str())
    }

    fn planned_version(&self, service: &str, stage: usize) -> Option<(&str, &str)> {
        self.cell(service, stage)
            .next_planned
            .as_ref()
            .map(|p| (p.version.as_str(), p.planned_date.as_str()))
    }
}

#[tokio::test]
async fn the_newest_release_wins() {
    let w = world().await;
    let s = w.service("orders").await;
    let v330 = w.version(&s, "3.3.0").await;
    let v340 = w.version(&s, "3.4.0").await;
    w.released(&v330, 1, "2027-01-02T10:00:00Z").await;
    w.released(&v340, 1, "2027-01-16T09:30:00Z").await;
    assert_eq!(w.get().await.released_version("orders", 1), Some("3.4.0"));
}

#[tokio::test]
async fn a_rollback_shows_the_older_version() {
    let w = world().await;
    let s = w.service("orders").await;
    let new = w.version(&s, "3.4.0").await;
    let old = w.version(&s, "3.3.1").await;
    w.released(&new, 0, "2027-01-10T08:00:00Z").await;
    w.released(&old, 0, "2027-01-11T08:00:00Z").await;
    assert_eq!(w.get().await.released_version("orders", 0), Some("3.3.1"));
}

#[tokio::test]
async fn equal_release_times_are_broken_by_the_higher_version() {
    let w = world().await;
    let s = w.service("orders").await;
    let a = w.version(&s, "3.4.0").await;
    let b = w.version(&s, "3.4.1").await;
    w.released(&a, 0, "2027-01-10T08:00:00Z").await;
    w.released(&b, 0, "2027-01-10T08:00:00Z").await;
    assert_eq!(w.get().await.released_version("orders", 0), Some("3.4.1"));
}

#[tokio::test]
async fn a_superseded_release_does_not_count() {
    let w = world().await;
    let s = w.service("orders").await;
    let v350 = w.version(&s, "3.5.0").await;
    let v340 = w.version(&s, "3.4.0").await;
    let first = w.released(&v350, 1, "2027-01-20T08:00:00Z").await;
    w.released(&v340, 1, "2027-01-16T09:30:00Z").await;
    let mut correction = event(&w.stages[1], EventKind::Planned, Some("2027-02-01"), None);
    correction.supersedes = Some(first);
    correction.reason = Some("not shipped".to_owned());
    w.record(&v350, correction).await;
    let board = w.get().await;
    assert_eq!(board.released_version("orders", 1), Some("3.4.0"));
    assert_eq!(
        board.planned_version("orders", 1),
        Some(("3.5.0", "2027-02-01"))
    );
}

#[tokio::test]
async fn the_earliest_planned_version_is_next_and_ties_go_to_the_lower_version() {
    let w = world().await;
    let s = w.service("cart").await;
    let v210 = w.version(&s, "2.1.0").await;
    let v201 = w.version(&s, "2.0.1").await;
    let v220 = w.version(&s, "2.2.0").await;
    w.planned(&v210, 1, "2027-03-01").await;
    w.planned(&v201, 1, "2027-03-01").await;
    w.planned(&v220, 1, "2027-02-15").await;
    assert_eq!(
        w.get().await.planned_version("cart", 1),
        Some(("2.2.0", "2027-02-15"))
    );
    w.released(&v220, 1, "2027-02-15T10:00:00Z").await;
    assert_eq!(
        w.get().await.planned_version("cart", 1),
        Some(("2.0.1", "2027-03-01"))
    );
}

#[tokio::test]
async fn a_released_version_is_not_planned_and_a_skipped_one_is_neither() {
    let w = world().await;
    let s = w.service("cart").await;
    let v190 = w.version(&s, "1.9.0").await;
    let v200 = w.version(&s, "2.0.0").await;
    w.planned(&v200, 0, "2027-01-10").await;
    w.released(&v200, 0, "2027-01-12T15:00:00Z").await;
    let mut skip = event(&w.stages[0], EventKind::Skipped, None, None);
    skip.reason = Some("not needed".to_owned());
    w.record(&v190, skip).await;
    let board = w.get().await;
    assert_eq!(board.released_version("cart", 0), Some("2.0.0"));
    assert_eq!(board.planned_version("cart", 0), None);
}

#[tokio::test]
async fn rows_are_active_services_and_cells_are_active_stages_in_order() {
    let w = world().await;
    let orders = w.service("orders").await;
    w.service("cart").await;
    let legacy = w.service("legacy").await;
    let current = w
        .services
        .get(&w.who, &legacy)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    w.services
        .update(
            &w.who,
            &legacy,
            Some(&current.etag()),
            ServicePatch {
                archived: Some(true),
                ..ServicePatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    w.store
        .replace(
            &w.who.tenant_id,
            &orders,
            0,
            vec![RuleInput {
                stage_id: w.stages[1].clone(),
                requirement: Requirement::Mandatory,
            }],
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let board = w.get().await;
    let names: Vec<&str> = board.rows.iter().map(|r| r.service_name.as_str()).collect();
    assert_eq!(names, ["cart", "orders"]);
    assert_eq!(
        board
            .stages
            .iter()
            .map(|s| s.id.clone())
            .collect::<Vec<_>>(),
        w.stages
    );
    for row in &board.rows {
        let ids: Vec<&str> = row.cells.iter().map(|c| c.stage_id.as_str()).collect();
        assert_eq!(ids, w.stages.iter().map(String::as_str).collect::<Vec<_>>());
    }
    assert_eq!(board.cell("orders", 1).requirement, Requirement::Mandatory);
    assert_eq!(board.cell("cart", 1).requirement, Requirement::Optional);
}

#[tokio::test]
async fn archived_versions_are_left_out_unless_asked_for() {
    let w = world().await;
    let s = w.service("orders").await;
    let v1 = w.version(&s, "1.0.0").await;
    let v2 = w.version(&s, "2.0.0").await;
    w.released(&v1, 1, "2027-01-01T10:00:00Z").await;
    w.released(&v2, 1, "2027-01-02T10:00:00Z").await;
    let current = w
        .versions
        .get(&w.who, &v2)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    w.versions
        .update(
            &w.who,
            &v2,
            Some(&current.etag()),
            VersionPatch {
                archived: Some(true),
                ..VersionPatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(w.get().await.released_version("orders", 1), Some("1.0.0"));
    let all = w
        .get_with(BoardQuery {
            include_archived: true,
            ..BoardQuery::default()
        })
        .await;
    assert_eq!(all.released_version("orders", 1), Some("2.0.0"));
}

#[tokio::test]
async fn the_board_pages_by_service_name() {
    let w = world().await;
    for name in ["a", "b", "c"] {
        w.service(name).await;
    }
    let first = w
        .get_with(BoardQuery {
            limit: 2,
            ..BoardQuery::default()
        })
        .await;
    assert_eq!(first.rows.len(), 2);
    let after = first.next.clone();
    assert!(after.is_some());
    let second = w
        .get_with(BoardQuery {
            limit: 2,
            after,
            ..BoardQuery::default()
        })
        .await;
    assert_eq!(
        second
            .rows
            .iter()
            .map(|r| r.service_name.as_str())
            .collect::<Vec<_>>(),
        ["c"]
    );
    assert!(second.next.is_none());
}

#[tokio::test]
async fn another_tenant_gets_not_found() {
    let w = world().await;
    w.service("orders").await;
    let other = context(OTHER, "other");
    let answer = w.board.get(&other, &w.project, BoardQuery::default()).await;
    assert_eq!(answer.err(), Some(BoardError::NotFound));
    let unknown = w
        .board
        .get(
            &w.who,
            "00000000-0000-4000-8000-0000000000ff",
            BoardQuery::default(),
        )
        .await;
    assert_eq!(unknown.err(), Some(BoardError::NotFound));
}

#[tokio::test]
async fn a_rolled_back_version_is_not_the_latest() {
    let w = world().await;
    let s = w.service("orders").await;
    let old = w.version(&s, "2.4.0").await;
    let new = w.version(&s, "2.5.0").await;
    w.released(&old, 0, "2027-01-02T10:00:00Z").await;
    w.released(&new, 0, "2027-01-10T09:30:00Z").await;
    let latest = |board: Board| {
        board.rows[0].cells[0]
            .latest_released
            .as_ref()
            .map(|r| r.version.clone())
    };
    assert_eq!(latest(w.get().await).as_deref(), Some("2.5.0"));
    for (version, expected) in [(&new, Some("2.4.0")), (&old, None)] {
        let mut back = event(
            &w.stages[0],
            EventKind::RolledBack,
            None,
            Some("2027-01-11T11:00:00Z"),
        );
        back.reason = Some("errors".to_owned());
        w.record(version, back).await;
        assert_eq!(latest(w.get().await).as_deref(), expected);
    }
    assert!(w.get().await.rows[0].cells[0].next_planned.is_none());
}

fn time(text: &str) -> SystemTime {
    parse_rfc3339(text).unwrap_or_else(|| unreachable!("not a time: {text}"))
}

fn at_time(text: &str) -> BoardQuery {
    BoardQuery {
        as_of: Some(time(text)),
        ..BoardQuery::default()
    }
}

impl World {
    async fn archive_service(&self, id: &str) {
        let current = self
            .services
            .get(&self.who, id)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        let patch = ServicePatch {
            archived: Some(true),
            ..ServicePatch::default()
        };
        self.services
            .update(&self.who, id, Some(&current.etag()), patch)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
    }

    async fn archive_version(&self, id: &str) {
        let current = self
            .versions
            .get(&self.who, id)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        let patch = VersionPatch {
            archived: Some(true),
            ..VersionPatch::default()
        };
        self.versions
            .update(&self.who, id, Some(&current.etag()), patch)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
    }

    async fn archive_stage(&self, stage: usize) {
        let change = StageChange {
            archived: Some(true),
            ..StageChange::default()
        };
        self.change_stage(stage, change).await;
    }

    async fn change_stage(&self, stage: usize, change: StageChange) {
        StageRepository::update(
            &*self.store,
            &self.who.tenant_id,
            &self.project,
            &self.stages[stage],
            change,
            UNIX_EPOCH,
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    }
}

fn names(board: &Board) -> Vec<&str> {
    board.rows.iter().map(|r| r.service_name.as_str()).collect()
}

/// REQ-BOARD-005: what was published at a time, without planned versions.
#[tokio::test]
async fn as_of_shows_what_was_published_then() {
    let w = world().await;
    let s = w.service("orders").await;
    let old = w.version(&s, "2.4.0").await;
    let new = w.version(&s, "2.5.0").await;
    let next = w.version(&s, "2.6.0").await;
    w.released(&old, 0, "2027-01-02T10:00:00Z").await;
    w.released(&new, 0, "2027-01-12T09:30:00Z").await;
    let mut back = event(
        &w.stages[0],
        EventKind::RolledBack,
        None,
        Some("2027-01-12T11:00:00Z"),
    );
    back.reason = Some("errors".to_owned());
    w.record(&new, back).await;
    w.planned(&next, 0, "2027-02-01").await;
    for (when, expected) in [
        ("2027-01-01T00:00:00Z", None),
        ("2027-01-02T10:00:00Z", Some("2.4.0")),
        ("2027-01-12T10:00:00Z", Some("2.5.0")),
        ("2027-01-12T11:00:00Z", Some("2.4.0")),
    ] {
        let board = w.get_with(at_time(when)).await;
        assert_eq!(board.released_version("orders", 0), expected, "{when}");
        assert_eq!(board.planned_version("orders", 0), None, "{when}");
        assert_eq!(board.as_of, Some(time(when)));
    }
    let now = w.get().await;
    assert_eq!(now.as_of, None);
    assert_eq!(
        now.planned_version("orders", 0),
        Some(("2.6.0", "2027-02-01"))
    );
    let board = w.get_with(at_time("2027-01-12T10:00:00Z")).await;
    assert_eq!(
        board
            .cell("orders", 0)
            .latest_released
            .as_ref()
            .map(|r| r.actual_at),
        Some(time("2027-01-12T09:30:00Z"))
    );
}

/// REQ-BOARD-006: what was published then is shown although it is archived now.
#[tokio::test]
async fn as_of_includes_what_was_archived_since() {
    let w = world().await;
    let orders = w.service("orders").await;
    let cart = w.service("cart").await;
    let unused = w.service("unused").await;
    let v1 = w.version(&orders, "1.0.0").await;
    let v2 = w.version(&orders, "2.0.0").await;
    let c1 = w.version(&cart, "1.0.0").await;
    w.released(&v1, 0, "2027-01-01T10:00:00Z").await;
    w.released(&v2, 0, "2027-01-02T10:00:00Z").await;
    w.released(&c1, 1, "2027-01-02T10:00:00Z").await;
    w.archive_version(&v2).await;
    w.archive_service(&cart).await;
    w.archive_service(&unused).await;
    // The release-of-record stage cannot be archived, so the flag moves first.
    let change = StageChange {
        release_of_record: Some(true),
        ..StageChange::default()
    };
    w.change_stage(0, change).await;
    w.archive_stage(1).await;
    w.archive_stage(2).await;

    let then = w.get_with(at_time("2027-01-03T00:00:00Z")).await;
    assert_eq!(names(&then), ["cart", "orders"]);
    let ids: Vec<&str> = then.stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, [w.stages[0].as_str(), w.stages[1].as_str()]);
    assert_eq!(then.released_version("orders", 0), Some("2.0.0"));
    assert_eq!(then.released_version("cart", 1), Some("1.0.0"));

    // Before anything was published there, the archived ones are not shown.
    let before = w.get_with(at_time("2027-01-01T00:00:00Z")).await;
    assert_eq!(names(&before), ["orders"]);
    assert_eq!(before.stages.len(), 1);

    let now = w.get().await;
    assert_eq!(names(&now), ["orders"]);
    assert_eq!(now.stages.len(), 1);
    assert_eq!(now.released_version("orders", 0), Some("1.0.0"));
}

#[tokio::test]
async fn as_of_pages_over_archived_services_too() {
    let w = world().await;
    for name in ["a", "b", "c"] {
        let service = w.service(name).await;
        let version = w.version(&service, "1.0.0").await;
        w.released(&version, 0, "2027-01-02T10:00:00Z").await;
        if name == "b" {
            w.archive_service(&service).await;
        }
    }
    let query = BoardQuery {
        limit: 2,
        ..at_time("2027-01-03T00:00:00Z")
    };
    let first = w.get_with(query.clone()).await;
    assert_eq!(names(&first), ["a", "b"]);
    let second = w
        .get_with(BoardQuery {
            after: first.next.clone(),
            ..query
        })
        .await;
    assert_eq!(names(&second), ["c"]);
    assert_eq!(second.next, None);
}

#[tokio::test]
async fn another_tenant_gets_not_found_for_the_past_too() {
    let w = world().await;
    let answer = w
        .board
        .get(
            &context(OTHER, "globex"),
            &w.project,
            at_time("2027-01-03T00:00:00Z"),
        )
        .await;
    assert_eq!(answer.err(), Some(BoardError::NotFound));
}
