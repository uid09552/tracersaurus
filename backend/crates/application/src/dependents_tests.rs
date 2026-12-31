//! Use-case tests for the stage filter of the dependents (REQ-PKG-010,
//! REQ-DEP-010), against the in-memory repository and a canned traversal.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tracersaurus_domain::{EventKind, Role, StageState, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    dependents::{
        DependentError, DependentQuery, DependentRepository, DependentRow, DependentSet,
        DependentTarget, Dependents, Published,
    },
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    services::{NewService, Services},
    stage_events::{NewStageEvent, StageEvents, StageStatusItem},
    stage_rules::Requirement,
    testing::InMemoryProjects,
    versions::{VersionPut, Versions},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

/// Every target has the one dependent.
struct One(DependentRow, Vec<(StageStatusItem, SystemTime)>);

impl DependentRepository for One {
    fn find<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a DependentTarget,
        _: bool,
    ) -> std::pin::Pin<
        Box<dyn Future<Output = Result<Option<DependentSet>, DependentError>> + Send + 'a>,
    > {
        Box::pin(async move {
            Ok(Some(DependentSet {
                rows: vec![self.0.clone()],
                truncated: false,
            }))
        })
    }

    fn published_at<'a>(
        &'a self,
        _: &'a TenantId,
        versions: &'a [String],
        at: SystemTime,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<Published, DependentError>> + Send + 'a>>
    {
        let stages: Vec<StageStatusItem> = self
            .1
            .iter()
            .filter(|(_, since)| *since <= at)
            .map(|(stage, _)| stage.clone())
            .collect();
        let released = stages.first().and_then(|s| s.actual_at);
        Box::pin(async move {
            Ok(versions
                .iter()
                .filter(|_| !stages.is_empty())
                .map(|id| (id.clone(), (stages.clone(), released)))
                .collect())
        })
    }
}

#[tokio::test]
async fn the_stage_filter_keeps_published_versions_only() {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let who = AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|_| unreachable!()),
        tenant: TenantName::new("acme").unwrap_or_else(|_| unreachable!()),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    };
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
    let service = Services::new(store.clone(), clock.clone(), Arc::new(Quiet))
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
    let version = Versions::new(store.clone(), clock.clone(), Arc::new(Quiet))
        .put(&who, &service, "2.5.0", None, VersionPut::default())
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .0
        .id;
    let stage = store.stages_of(&project)[0].id.clone();
    let events = Arc::new(StageEvents::new(store.clone(), clock, Arc::new(Quiet)));
    let dependents = Dependents::new(
        Arc::new(One(
            DependentRow {
                service_version_id: version.clone(),
                service_id: service,
                service_name: "orders".to_owned(),
                project_id: project,
                project_name: "shop".to_owned(),
                version: "2.5.0".to_owned(),
                archived: false,
                direct: true,
                path: vec![],
            },
            vec![],
        )),
        events.clone(),
    );
    let query = || DependentQuery {
        transitive: false,
        project_id: None,
        stage_id: Some(stage.clone()),
        include_archived: false,
        limit: 50,
        after: None,
        as_of: None,
    };
    let mut found = Vec::new();
    for (n, kind) in [
        EventKind::Released,
        EventKind::RolledBack,
        EventKind::Released,
    ]
    .into_iter()
    .enumerate()
    {
        let input = NewStageEvent {
            stage_id: stage.clone(),
            kind,
            planned_date: None,
            actual_at: None,
            reason: Some("because".to_owned()),
            supersedes: None,
        };
        events
            .record(&who, &version, Some(&format!("dependents-key-{n}")), input)
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        let of_package = dependents
            .of_package(&who, &version, query())
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        let of_version = dependents
            .of_service_version(&who, &version, query())
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        found.push((of_package.items.len(), of_version.items.len()));
    }
    assert_eq!(found, [(1, 1), (0, 0), (1, 1)]);
}

/// REQ-PKG-011: with a date, the publications of that time decide, archived
/// versions count, and the date needs a stage.
#[tokio::test]
async fn the_dependents_of_a_past_date_come_from_the_publications_then() {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let events = Arc::new(StageEvents::new(store, clock, Arc::new(Quiet)));
    let released = UNIX_EPOCH + Duration::from_secs(1_000);
    let version = "5f0c1d2e-3f4a-4b5c-8d6e-7f8a9b0c1d2e".to_owned();
    let dependents = Dependents::new(
        Arc::new(One(
            DependentRow {
                service_version_id: version.clone(),
                service_id: "service".to_owned(),
                service_name: "orders".to_owned(),
                project_id: "project".to_owned(),
                project_name: "shop".to_owned(),
                version: "2.5.0".to_owned(),
                archived: true,
                direct: true,
                path: vec![],
            },
            vec![(
                StageStatusItem {
                    stage_id: "prod".to_owned(),
                    stage_name: "prod".to_owned(),
                    requirement: Requirement::Mandatory,
                    state: StageState::Released,
                    planned_date: None,
                    actual_at: Some(released),
                    rolled_back_at: None,
                },
                released,
            )],
        )),
        events,
    );
    let who = AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|_| unreachable!()),
        tenant: TenantName::new("acme").unwrap_or_else(|_| unreachable!()),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Viewer".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    };
    let query = |stage: Option<&str>, at: u64| DependentQuery {
        transitive: false,
        project_id: None,
        stage_id: stage.map(str::to_owned),
        include_archived: false,
        limit: 50,
        after: None,
        as_of: Some(UNIX_EPOCH + Duration::from_secs(at)),
    };
    for (stage, at, expected) in [("prod", 999, 0), ("prod", 1_000, 1), ("test", 2_000, 0)] {
        let page = dependents
            .of_package(&who, &version, query(Some(stage), at))
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        assert_eq!(page.items.len(), expected, "{stage} at {at}");
        assert_eq!(page.archived_hidden, None);
        if let Some(item) = page.items.first() {
            assert_eq!(item.released_at, Some(released));
            assert_eq!(item.stages.len(), 1);
        }
    }
    let refused = dependents
        .of_package(&who, &version, query(None, 2_000))
        .await;
    assert_eq!(refused, Err(DependentError::StageRequired));
}
