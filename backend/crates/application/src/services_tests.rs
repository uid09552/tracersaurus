//! Use-case tests for services (REQ-SVC-001 to 004), against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, TenantId, TenantName, VersionRule};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects, SortField},
    services::{NewService, ServiceError, ServicePatch, ServiceQuery, Services, VersionRuleInput},
    testing::InMemoryProjects,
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
    projects: Projects,
    services: Services,
    events: Arc<Events>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let events = Arc::new(Events::default());
    World {
        projects: Projects::new(store.clone(), clock.clone(), events.clone()),
        services: Services::new(store, clock, events.clone()),
        events,
    }
}

async fn project(w: &World, who: &AuthContext, name: &str) -> String {
    let made = w
        .projects
        .create(
            who,
            NewProject {
                name: name.to_owned(),
                description: None,
                labels: vec![],
                stages: None,
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    made.project.id
}

fn new(name: &str) -> NewService {
    NewService {
        name: name.to_owned(),
        description: None,
        purl: None,
        tags: BTreeMap::new(),
        version_rule: None,
    }
}

fn tagged(name: &str, key: &str, value: &str) -> NewService {
    NewService {
        tags: BTreeMap::from([(key.to_owned(), value.to_owned())]),
        version_rule: None,
        ..new(name)
    }
}

fn query() -> ServiceQuery {
    ServiceQuery {
        q: None,
        name: None,
        tags: vec![],
        sort: SortField::Name,
        descending: false,
        limit: 50,
        after: None,
    }
}

async fn names(w: &World, who: &AuthContext, project: &str, q: ServiceQuery) -> Vec<String> {
    w.services
        .list(who, project, q)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .into_iter()
        .map(|s| s.name)
        .collect()
}

fn pointers(error: ServiceError) -> Vec<String> {
    match error {
        ServiceError::Invalid(p) => p.into_iter().map(|p| p.pointer).collect(),
        other => vec![format!("not Invalid: {other:?}")],
    }
}

#[tokio::test]
async fn a_service_is_registered_with_tags_and_a_purl() {
    let (w, me) = (world(), context(ACME, "acme"));
    let p = project(&w, &me, "shop").await;
    let input = NewService {
        purl: Some("pkg:generic/acme/orders".to_owned()),
        ..tagged("orders", "team", "checkout")
    };
    let made = w.services.create(&me, &p, input).await;
    let made = made.unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(made.project_id, p);
    assert_eq!(made.tags.get("team").map(String::as_str), Some("checkout"));
    assert_eq!(made.purl.as_deref(), Some("pkg:generic/acme/orders"));
    assert!(!made.archived);
    let events = w
        .events
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(
        events.last().and_then(|e| e.resource.as_deref()),
        Some("service")
    );
}

#[tokio::test]
async fn broken_rules_are_all_reported() {
    let (w, me) = (world(), context(ACME, "acme"));
    let p = project(&w, &me, "shop").await;
    let input = NewService {
        purl: Some("pkg:generic/acme/orders@1.0.0".to_owned()),
        ..tagged(" ", "Team", "x")
    };
    let error = w.services.create(&me, &p, input).await.err();
    let got = pointers(error.unwrap_or(ServiceError::NotFound));
    assert!(got.contains(&"/name".to_owned()), "{got:?}");
    assert!(got.contains(&"/purl".to_owned()), "{got:?}");
    assert!(got.contains(&"/tags/Team".to_owned()), "{got:?}");
}

#[tokio::test]
async fn a_name_is_unique_per_project_not_across_projects() {
    let (w, me) = (world(), context(ACME, "acme"));
    let (shop, billing) = (
        project(&w, &me, "shop").await,
        project(&w, &me, "billing").await,
    );
    assert!(w.services.create(&me, &shop, new("orders")).await.is_ok());
    assert_eq!(
        w.services.create(&me, &shop, new("orders")).await.err(),
        Some(ServiceError::Conflict)
    );
    assert!(
        w.services
            .create(&me, &billing, new("orders"))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn an_unknown_or_foreign_project_is_not_found() {
    let (w, me, other) = (world(), context(ACME, "acme"), context(OTHER, "other"));
    let p = project(&w, &me, "shop").await;
    for who in [&other] {
        assert_eq!(
            w.services.create(who, &p, new("x")).await.err(),
            Some(ServiceError::NotFound)
        );
        assert_eq!(
            w.services.list(who, &p, query()).await.err(),
            Some(ServiceError::NotFound)
        );
    }
    assert_eq!(
        w.services.create(&me, "not-an-id", new("x")).await.err(),
        Some(ServiceError::NotFound)
    );
}

#[tokio::test]
async fn services_are_found_by_name_and_tags() {
    let (w, me) = (world(), context(ACME, "acme"));
    let p = project(&w, &me, "shop").await;
    for s in [
        tagged("orders", "team", "checkout"),
        tagged("order-history", "team", "data"),
        tagged("cart", "team", "checkout"),
    ] {
        assert!(w.services.create(&me, &p, s).await.is_ok());
    }
    let q = |f: fn(&mut ServiceQuery)| {
        let mut q = query();
        f(&mut q);
        q
    };
    assert_eq!(
        names(&w, &me, &p, q(|q| q.q = Some("ORDER".to_owned()))).await,
        ["order-history", "orders"]
    );
    assert_eq!(
        names(&w, &me, &p, q(|q| q.name = Some("orders".to_owned()))).await,
        ["orders"]
    );
    assert_eq!(
        names(
            &w,
            &me,
            &p,
            q(|q| q.tags = vec!["team:checkout".to_owned()])
        )
        .await,
        ["cart", "orders"]
    );
    assert_eq!(
        names(&w, &me, &p, q(|q| q.tags = vec!["team".to_owned()])).await,
        ["cart", "order-history", "orders"]
    );
    assert_eq!(
        names(
            &w,
            &me,
            &p,
            q(|q| q.tags = vec!["team:checkout".to_owned(), "team:data".to_owned()])
        )
        .await,
        Vec::<String>::new()
    );
    let bad = q(|q| q.tags = vec!["Team:x".to_owned()]);
    assert_eq!(
        pointers(
            w.services
                .list(&me, &p, bad)
                .await
                .err()
                .unwrap_or(ServiceError::NotFound)
        ),
        ["#/query/tag"]
    );
}

#[tokio::test]
async fn archived_services_are_left_out_of_the_list_but_keep_their_name() {
    let (w, me) = (world(), context(ACME, "acme"));
    let p = project(&w, &me, "shop").await;
    let made = w.services.create(&me, &p, new("orders")).await;
    let made = made.unwrap_or_else(|e| unreachable!("{e:?}"));
    let patch = ServicePatch {
        archived: Some(true),
        ..ServicePatch::default()
    };
    let etag = made.etag();
    assert!(
        w.services
            .update(&me, &made.id, Some(&etag), patch)
            .await
            .is_ok()
    );
    assert!(names(&w, &me, &p, query()).await.is_empty());
    assert_eq!(
        w.services.create(&me, &p, new("orders")).await.err(),
        Some(ServiceError::Conflict)
    );
}

#[tokio::test]
async fn update_checks_in_the_promised_order() {
    let (w, me, other) = (world(), context(ACME, "acme"), context(OTHER, "other"));
    let p = project(&w, &me, "shop").await;
    let made = w.services.create(&me, &p, new("orders")).await;
    let made = made.unwrap_or_else(|e| unreachable!("{e:?}"));
    let id = made.id.clone();
    let empty = ServicePatch::default();
    let bad_tags = ServicePatch {
        tags: Some(BTreeMap::from([("Bad".to_owned(), String::new())])),
        version_rule: None,
        ..ServicePatch::default()
    };
    let up = |who: &AuthContext, id: &str, m: Option<&str>, p: ServicePatch| {
        let (who, id, m) = (who.clone(), id.to_owned(), m.map(str::to_owned));
        let services = &w.services;
        async move { services.update(&who, &id, m.as_deref(), p).await }
    };
    assert_eq!(
        up(&other, &id, Some("\"1\""), empty.clone()).await.err(),
        Some(ServiceError::NotFound)
    );
    assert_eq!(
        up(&me, "nope", None, empty.clone()).await.err(),
        Some(ServiceError::NotFound)
    );
    assert_eq!(
        up(&me, &id, None, empty.clone()).await.err(),
        Some(ServiceError::PreconditionRequired)
    );
    assert_eq!(
        up(&me, &id, Some("W/\"1\""), empty.clone()).await.err(),
        Some(ServiceError::BadIfMatch)
    );
    assert_eq!(
        up(&me, &id, Some("\"1\""), empty.clone()).await.err(),
        Some(ServiceError::PreconditionFailed)
    );
    let etag = made.etag();
    assert_eq!(
        pointers(
            up(&me, &id, Some(&etag), empty)
                .await
                .err()
                .unwrap_or(ServiceError::NotFound)
        ),
        [""]
    );
    assert_eq!(
        pointers(
            up(&me, &id, Some(&etag), bad_tags)
                .await
                .err()
                .unwrap_or(ServiceError::NotFound)
        ),
        ["/tags/Bad"]
    );
    let ok = ServicePatch {
        description: Some("d".to_owned()),
        purl: Some("pkg:generic/x/y".to_owned()),
        tags: Some(BTreeMap::from([("k".to_owned(), "v".to_owned())])),
        ..ServicePatch::default()
    };
    let updated = up(&me, &id, Some(&etag), ok)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_ne!(updated.etag(), etag);
    assert_eq!(updated.tags.len(), 1);
    assert_eq!(updated.description.as_deref(), Some("d"));
    // the old ETag is stale now
    assert_eq!(
        up(
            &me,
            &id,
            Some(&etag),
            ServicePatch {
                archived: Some(true),
                ..ServicePatch::default()
            }
        )
        .await
        .err(),
        Some(ServiceError::PreconditionFailed)
    );
}

#[tokio::test]
async fn another_tenant_cannot_read_a_service() {
    let (w, me, other) = (world(), context(ACME, "acme"), context(OTHER, "other"));
    let p = project(&w, &me, "shop").await;
    let made = w.services.create(&me, &p, new("orders")).await;
    let made = made.unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(w.services.get(&me, &made.id).await.is_ok());
    assert_eq!(
        w.services.get(&other, &made.id).await.err(),
        Some(ServiceError::NotFound)
    );
    assert_eq!(
        w.services.get(&me, "x").await.err(),
        Some(ServiceError::NotFound)
    );
}

fn rule(format: &str, pattern: Option<&str>) -> Option<VersionRuleInput> {
    Some(VersionRuleInput {
        format: format.to_owned(),
        pattern: pattern.map(str::to_owned),
    })
}

#[tokio::test]
async fn a_version_rule_is_set_replaced_and_removed() {
    let w = world();
    let who = context(ACME, "acme");
    let shop = project(&w, &who, "shop").await;
    let mut input = new("orders");
    input.version_rule = rule("semver", None);
    let made = w.services.create(&who, &shop, input).await.unwrap();
    assert_eq!(made.version_rule, Some(VersionRule::SemVer));

    let patch = |version_rule| ServicePatch {
        version_rule,
        ..ServicePatch::default()
    };
    let changed = w
        .services
        .update(
            &who,
            &made.id,
            Some(&made.etag()),
            patch(rule("regex", Some("v[0-9]+"))),
        )
        .await
        .unwrap();
    assert_eq!(changed.version_rule, VersionRule::pattern("v[0-9]+").ok());
    // Another change leaves the rule alone.
    let described = w
        .services
        .update(
            &who,
            &made.id,
            Some(&changed.etag()),
            ServicePatch {
                description: Some("x".to_owned()),
                ..ServicePatch::default()
            },
        )
        .await
        .unwrap();
    assert!(described.version_rule.is_some());
    let cleared = w
        .services
        .update(
            &who,
            &made.id,
            Some(&described.etag()),
            patch(rule("none", None)),
        )
        .await
        .unwrap();
    assert_eq!(cleared.version_rule, None);
}

#[tokio::test]
async fn a_bad_version_rule_is_refused_at_its_field() {
    let w = world();
    let who = context(ACME, "acme");
    let shop = project(&w, &who, "shop").await;
    for (input_rule, pointer) in [
        (rule("regex", Some("(")), "/versionRule/pattern"),
        (rule("calver", None), "/versionRule/format"),
        // `none` only removes a rule.
        (rule("none", None), "/versionRule/format"),
    ] {
        let mut input = new("orders");
        input.version_rule = input_rule;
        let refused = w.services.create(&who, &shop, input).await.unwrap_err();
        assert_eq!(pointers(refused), [pointer]);
    }
    let made = w.services.create(&who, &shop, new("orders")).await.unwrap();
    let patch = ServicePatch {
        version_rule: rule("regex", None),
        ..ServicePatch::default()
    };
    let refused = w
        .services
        .update(&who, &made.id, Some(&made.etag()), patch)
        .await
        .unwrap_err();
    assert_eq!(pointers(refused), ["/versionRule/pattern"]);
}
