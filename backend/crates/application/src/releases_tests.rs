//! Use-case tests for registering a release in one call (REQ-VER-009 to 011),
//! against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tracersaurus_domain::{
    EventKind, FieldProblem, Role, TenantId, TenantName, parse_rfc3339, utc_date,
};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, ProjectPatch, Projects},
    quotas::{QuotaError, QuotaLimits, QuotaUsage, Quotas, Resource},
    releases::{NewRelease, Registered, ReleaseError, Releases},
    services::{ServicePatch, ServiceQuery, Services, VersionRuleInput},
    stage_events::{EventSource, NewStageEvent, StageEventItem, StageEvents},
    testing::InMemoryProjects,
    versions::{VersionPatch, Versions},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";
/// 2027-01-15T08:00:00Z
const NOW: u64 = 1_800_000_000;
const TODAY: &str = "2027-01-15";
const YESTERDAY: &str = "2027-01-14";
const TOMORROW: &str = "2027-01-16";

#[derive(Default)]
struct Audited(Mutex<Vec<String>>);

impl AuditLog for Audited {
    fn record(&self, event: &AuditEvent) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(event.resource.clone());
    }
}

struct Used(u64);

impl QuotaUsage for Used {
    fn used<'a>(
        &'a self,
        _: &'a TenantId,
        _: Resource,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<u64, QuotaError>> + Send + 'a>> {
        Box::pin(async move { Ok(self.0) })
    }
}

fn context(tenant: &str, name: &str) -> AuthContext {
    AuthContext {
        method: AuthMethod::ApiKey,
        tenant_id: TenantId::new(tenant).unwrap_or_else(|_| unreachable!()),
        tenant: TenantName::new(name).unwrap_or_else(|_| unreachable!()),
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Pipeline".to_owned(),
        role: Role::User,
        api_key_id: None,
    }
}

struct World {
    releases: Releases,
    projects: Projects,
    services: Services,
    versions: Versions,
    events: StageEvents,
    audit: Arc<Audited>,
    store: Arc<InMemoryProjects>,
    who: AuthContext,
    project: String,
}

async fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(NOW)));
    let quiet = Arc::new(Audited::default());
    let audit = Arc::new(Audited::default());
    let who = context(ACME, "acme");
    let projects = Projects::new(store.clone(), clock.clone(), quiet.clone());
    let project = projects
        .create(
            &who,
            NewProject {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: Some(vec!["int".to_owned(), "prod".to_owned()]),
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .project
        .id;
    World {
        releases: Releases::new(store.clone(), clock.clone(), audit.clone()),
        services: Services::new(store.clone(), clock.clone(), quiet.clone()),
        versions: Versions::new(store.clone(), clock.clone(), quiet.clone()),
        events: StageEvents::new(store.clone(), clock, quiet),
        projects,
        audit,
        store,
        who,
        project,
    }
}

fn call(service: &str) -> NewRelease {
    NewRelease {
        project: "shop".to_owned(),
        service: service.to_owned(),
        version: "1.0.0".to_owned(),
        ..NewRelease::default()
    }
}

fn at(stage: &str, date: Option<&str>, kind: Option<&str>) -> NewRelease {
    NewRelease {
        stage: Some(stage.to_owned()),
        date: date.map(str::to_owned),
        kind: kind.map(str::to_owned),
        ..call("orders")
    }
}

impl World {
    async fn register(&self, input: NewRelease) -> Result<Registered, ReleaseError> {
        self.releases.register(&self.who, input).await
    }

    async fn ok(&self, input: NewRelease) -> Registered {
        self.register(input)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
    }

    async fn history(&self, version: &str) -> Vec<StageEventItem> {
        self.events
            .list(&self.who, version, None, None, 50)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
    }

    async fn service_names(&self) -> Vec<String> {
        let query = ServiceQuery {
            q: None,
            name: None,
            tags: vec![],
            sort: crate::projects::SortField::Name,
            descending: false,
            limit: 50,
            after: None,
        };
        self.services
            .list(&self.who, &self.project, query)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"))
            .into_iter()
            .map(|s| s.name)
            .collect()
    }

    /// The pointers of a refused call, and the values it offers instead.
    async fn refused(&self, input: NewRelease) -> (Vec<String>, Vec<String>) {
        match self.register(input).await {
            Err(ReleaseError::Invalid { problems, allowed }) => {
                (problems.into_iter().map(|p| p.pointer).collect(), allowed)
            }
            other => unreachable!("{other:?}"),
        }
    }
}

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(NOW)
}

#[tokio::test]
async fn one_call_creates_the_service_the_version_and_the_release() {
    let w = world().await;
    let mut input = at("prod", None, None);
    input.release_notes = Some("First".to_owned());
    input.tags = Some(BTreeMap::from([("commit".to_owned(), "abc".to_owned())]));
    let made = w.ok(input).await;
    assert!(made.created);
    assert_eq!(made.version.release_notes.as_deref(), Some("First"));
    assert_eq!(made.version.tags["commit"], "abc");
    assert_eq!(made.version.service_name, "orders");
    let events = w.history(&made.version.id).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::Released);
    assert_eq!(events[0].actual_at, Some(now()));
    assert_eq!(events[0].source, EventSource::Ci);
    assert_eq!(
        *w.audit.0.lock().unwrap_or_else(|e| e.into_inner()),
        ["service", "service_version", "stage_event"]
    );
}

#[tokio::test]
async fn everything_but_project_service_and_version_is_optional() {
    let w = world().await;
    let made = w.ok(call("orders")).await;
    assert!(made.created && w.history(&made.version.id).await.is_empty());
    // The project by ID, the stage in any case.
    let input = NewRelease {
        project: w.project.clone(),
        ..at("PROD", None, None)
    };
    let again = w.ok(input).await;
    assert!(!again.created);
    assert_eq!(again.version.id, made.version.id);
    assert_eq!(w.history(&made.version.id).await.len(), 1);
}

#[tokio::test]
async fn a_stage_can_be_named_by_its_id() {
    let w = world().await;
    let stage = w.store.stages_of(&w.project)[0].id.clone();
    let made = w.ok(at(&stage, None, None)).await;
    assert_eq!(w.history(&made.version.id).await[0].stage_id, stage);
}

#[tokio::test]
async fn an_earlier_date_is_recorded_at_midnight_and_today_at_the_server_time() {
    let w = world().await;
    let made = w.ok(at("int", Some(YESTERDAY), None)).await;
    w.ok(at("prod", Some(TODAY), None)).await;
    let events = w.history(&made.version.id).await;
    assert_eq!(events[0].actual_at, parse_rfc3339("2027-01-14T00:00:00Z"));
    assert_eq!(events[1].actual_at.map(utc_date).as_deref(), Some(TODAY));
    assert!(events[1].actual_at >= Some(now()));
}

#[tokio::test]
async fn only_the_fields_sent_change() {
    let w = world().await;
    let mut first = call("orders");
    first.release_notes = Some("Notes".to_owned());
    first.tags = Some(BTreeMap::from([("a".to_owned(), "1".to_owned())]));
    let made = w.ok(first.clone()).await;
    let same = w.ok(first).await;
    assert_eq!(same.version.etag(), made.version.etag(), "nothing changed");
    let mut notes_only = call("orders");
    notes_only.release_notes = Some("Better".to_owned());
    let changed = w.ok(notes_only).await;
    assert_eq!(changed.version.release_notes.as_deref(), Some("Better"));
    assert_eq!(changed.version.tags["a"], "1");
    assert_ne!(changed.version.etag(), made.version.etag());
}

/// Rule 2 of the design: what a call does in each state of the stage.
#[tokio::test]
async fn a_repeated_release_records_nothing_and_another_date_is_refused() {
    let w = world().await;
    let made = w.ok(at("prod", None, None)).await;
    for same in [None, Some(TODAY)] {
        w.ok(at("prod", same, None)).await;
    }
    assert!(matches!(
        w.register(at("prod", Some(YESTERDAY), None)).await,
        Err(ReleaseError::AlreadyReleased(at)) if at == now()
    ));
    // A plan for a released stage: the release stands.
    w.ok(at("prod", Some(TOMORROW), Some("planned"))).await;
    assert_eq!(w.history(&made.version.id).await.len(), 1);
}

#[tokio::test]
async fn a_refused_date_leaves_the_notes_alone() {
    let w = world().await;
    w.ok(at("prod", None, None)).await;
    let mut wrong = at("prod", Some(YESTERDAY), None);
    wrong.release_notes = Some("Must not be stored".to_owned());
    assert!(w.register(wrong).await.is_err());
    assert_eq!(w.ok(call("orders")).await.version.release_notes, None);
}

#[tokio::test]
async fn a_plan_moves_and_is_followed_by_the_release() {
    let w = world().await;
    let plan = |date| at("prod", Some(date), Some("planned"));
    let made = w.ok(plan(TOMORROW)).await;
    w.ok(plan(TOMORROW)).await;
    assert_eq!(w.history(&made.version.id).await.len(), 1);
    w.ok(plan("2027-02-01")).await;
    w.ok(at("prod", None, None)).await;
    let kinds: Vec<EventKind> = w
        .history(&made.version.id)
        .await
        .iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(
        kinds,
        [EventKind::Planned, EventKind::Planned, EventKind::Released]
    );
}

#[tokio::test]
async fn a_skipped_stage_takes_a_release_but_no_plan() {
    let w = world().await;
    let made = w.ok(call("orders")).await;
    let skip = NewStageEvent {
        stage_id: w.store.stages_of(&w.project)[0].id.clone(),
        kind: EventKind::Skipped,
        planned_date: None,
        actual_at: None,
        reason: Some("hotfix".to_owned()),
        supersedes: None,
    };
    w.events
        .record(&w.who, &made.version.id, Some("skip-key-1"), skip)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(matches!(
        w.register(at("int", Some(TOMORROW), Some("planned"))).await,
        Err(ReleaseError::Conflict(_))
    ));
    w.ok(at("int", None, None)).await;
    assert_eq!(w.history(&made.version.id).await.len(), 2);
}

#[tokio::test]
async fn broken_rules_are_listed_together_and_store_nothing() {
    let w = world().await;
    let (pointers, _) = w
        .refused(NewRelease {
            project: "nope".to_owned(),
            service: " x".to_owned(),
            version: "no spaces".to_owned(),
            date: Some("tomorrow".to_owned()),
            kind: Some("skipped".to_owned()),
            tags: Some(BTreeMap::from([("BAD KEY".to_owned(), "1".to_owned())])),
            ..NewRelease::default()
        })
        .await;
    for expected in ["/project", "/service", "/version", "/date", "/kind"] {
        assert!(pointers.iter().any(|p| p == expected), "{pointers:?}");
    }
    assert!(
        pointers.iter().any(|p| p.starts_with("/tags")),
        "{pointers:?}"
    );
    for (input, pointer) in [
        (at("prod", Some(TOMORROW), None), "/date"),
        (at("prod", Some("2027-02-30"), None), "/date"),
        (at("prod", None, Some("planned")), "/date"),
        (
            NewRelease {
                date: Some(TODAY.to_owned()),
                ..call("orders")
            },
            "/date",
        ),
        (
            NewRelease {
                kind: Some("released".to_owned()),
                ..call("orders")
            },
            "/kind",
        ),
        (call("nul\0name"), "/service"),
    ] {
        assert_eq!(w.refused(input).await.0, [pointer]);
    }
    let (pointers, allowed) = w.refused(at("nope", None, None)).await;
    assert_eq!(pointers, ["/stage"]);
    assert_eq!(allowed, ["int", "prod"]);
    assert!(w.service_names().await.is_empty());
}

#[tokio::test]
async fn archived_things_are_not_restored() {
    let w = world().await;
    let made = w.ok(call("orders")).await;
    let archive = VersionPatch {
        archived: Some(true),
        ..VersionPatch::default()
    };
    w.versions
        .update(
            &w.who,
            &made.version.id,
            Some(&made.version.etag()),
            archive,
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(matches!(
        w.register(call("orders")).await,
        Err(ReleaseError::VersionArchived)
    ));

    let service = w
        .services
        .get(&w.who, &made.version.service_id)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let archive = ServicePatch {
        archived: Some(true),
        ..ServicePatch::default()
    };
    w.services
        .update(&w.who, &service.id, Some(&service.etag()), archive)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let other_version = NewRelease {
        version: "2.0.0".to_owned(),
        ..call("orders")
    };
    assert!(matches!(
        w.register(other_version).await,
        Err(ReleaseError::Conflict(_))
    ));

    let project = w
        .projects
        .get(&w.who, &w.project)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let archive = ProjectPatch {
        archived: Some(true),
        ..ProjectPatch::default()
    };
    w.projects
        .update(&w.who, &w.project, Some(&project.etag()), archive)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(matches!(
        w.register(call("billing")).await,
        Err(ReleaseError::Conflict(_))
    ));
}

#[tokio::test]
async fn a_new_service_beyond_the_quota_is_refused_and_an_old_one_is_not() {
    let w = world().await;
    w.ok(call("orders")).await;
    let quotas = Quotas::new(
        Arc::new(Used(1)),
        QuotaLimits {
            services: 1,
            ..QuotaLimits::default()
        },
    );
    let limited = Releases::new(
        w.store.clone(),
        Arc::new(FixedClock(now())),
        Arc::new(Audited::default()),
    )
    .with_quotas(Arc::new(quotas));
    assert!(matches!(
        limited.register(&w.who, call("billing")).await,
        Err(ReleaseError::Quota(_))
    ));
    assert!(limited.register(&w.who, call("orders")).await.is_ok());
    assert_eq!(w.service_names().await, ["orders"]);
}

#[tokio::test]
async fn another_tenants_project_looks_like_one_that_does_not_exist() {
    let w = world().await;
    let other = context(OTHER, "other");
    let mut answers = Vec::new();
    for project in [
        w.project.as_str(),
        "shop",
        "99999999-9999-4999-8999-999999999999",
    ] {
        let input = NewRelease {
            project: project.to_owned(),
            ..at("prod", None, None)
        };
        answers.push(format!(
            "{:?}",
            w.releases.register(&other, input).await.err()
        ));
    }
    assert!(answers[0].contains("/project"), "{answers:?}");
    assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
    assert!(w.service_names().await.is_empty());
}

impl World {
    async fn semver_only(&self, service_id: &str) {
        let current = self.services.get(&self.who, service_id).await.unwrap();
        let patch = ServicePatch {
            version_rule: Some(VersionRuleInput {
                format: "semver".to_owned(),
                pattern: None,
            }),
            ..ServicePatch::default()
        };
        self.services
            .update(&self.who, service_id, Some(&current.etag()), patch)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn the_rule_of_the_service_holds_for_a_release_call() {
    let w = world().await;
    let old = w
        .ok(NewRelease {
            version: "old-1".to_owned(),
            ..call("orders")
        })
        .await;
    let service = old.version.service_id.clone();
    w.semver_only(&service).await;

    let refused = w
        .register(NewRelease {
            version: "v2".to_owned(),
            ..at("prod", None, None)
        })
        .await;
    assert_eq!(
        refused.unwrap_err(),
        ReleaseError::Invalid {
            problems: vec![FieldProblem {
                pointer: "/version".to_owned(),
                message: "must be a SemVer 2.0.0 version".to_owned(),
            }],
            allowed: vec![],
        }
    );
    // An existing version can still be released.
    let released = w
        .ok(NewRelease {
            version: "old-1".to_owned(),
            ..at("prod", None, None)
        })
        .await;
    assert!(!released.created);
}

// ---- after a rollback (REQ-VER-013) ----

impl World {
    async fn rolled_back(&self, version: &str, at: Option<&str>) {
        let stage = self.history(version).await[0].stage_id.clone();
        let input = NewStageEvent {
            stage_id: stage,
            kind: EventKind::RolledBack,
            planned_date: None,
            actual_at: at.map(str::to_owned),
            reason: Some("errors".to_owned()),
            supersedes: None,
        };
        let key = format!("rollback-{}", self.history(version).await.len());
        self.events
            .record(&self.who, version, Some(&key), input)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
    }
}

#[tokio::test]
async fn a_call_without_a_date_or_with_todays_releases_a_rolled_back_stage_again() {
    for date in [None, Some(TODAY)] {
        let w = world().await;
        let version = w.ok(at("prod", Some("2027-01-10"), None)).await.version.id;
        w.rolled_back(&version, Some("2027-01-12T08:00:00Z")).await;
        w.ok(at("prod", date, None)).await;
        let events = w.history(&version).await;
        assert_eq!(events.len(), 3, "{date:?}");
        assert_eq!(events[2].kind, EventKind::Released);
        assert_eq!(events[2].actual_at, Some(events[2].recorded_at));
        // Published again: repeating records nothing.
        w.ok(at("prod", date, None)).await;
        assert_eq!(w.history(&version).await.len(), 3);
        // So does the date of the earlier release, and any other is refused.
        w.ok(at("prod", Some("2027-01-10"), None)).await;
        assert_eq!(w.history(&version).await.len(), 3);
        let other = w.register(at("prod", Some("2027-01-11"), None)).await;
        assert!(
            matches!(other, Err(ReleaseError::AlreadyReleased(_))),
            "{other:?}"
        );
    }
}

#[tokio::test]
async fn a_call_about_an_earlier_time_of_a_rolled_back_stage_records_nothing() {
    let w = world().await;
    let version = w.ok(at("prod", Some("2027-01-10"), None)).await.version.id;
    w.rolled_back(&version, Some("2027-01-12T00:00:00Z")).await;
    // The date of the release, and a plan.
    w.ok(at("prod", Some("2027-01-10"), None)).await;
    w.ok(at("prod", Some(TOMORROW), Some("planned"))).await;
    assert_eq!(w.history(&version).await.len(), 2);
    // Midnight of these days is not after the rollback.
    for date in ["2027-01-09", "2027-01-12"] {
        let refused = w.register(at("prod", Some(date), None)).await;
        assert!(
            matches!(refused, Err(ReleaseError::AlreadyReleased(_))),
            "{date}: {refused:?}"
        );
    }
    // A later day is a release at that time.
    w.ok(at("prod", Some(YESTERDAY), None)).await;
    let events = w.history(&version).await;
    assert_eq!(events.len(), 3);
    assert_eq!(
        events[2].actual_at,
        parse_rfc3339(&format!("{YESTERDAY}T00:00:00Z"))
    );
}
