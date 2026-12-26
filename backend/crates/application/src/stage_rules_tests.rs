//! Use-case tests for stage rules (REQ-SVC-005, REQ-SVC-006), against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    services::{NewService, Services},
    stage_rules::{Requirement, RuleInput, StageRuleError, StageRules},
    stages::{StageChange, Stages},
    testing::InMemoryProjects,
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
    projects: Projects,
    stages: Stages,
    services: Services,
    rules: StageRules,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    World {
        projects: Projects::new(store.clone(), clock.clone(), Arc::new(Quiet)),
        stages: Stages::new(store.clone(), clock.clone(), Arc::new(Quiet)),
        services: Services::new(store.clone(), clock.clone(), Arc::new(Quiet)),
        rules: StageRules::new(store, Arc::new(Quiet)),
    }
}

/// A project with its default stages (dev, qa, prod) and one service; returns
/// the service ID and the stage IDs by name.
async fn seed(
    w: &World,
    who: &AuthContext,
    project: &str,
) -> (String, String, BTreeMap<String, String>) {
    let made = w
        .projects
        .create(
            who,
            NewProject {
                name: project.to_owned(),
                description: None,
                labels: vec![],
                stages: None,
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let stages = w
        .stages
        .list(who, &made.project.id, false)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .into_iter()
        .map(|s| (s.name, s.id))
        .collect();
    let service = w
        .services
        .create(
            who,
            &made.project.id,
            NewService {
                name: "orders".to_owned(),
                description: None,
                purl: None,
                tags: BTreeMap::new(),
                version_rule: None,
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    (service.id, made.project.id, stages)
}

fn rule(stage: &str, requirement: Requirement) -> RuleInput {
    RuleInput {
        stage_id: stage.to_owned(),
        requirement,
    }
}

fn pairs(
    view: &crate::stage_rules::RulesView,
    stages: &BTreeMap<String, String>,
) -> Vec<(String, Requirement)> {
    view.items
        .iter()
        .map(|i| {
            let name = stages
                .iter()
                .find(|(_, id)| **id == i.stage_id)
                .map_or("?", |(n, _)| n.as_str());
            (name.to_owned(), i.requirement)
        })
        .collect()
}

use Requirement::{Mandatory, Optional};

#[tokio::test]
async fn a_stage_without_a_rule_is_optional() {
    let (w, me) = (world(), context(ACME, "acme"));
    let (service, _, stages) = seed(&w, &me, "shop").await;
    let view = w
        .rules
        .get(&me, &service)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(
        pairs(&view, &stages),
        [
            ("dev".into(), Optional),
            ("qa".into(), Optional),
            ("prod".into(), Optional)
        ]
    );
    assert_eq!(view.etag(), "\"0\"");
}

#[tokio::test]
async fn rules_are_replaced_as_a_whole() {
    let (w, me) = (world(), context(ACME, "acme"));
    let (service, _, stages) = seed(&w, &me, "shop").await;
    let first = w
        .rules
        .set(
            &me,
            &service,
            Some("\"0\""),
            vec![rule(&stages["prod"], Mandatory)],
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(first.etag(), "\"1\"");
    assert_eq!(
        pairs(&first, &stages),
        [
            ("dev".into(), Optional),
            ("qa".into(), Optional),
            ("prod".into(), Mandatory)
        ]
    );
    let second = w
        .rules
        .set(
            &me,
            &service,
            Some("\"1\""),
            vec![rule(&stages["qa"], Mandatory)],
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(
        pairs(&second, &stages),
        [
            ("dev".into(), Optional),
            ("qa".into(), Mandatory),
            ("prod".into(), Optional)
        ]
    );
    assert_eq!(w.rules.get(&me, &service).await.ok(), Some(second));
}

#[tokio::test]
async fn the_checks_run_in_the_promised_order() {
    let (w, me, other) = (world(), context(ACME, "acme"), context(OTHER, "other"));
    let (service, _, stages) = seed(&w, &me, "shop").await;
    let ok = vec![rule(&stages["prod"], Mandatory)];
    let set = |who: &AuthContext, id: &str, m: Option<&str>, body: Vec<RuleInput>| {
        let (who, id, m) = (who.clone(), id.to_owned(), m.map(str::to_owned));
        let rules = &w.rules;
        async move { rules.set(&who, &id, m.as_deref(), body).await.err() }
    };
    assert_eq!(
        set(&other, &service, Some("\"0\""), ok.clone()).await,
        Some(StageRuleError::NotFound)
    );
    assert_eq!(
        set(&me, "nope", Some("\"0\""), ok.clone()).await,
        Some(StageRuleError::NotFound)
    );
    assert_eq!(
        set(&me, &service, None, ok.clone()).await,
        Some(StageRuleError::PreconditionRequired)
    );
    assert_eq!(
        set(&me, &service, Some("*"), ok.clone()).await,
        Some(StageRuleError::BadIfMatch)
    );
    assert_eq!(
        set(&me, &service, Some("\"7\""), ok.clone()).await,
        Some(StageRuleError::PreconditionFailed)
    );
    // a stale ETag wins over a bad body
    let bad = vec![rule("00000000-0000-4000-8000-0000000000ff", Mandatory)];
    assert_eq!(
        set(&me, &service, Some("\"7\""), bad).await,
        Some(StageRuleError::PreconditionFailed)
    );
}

#[tokio::test]
async fn only_active_stages_of_the_services_project_are_accepted() {
    let (w, me) = (world(), context(ACME, "acme"));
    let (service, project, stages) = seed(&w, &me, "shop").await;
    let (_, billing) = {
        let made = w
            .projects
            .create(
                &me,
                NewProject {
                    name: "billing".to_owned(),
                    description: None,
                    labels: vec![],
                    stages: None,
                },
            )
            .await
            .unwrap_or_else(|e| unreachable!("{e:?}"));
        let list = w
            .stages
            .list(&me, &made.project.id, false)
            .await
            .unwrap_or_default();
        (made.project.id, list)
    };
    let foreign = billing.first().map(|s| s.id.clone()).unwrap_or_default();
    let archived = stages["qa"].clone();
    let change = StageChange {
        archived: Some(true),
        ..StageChange::default()
    };
    assert!(
        w.stages
            .update(&me, &project, &archived, change)
            .await
            .is_ok()
    );
    let cases: Vec<(&str, Vec<RuleInput>)> = vec![
        ("foreign stage", vec![rule(&foreign, Mandatory)]),
        (
            "unknown stage",
            vec![rule("00000000-0000-4000-8000-0000000000ff", Mandatory)],
        ),
        ("not an id", vec![rule("x", Mandatory)]),
        ("archived stage", vec![rule(&stages["qa"], Mandatory)]),
        (
            "duplicate",
            vec![
                rule(&stages["dev"], Mandatory),
                rule(&stages["dev"], Optional),
            ],
        ),
    ];
    for (what, body) in cases {
        let error = w.rules.set(&me, &service, Some("\"0\""), body).await.err();
        match error {
            Some(StageRuleError::Invalid(p)) => assert_eq!(p.len(), 1, "{what}: {p:?}"),
            other => unreachable!("{what}: {other:?}"),
        }
    }
    // a failed replace changes nothing
    let view = w
        .rules
        .get(&me, &service)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(view.etag(), "\"0\"");
}

#[tokio::test]
async fn an_archived_stage_is_not_returned_and_at_most_20_rules_are_accepted() {
    let (w, me) = (world(), context(ACME, "acme"));
    let (service, project, stages) = seed(&w, &me, "shop").await;
    let change = StageChange {
        archived: Some(true),
        ..StageChange::default()
    };
    assert!(
        w.stages
            .update(&me, &project, &stages["qa"], change)
            .await
            .is_ok()
    );
    let view = w
        .rules
        .get(&me, &service)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(
        pairs(&view, &stages),
        [("dev".into(), Optional), ("prod".into(), Optional)]
    );
    let too_many: Vec<RuleInput> = (0..21).map(|_| rule(&stages["dev"], Optional)).collect();
    assert!(matches!(
        w.rules
            .set(&me, &service, Some("\"0\""), too_many)
            .await
            .err(),
        Some(StageRuleError::Invalid(_))
    ));
    assert!(
        w.rules
            .set(&me, &service, Some("\"0\""), vec![])
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn another_tenant_cannot_read_rules() {
    let (w, me, other) = (world(), context(ACME, "acme"), context(OTHER, "other"));
    let (service, _, _) = seed(&w, &me, "shop").await;
    assert_eq!(
        w.rules.get(&other, &service).await.err(),
        Some(StageRuleError::NotFound)
    );
    assert_eq!(
        w.rules.get(&me, "x").await.err(),
        Some(StageRuleError::NotFound)
    );
}
