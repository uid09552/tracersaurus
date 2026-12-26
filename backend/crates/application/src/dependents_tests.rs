//! Use-case tests for the stage filter of the dependents (REQ-PKG-010,
//! REQ-DEP-010), against the in-memory repository and a canned traversal.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{EventKind, Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    dependents::{
        DependentError, DependentQuery, DependentRepository, DependentRow, DependentSet,
        DependentTarget, Dependents,
    },
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    services::{NewService, Services},
    stage_events::{NewStageEvent, StageEvents},
    testing::InMemoryProjects,
    versions::{VersionPut, Versions},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

/// Every target has the one dependent.
struct One(DependentRow);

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
        Arc::new(One(DependentRow {
            service_version_id: version.clone(),
            service_id: service,
            service_name: "orders".to_owned(),
            project_id: project,
            project_name: "shop".to_owned(),
            version: "2.5.0".to_owned(),
            archived: false,
            direct: true,
            path: vec![],
        })),
        events.clone(),
    );
    let query = || DependentQuery {
        transitive: false,
        project_id: None,
        stage_id: Some(stage.clone()),
        include_archived: false,
        limit: 50,
        after: None,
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
