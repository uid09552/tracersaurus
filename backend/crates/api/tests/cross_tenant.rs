//! The cross-tenant harness (task T1.8, security.md item 2).
//!
//! It reads every operation from `api/openapi.yaml` and requires a fixture for
//! each one, so a new operation without a fixture fails the build. A fixture is
//! either a check that a caller of another tenant never sees this tenant's
//! data, or `Pending(task)` for an operation whose route is not built yet. The
//! two stay in step with the code: a pending operation that has a route, and
//! a checked one that has none, both fail.
//!
//! Resource operations (an id in the path) get a `Resource` fixture when their
//! feature is built: seed in tenant A, call with a tenant B token, expect 404.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, TrainApi, api_key_routes, builtin_operations, history_routes,
    project_routes, release_overview_routes, release_routes, router_observed, schedule_routes,
    service_routes, sprint_routes, stage_event_routes, stage_routes, stage_rule_routes,
    staging_routes, train_routes, v1, v1_with_mcp, version_routes, webhook_routes,
};
use tracersaurus_application::{
    api_keys::ApiKeys,
    auth::{AuthError, Authenticator, ClaimSettings, Principal, UserDirectory},
    history::{ChangeItem, ChangeQuery, History, HistoryError, HistoryRepository},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness, TokenVerifier},
    projects::{Actor, ProjectRepository, Projects},
    release_overview::ReleaseOverview,
    releases::Releases,
    schedule::Schedule,
    services::Services,
    sprints::{SprintError, SprintRepository, SprintState, Sprints},
    stage_events::StageEvents,
    stage_rules::StageRules,
    stages::Stages,
    staging_board::StagingBoard,
    testing::{InMemoryProjects, SequentialKeys},
    trains::Trains,
    versions::Versions,
    webhooks::{SigningSecret, SigningSecrets, Webhooks},
};
use tracersaurus_domain::{SprintSchedule, TenantId, TenantName, WebhookPolicy};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const SPEC: &str = include_str!("../../../../api/openapi.yaml");

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

/// What the harness knows about an operation.
enum Fixture {
    /// The answer depends only on the caller. A caller of another tenant gets
    /// their own tenant's answer and nothing of the first tenant's.
    CallerOnly,
    /// A project operation: seeded in tenant A, called as tenant B, it answers
    /// 404 (or, for creating, makes B's own project and leaves A's alone).
    Project,
    /// Data of the caller's own: another tenant never lists, reads or changes it
    /// (a dedicated test: `keys_of_another_tenant_...`, `the_schedule_never_...`).
    Own,
    /// Not built yet (the task that builds it); the route must not exist.
    Pending(&'static str),
}

use Fixture::{CallerOnly, Own, Pending, Project};

/// One entry per `operationId` in the spec.
fn fixtures() -> Vec<(&'static str, Fixture)> {
    vec![
        ("getMe", CallerOnly),
        ("listProjects", Project),
        ("createProject", Project),
        ("getProject", Project),
        ("updateProject", Project),
        ("deleteProject", Project),
        ("getSprintSchedule", Project),
        ("changeSprintSchedule", Project),
        ("listStages", Project),
        ("createStage", Project),
        ("updateStage", Project),
        ("reorderStages", Project),
        ("getStagingBoard", Project),
        ("listTrains", Project),
        ("putTrain", Project),
        ("getTrain", Project),
        ("updateTrain", Project),
        ("listTrainMembers", Project),
        ("addTrainMember", Project),
        ("removeTrainMember", Project),
        ("listVersionTrains", Project),
        ("listMilestones", Project),
        ("putMilestone", Project),
        ("deleteMilestone", Project),
        ("recordMilestoneReached", Project),
        ("getTimeline", Project),
        ("listServices", Project),
        ("createService", Project),
        ("getService", Project),
        ("updateService", Project),
        ("getStageRules", Project),
        ("setStageRules", Project),
        ("listServiceVersions", Project),
        ("putServiceVersion", Project),
        ("registerRelease", Project),
        ("getServiceVersion", Project),
        ("updateServiceVersion", Project),
        ("listStageEvents", Project),
        ("recordStageEvent", Project),
        ("addDependency", Pending("T6.2")),
        ("removeDependency", Pending("T6.2")),
        ("listDependencies", Pending("T6.2")),
        ("getDependencyGraph", Pending("T6.3")),
        ("getSchedule", Own),
        ("listReleases", Own),
        ("getRelease", Project),
        ("listChanges", Own),
        ("createApiKey", Own),
        ("listApiKeys", Own),
        ("revokeApiKey", Own),
        ("uploadSbom", Pending("T7.1")),
        ("listSboms", Pending("T7.1")),
        ("getSbom", Pending("T7.1")),
        ("downloadSbom", Pending("T7.1")),
        ("getPackage", Pending("T8.1")),
        ("searchPackages", Pending("T8.1")),
        ("listPackageDependents", Pending("T8.2")),
        ("listServiceVersionDependents", Pending("T6.3")),
        ("listLabels", Project),
        ("listTagKeys", Pending("T8.1")),
        ("updatePackageTags", Pending("T8.3")),
        // Also with both tools in `tests/webhooks.rs`.
        ("listWebhooks", Project),
        ("createWebhook", Project),
        ("getWebhook", Project),
        ("updateWebhook", Project),
        ("deleteWebhook", Project),
        ("listWebhookDeliveries", Project),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct SpecOperation {
    method: String,
    path: String,
    id: String,
}

fn spec_operations() -> Result<Vec<SpecOperation>, Box<dyn std::error::Error>> {
    let spec: Value = serde_norway::from_str(SPEC)?;
    let mut found = Vec::new();
    for (path, item) in spec["paths"].as_object().ok_or("no paths")? {
        for method in ["get", "put", "post", "patch", "delete"] {
            if let Some(operation) = item.get(method) {
                let id = operation["operationId"]
                    .as_str()
                    .ok_or_else(|| format!("{method} {path} has no operationId"))?;
                found.push(SpecOperation {
                    method: method.to_uppercase(),
                    path: path.clone(),
                    id: id.to_owned(),
                });
            }
        }
    }
    Ok(found)
}

#[test]
fn the_harness_reads_the_spec() -> TestResult {
    let operations = spec_operations()?;
    assert!(operations.iter().any(|o| o.id == "getMe"), "{operations:?}");
    assert!(operations.len() > 20, "{} operations", operations.len());
    Ok(())
}

#[test]
fn every_operation_in_the_spec_has_a_fixture_and_no_fixture_is_stale() -> TestResult {
    let in_spec: BTreeSet<String> = spec_operations()?.into_iter().map(|o| o.id).collect();
    let with_fixture: BTreeSet<String> = fixtures()
        .into_iter()
        .map(|(id, _)| id.to_owned())
        .collect();
    let missing: Vec<_> = in_spec.difference(&with_fixture).collect();
    let stale: Vec<_> = with_fixture.difference(&in_spec).collect();
    assert!(
        missing.is_empty(),
        "operations without a fixture: {missing:?}"
    );
    assert!(
        stale.is_empty(),
        "fixtures for operations not in the spec: {stale:?}"
    );
    Ok(())
}

#[test]
fn pending_means_no_route_and_a_checked_operation_has_one() -> TestResult {
    let mounted: BTreeSet<(String, String)> = builtin_operations()
        .into_iter()
        .chain(project_routes(projects()).operations().iter().cloned())
        .chain(
            sprint_routes(sprints_over(Arc::new(InMemoryProjects::default())))
                .operations()
                .iter()
                .cloned(),
        )
        .chain(stage_routes(stages()).operations().iter().cloned())
        .chain(service_routes(services()).operations().iter().cloned())
        .chain(stage_rule_routes(rules()).operations().iter().cloned())
        .chain(
            version_routes(versions(), events())
                .operations()
                .iter()
                .cloned(),
        )
        .chain(stage_event_routes(events()).operations().iter().cloned())
        .chain(
            release_routes(releases(), events())
                .operations()
                .iter()
                .cloned(),
        )
        .chain(train_routes(train_api()).operations().iter().cloned())
        .chain(api_key_routes(keys()).operations().iter().cloned())
        .chain(
            schedule_routes(schedule_over(Arc::new(InMemoryProjects::default())))
                .operations()
                .iter()
                .cloned(),
        )
        .chain(
            staging_routes(board_over(Arc::new(InMemoryProjects::default())))
                .operations()
                .iter()
                .cloned(),
        )
        .chain(history_routes(history()).operations().iter().cloned())
        .chain(
            release_overview_routes(overview_over(Arc::new(InMemoryProjects::default())))
                .operations()
                .iter()
                .cloned(),
        )
        .chain(
            webhook_routes(webhooks_over(Arc::new(InMemoryProjects::default())))
                .operations()
                .iter()
                .cloned(),
        )
        .map(|o| (o.method.to_owned(), o.path))
        .collect();
    let operations = spec_operations()?;
    let mut wrong = Vec::new();
    for (id, fixture) in fixtures() {
        let operation = operations
            .iter()
            .find(|o| o.id == id)
            .ok_or_else(|| format!("{id} is not in the spec"))?;
        let has_route = mounted.contains(&(operation.method.clone(), operation.path.clone()));
        match (fixture, has_route) {
            (Pending(task), true) => {
                wrong.push(format!(
                    "{id} has a route but is pending for {task}: write its fixture"
                ));
            }
            (CallerOnly | Project | Own, false) => {
                wrong.push(format!("{id} has a fixture but no route"))
            }
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // A route the spec does not know is a different failure (T1.7), but never
    // one the harness can leave uncovered.
    let known: BTreeSet<_> = operations
        .iter()
        .map(|o| (o.method.clone(), o.path.clone()))
        .collect();
    for route in &mounted {
        assert!(known.contains(route), "route {route:?} is not in the spec");
    }
    Ok(())
}

// ---- the callers: two tenants ----

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Fut<'_, bool> {
        Box::pin(async { true })
    }
}

/// Tokens `acme` and `other` belong to different tenants.
struct Verifier;

impl TokenVerifier for Verifier {
    fn verify<'a>(&'a self, token: &'a str) -> Fut<'a, Result<Value, AuthError>> {
        Box::pin(async move {
            match token {
                "acme" | "other" => Ok(json!({
                    "iss": "https://idp", "sub": format!("{token}-user"), "name": token,
                    "tenant": token, "roles": ["user"],
                })),
                _ => Err(AuthError::Unauthorized),
            }
        })
    }
}

struct Directory;

impl UserDirectory for Directory {
    fn tenant_id<'a>(
        &'a self,
        name: &'a TenantName,
    ) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
        Box::pin(async move {
            let id = match name.as_str() {
                "acme" => ACME,
                "other" => OTHER,
                _ => return Ok(None),
            };
            Ok(TenantId::new(id).ok())
        })
    }

    fn record_login<'a>(
        &'a self,
        tenant: &'a TenantId,
        _: &'a Principal,
    ) -> Fut<'a, Result<String, AuthError>> {
        let user = format!("user-of-{tenant}");
        Box::pin(async move { Ok(user) })
    }
}

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

fn clock() -> Arc<FixedClock> {
    Arc::new(FixedClock(std::time::SystemTime::UNIX_EPOCH))
}

fn projects() -> Arc<Projects> {
    Arc::new(Projects::new(
        Arc::new(InMemoryProjects::default()),
        clock(),
        Arc::new(Quiet),
    ))
}

#[derive(Default)]
struct SprintStore {
    projects: Arc<InMemoryProjects>,
    schedules: Mutex<BTreeMap<(String, String), SprintState>>,
}

impl SprintRepository for SprintStore {
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
    ) -> Fut<'a, Result<Option<SprintState>, SprintError>> {
        Box::pin(async move {
            let Some(found) = self
                .projects
                .get(tenant, project)
                .await
                .map_err(|_| SprintError::Unavailable)?
            else {
                return Ok(None);
            };
            let state = self
                .schedules
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&(tenant.as_str().to_owned(), project.to_owned()))
                .cloned();
            Ok(Some(state.unwrap_or(SprintState {
                archived: found.archived,
                schedule: None,
                revision: None,
            })))
        })
    }

    fn replace<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
        expected: Option<i64>,
        schedule: SprintSchedule,
        _: Actor,
    ) -> Fut<'a, Result<SprintState, SprintError>> {
        Box::pin(async move {
            let current = self
                .load(tenant, project)
                .await?
                .ok_or(SprintError::NotFound)?;
            if current.revision != expected {
                return Err(SprintError::PreconditionFailed);
            }
            if current.archived {
                return Err(SprintError::Conflict);
            }
            let state = SprintState {
                archived: false,
                schedule: Some(schedule),
                revision: Some(expected.unwrap_or(0) + 1),
            };
            self.schedules
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(
                    (tenant.as_str().to_owned(), project.to_owned()),
                    state.clone(),
                );
            Ok(state)
        })
    }
}

fn sprints_over(projects: Arc<InMemoryProjects>) -> Arc<Sprints> {
    Arc::new(Sprints::new(
        Arc::new(SprintStore {
            projects,
            ..Default::default()
        }),
        clock(),
        Arc::new(Quiet),
    ))
}

fn rules() -> Arc<StageRules> {
    Arc::new(StageRules::new(
        Arc::new(InMemoryProjects::default()),
        Arc::new(Quiet),
    ))
}

fn services() -> Arc<Services> {
    Arc::new(Services::new(
        Arc::new(InMemoryProjects::default()),
        clock(),
        Arc::new(Quiet),
    ))
}

fn versions() -> Arc<Versions> {
    Arc::new(Versions::new(
        Arc::new(InMemoryProjects::default()),
        clock(),
        Arc::new(Quiet),
    ))
}

fn events() -> Arc<StageEvents> {
    Arc::new(StageEvents::new(
        Arc::new(InMemoryProjects::default()),
        clock(),
        Arc::new(Quiet),
    ))
}

fn trains_over(store: Arc<InMemoryProjects>) -> Arc<Trains> {
    Arc::new(Trains::new(store.clone(), store, clock(), Arc::new(Quiet)))
}

fn train_api() -> TrainApi {
    TrainApi {
        trains: trains_over(Arc::new(InMemoryProjects::default())),
        versions: versions(),
        events: events(),
    }
}

fn overview_over(store: Arc<InMemoryProjects>) -> Arc<ReleaseOverview> {
    Arc::new(ReleaseOverview::new(store, clock()))
}

fn schedule_over(store: Arc<InMemoryProjects>) -> Arc<Schedule> {
    Arc::new(Schedule::new(store, key_clock()))
}

fn board_over(store: Arc<InMemoryProjects>) -> Arc<StagingBoard> {
    Arc::new(StagingBoard::new(store.clone(), store))
}

fn trains() -> Arc<Trains> {
    trains_over(Arc::new(InMemoryProjects::default()))
}

fn stages() -> Arc<Stages> {
    Arc::new(Stages::new(
        Arc::new(InMemoryProjects::default()),
        clock(),
        Arc::new(Quiet),
    ))
}

struct Secrets;

impl SigningSecrets for Secrets {
    fn secret(&self, _: &TenantId, webhook_id: &str) -> Option<SigningSecret> {
        Some(SigningSecret::new(format!("whsec_{webhook_id}")))
    }
}

fn webhooks_over(store: Arc<InMemoryProjects>) -> Arc<Webhooks> {
    let policy = WebhookPolicy::new(&["hooks.example.com".to_owned()], &[])
        .unwrap_or_else(|e| unreachable!("{e}"));
    Arc::new(Webhooks::new(
        store,
        Arc::new(policy),
        Arc::new(Secrets),
        clock(),
        Arc::new(Quiet),
    ))
}

fn key_clock() -> Arc<FixedClock> {
    Arc::new(FixedClock(
        std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000),
    ))
}

fn keys() -> Arc<ApiKeys> {
    keys_over(Arc::new(InMemoryProjects::default()))
}

fn keys_over(store: Arc<InMemoryProjects>) -> Arc<ApiKeys> {
    Arc::new(ApiKeys::new(
        store,
        Arc::new(SequentialKeys::default()),
        key_clock(),
        Arc::new(Quiet),
    ))
}

fn app() -> Router {
    app_with(projects())
}

/// One store behind both use cases, so a stage can belong to a seeded project.
fn app_with(projects: Arc<Projects>) -> Router {
    app_over(
        projects,
        stages(),
        services(),
        rules(),
        versions(),
        events(),
        trains_over(Arc::new(InMemoryProjects::default())),
    )
}

fn app_over(
    projects: Arc<Projects>,
    stages: Arc<Stages>,
    services: Arc<Services>,
    rules: Arc<StageRules>,
    versions: Arc<Versions>,
    events: Arc<StageEvents>,
    trains: Arc<Trains>,
) -> Router {
    app_with_routes(
        project_routes(projects)
            .merge(stage_routes(stages))
            .merge(service_routes(services))
            .merge(stage_rule_routes(rules))
            .merge(train_routes(TrainApi {
                trains,
                versions: versions.clone(),
                events: events.clone(),
            }))
            .merge(version_routes(versions, events.clone()))
            .merge(release_routes(releases(), events.clone()))
            .merge(stage_event_routes(events)),
    )
}

fn releases_over(store: Arc<InMemoryProjects>) -> Arc<Releases> {
    Arc::new(Releases::new(store, clock(), Arc::new(Quiet)))
}

fn releases() -> Arc<Releases> {
    releases_over(Arc::new(InMemoryProjects::default()))
}

fn app_with_routes(routes: tracersaurus_api::Secured) -> Router {
    let authentication = Authentication::Tokens(Arc::new(Authenticator::new(
        Arc::new(Verifier),
        Arc::new(Directory),
        ClaimSettings::default(),
    )));
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(authentication, routes),
        Arc::new(Metrics::new()),
    )
}

async fn call(
    token: &str,
    method: &str,
    path: &str,
) -> Result<(StatusCode, String), Box<dyn std::error::Error>> {
    let request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())?;
    let response = app().oneshot(request).await?;
    let status = response.status();
    let body = response.into_body().collect().await?.to_bytes();
    Ok((status, String::from_utf8(body.to_vec())?))
}

#[tokio::test]
async fn a_caller_only_operation_never_shows_another_tenants_data() -> TestResult {
    let operations = spec_operations()?;
    for (id, fixture) in fixtures() {
        if !matches!(fixture, CallerOnly) {
            continue;
        }
        let operation = operations
            .iter()
            .find(|o| o.id == id)
            .ok_or("not in spec")?;
        assert!(
            !operation.path.contains('{'),
            "{id}: a caller-only path has no id"
        );
        let (status, own) = call("acme", &operation.method, &operation.path).await?;
        assert_eq!(status, StatusCode::OK, "{id}");
        assert!(own.contains(ACME), "{id}: {own}");
        let (status, theirs) = call("other", &operation.method, &operation.path).await?;
        assert_eq!(status, StatusCode::OK, "{id}");
        assert!(theirs.contains(OTHER), "{id}: {theirs}");
        for secret in [ACME, "acme-user"] {
            assert!(
                !theirs.contains(secret),
                "{id} leaks {secret} to another tenant: {theirs}"
            );
        }
    }
    Ok(())
}

type Sent = (StatusCode, Option<String>, Value);

async fn send(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    if_match: Option<&str>,
    body: Option<&str>,
) -> Result<Sent, Box<dyn std::error::Error>> {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"))
        .header("authorization", format!("Bearer {token}"))
        .header("idempotency-key", "cross-tenant-key-1");
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    if let Some(tag) = if_match {
        request = request.header("if-match", tag);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.unwrap_or("").to_owned()))?)
        .await?;
    let status = response.status();
    let etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        etag,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

/// One store for both tenants, so the check is about isolation, not about two stores.
#[tokio::test]
async fn project_operations_never_reach_another_tenants_project() -> TestResult {
    let app = app_with(projects());
    let (status, etag, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"Secret"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    let id = made["id"].as_str().ok_or("id")?.to_owned();
    let etag = etag.ok_or("etag")?;
    let path = format!("/projects/{id}");

    // getProject
    let (status, _, body) = send(&app, "other", "GET", &path, None, None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.to_string().contains("Secret"), "{body}");
    // updateProject: even with the right ETag
    let (status, _, _) = send(
        &app,
        "other",
        "PATCH",
        &path,
        Some(&etag),
        Some(r#"{"name":"Mine"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // deleteProject: even with the right ETag
    let (status, _, _) = send(&app, "other", "DELETE", &path, Some(&etag), None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // createProject: the same name is free in another tenant and touches nothing of acme's
    let (status, _, theirs) = send(
        &app,
        "other",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"Secret"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    assert_ne!(theirs["id"], made["id"]);
    // acme's project is unchanged
    let (status, again, body) = send(&app, "acme", "GET", &path, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again.as_deref(), Some(etag.as_str()));
    assert_eq!(body["name"], "Secret");
    Ok(())
}

/// Golden `isolation.json` (read-project): the answer for another tenant's
/// project is the one for an ID that does not exist, so it reveals nothing.
#[tokio::test]
async fn a_foreign_project_answers_like_an_unknown_one() -> TestResult {
    let app = app_with(projects());
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"shop"}"#),
    )
    .await?;
    let id = made["id"].as_str().ok_or("id")?;
    let (foreign, _, foreign_body) =
        send(&app, "other", "GET", &format!("/projects/{id}"), None, None).await?;
    let (unknown, _, unknown_body) = send(
        &app,
        "other",
        "GET",
        "/projects/00000000-0000-4000-8000-0000000000ff",
        None,
        None,
    )
    .await?;
    assert_eq!(foreign, unknown);
    let strip = |mut body: Value| {
        if let Some(object) = body.as_object_mut() {
            object.remove("instance");
            object.remove("traceId");
        }
        body
    };
    assert_eq!(strip(foreign_body), strip(unknown_body));
    Ok(())
}

#[tokio::test]
async fn lists_and_searches_never_include_another_tenants_projects() -> TestResult {
    let app = app_with(projects());
    send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"secret-shop","labels":["secret"]}"#),
    )
    .await?;
    for path in [
        "/projects",
        "/projects?q=secret",
        "/projects?name=secret-shop",
        "/projects?label=secret",
        "/projects?limit=1",
        "/labels",
        "/labels?q=sec",
    ] {
        let (status, _, body) = send(&app, "other", "GET", path, None, None).await?;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body["items"], json!([]), "{path}");
        assert!(body.get("nextCursor").is_none(), "{path}");
    }
    Ok(())
}

/// Stages of another tenant's project: every stage operation answers 404.
#[tokio::test]
async fn stage_operations_never_reach_another_tenants_project() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let stages = Arc::new(Stages::new(store, clock(), Arc::new(Quiet)));
    let app = app_over(
        projects,
        stages,
        services(),
        rules(),
        versions(),
        events(),
        trains(),
    );
    let (status, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let base = format!("/projects/{project}");
    let (status, _, stage) = send(
        &app,
        "acme",
        "POST",
        &format!("{base}/stages"),
        None,
        Some(r#"{"name":"Canary"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    let stage_id = stage["id"].as_str().ok_or("stage id")?.to_owned();
    let calls = [
        ("GET", format!("{base}/stages"), None),
        (
            "POST",
            format!("{base}/stages"),
            Some(r#"{"name":"X"}"#.to_owned()),
        ),
        (
            "PATCH",
            format!("{base}/stages/{stage_id}"),
            Some(r#"{"name":"Y"}"#.to_owned()),
        ),
        (
            "PUT",
            format!("{base}/stage-order"),
            Some(format!(r#"{{"stageIds":["{stage_id}"]}}"#)),
        ),
    ];
    for (method, path, body) in calls {
        let (status, _, answer) = send(&app, "other", method, &path, None, body.as_deref()).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        assert!(!answer.to_string().contains("Canary"), "{answer}");
    }
    // acme's stage list is unchanged
    let (status, _, list) =
        send(&app, "acme", "GET", &format!("{base}/stages"), None, None).await?;
    assert_eq!(status, StatusCode::OK);
    let text = list.to_string();
    assert_eq!(text.matches("\"name\"").count(), 4, "{list}");
    assert_eq!(text.matches("Canary").count(), 1, "{list}");
    assert!(!text.contains("\"X\"") && !text.contains("\"Y\""), "{list}");
    Ok(())
}

/// Services of another tenant: every service operation answers 404, by project and by ID.
#[tokio::test]
async fn service_operations_never_reach_another_tenants_services() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let services = Arc::new(Services::new(store, clock(), Arc::new(Quiet)));
    let stages = Arc::new(Stages::new(
        Arc::new(InMemoryProjects::default()),
        clock(),
        Arc::new(Quiet),
    ));
    let app = app_over(
        projects,
        stages,
        services,
        rules(),
        versions(),
        events(),
        trains(),
    );
    let (status, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let (status, etag, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"Secret","tags":{"team":"x"}}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    let id = service["id"].as_str().ok_or("service id")?.to_owned();
    let etag = etag.ok_or("etag")?;
    let list = format!("/projects/{project}/services");
    let one = format!("/services/{id}");
    for (method, path, if_match, body) in [
        ("GET", list.clone(), None, None),
        ("POST", list.clone(), None, Some(r#"{"name":"X"}"#)),
        ("GET", one.clone(), None, None),
        (
            "PATCH",
            one.clone(),
            Some(etag.as_str()),
            Some(r#"{"archived":true}"#),
        ),
    ] {
        let (status, _, answer) = send(&app, "other", method, &path, if_match, body).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        assert!(!answer.to_string().contains("Secret"), "{answer}");
    }
    // acme's service is unchanged
    let (status, again, body) = send(&app, "acme", "GET", &one, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (again, body["archived"].clone()),
        (Some(etag), json!(false))
    );
    Ok(())
}

/// Stage rules of another tenant's service: both operations answer 404, and nothing changes.
#[tokio::test]
async fn stage_rule_operations_never_reach_another_tenants_service() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let services = Arc::new(Services::new(store.clone(), clock(), Arc::new(Quiet)));
    let rules = Arc::new(StageRules::new(store.clone(), Arc::new(Quiet)));
    let stages = Arc::new(Stages::new(store, clock(), Arc::new(Quiet)));
    let app = app_over(
        projects,
        stages,
        services,
        rules,
        versions(),
        events(),
        trains(),
    );
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"S"}"#),
    )
    .await?;
    let id = service["id"].as_str().ok_or("service id")?.to_owned();
    let path = format!("/services/{id}/stage-rules");
    let (status, etag, rules) = send(&app, "acme", "GET", &path, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    let stage = rules["items"][0]["stageId"]
        .as_str()
        .ok_or("stage")?
        .to_owned();
    let body = json!({"items":[{"stageId":stage,"requirement":"mandatory"}]}).to_string();
    for (method, if_match, payload) in [
        ("GET", None, None),
        ("PUT", etag.as_deref(), Some(body.as_str())),
    ] {
        let (status, _, answer) = send(&app, "other", method, &path, if_match, payload).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}");
        assert!(!answer.to_string().contains(&stage), "{answer}");
    }
    let (_, again, body) = send(&app, "acme", "GET", &path, None, None).await?;
    assert_eq!(
        (again, body["items"][0]["requirement"].clone()),
        (etag, json!("optional"))
    );
    Ok(())
}

/// Versions of another tenant's service: every version operation answers 404,
/// by service and by ID, and nothing of tenant A changes or leaks.
#[tokio::test]
async fn version_operations_never_reach_another_tenants_versions() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let services = Arc::new(Services::new(store.clone(), clock(), Arc::new(Quiet)));
    let versions = Arc::new(Versions::new(store.clone(), clock(), Arc::new(Quiet)));
    let events = Arc::new(StageEvents::new(store, clock(), Arc::new(Quiet)));
    let app = app_over(
        projects,
        stages(),
        services,
        rules(),
        versions,
        events,
        trains(),
    );
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"S"}"#),
    )
    .await?;
    let service = service["id"].as_str().ok_or("service id")?.to_owned();
    let (status, etag, version) = send(
        &app,
        "acme",
        "PUT",
        &format!("/services/{service}/versions/1.0.0"),
        None,
        Some(r#"{"releaseNotes":"Secret notes"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    let id = version["id"].as_str().ok_or("version id")?.to_owned();
    let etag = etag.ok_or("etag")?;
    let list = format!("/services/{service}/versions");
    let put = format!("/services/{service}/versions/1.0.0");
    let one = format!("/service-versions/{id}");
    for (method, path, if_match, body) in [
        ("GET", list.clone(), None, None),
        ("PUT", put.clone(), None, Some(r#"{"releaseNotes":"x"}"#)),
        (
            "PUT",
            format!("/services/{service}/versions/2.0.0"),
            None,
            Some("{}"),
        ),
        ("GET", one.clone(), None, None),
        (
            "PATCH",
            one.clone(),
            Some(etag.as_str()),
            Some(r#"{"archived":true}"#),
        ),
    ] {
        let (status, _, answer) = send(&app, "other", method, &path, if_match, body).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        assert!(!answer.to_string().contains("Secret"), "{answer}");
    }
    // acme's version is unchanged and no version was made for acme's service.
    let (status, again, body) = send(&app, "acme", "GET", &one, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (again, body["archived"].clone()),
        (Some(etag), json!(false))
    );
    let (_, _, all) = send(&app, "acme", "GET", &list, None, None).await?;
    assert_eq!(all["items"].as_array().map(Vec::len), Some(1));
    Ok(())
}

/// `registerRelease` names its project in the body: acme's project, by name or
/// ID, answers like one that does not exist, and nothing is stored in it.
#[tokio::test]
async fn registering_a_release_never_reaches_another_tenants_project() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let events = Arc::new(StageEvents::new(store.clone(), clock(), Arc::new(Quiet)));
    let app = app_with_routes(
        project_routes(Arc::new(Projects::new(
            store.clone(),
            clock(),
            Arc::new(Quiet),
        )))
        .merge(service_routes(Arc::new(Services::new(
            store.clone(),
            clock(),
            Arc::new(Quiet),
        ))))
        .merge(release_routes(releases_over(store), events)),
    );
    let new = Some(r#"{"name":"Secret","stages":["hidden"]}"#);
    let (_, _, made) = send(&app, "acme", "POST", "/projects", None, new).await?;
    let id = made["id"].as_str().ok_or("id")?.to_owned();
    let mut answers = Vec::new();
    for project in ["Secret", &id, "99999999-9999-4999-8999-999999999999"] {
        let body =
            json!({"project": project, "service": "s", "version": "1", "stage": "x"}).to_string();
        let (status, _, mut answer) =
            send(&app, "other", "POST", "/releases", None, Some(&body)).await?;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{project}");
        answer["traceId"] = json!("");
        answers.push(answer);
    }
    assert!(answers.iter().all(|a| *a == answers[2]), "{answers:?}");
    let list = format!("/projects/{id}/services");
    let (_, _, services) = send(&app, "acme", "GET", &list, None, None).await?;
    assert_eq!(services["items"].as_array().map(Vec::len), Some(0));
    Ok(())
}

/// Stage events of another tenant's version: listing and recording both answer
/// 404, and the version's own history and status stay as they were.
#[tokio::test]
async fn stage_event_operations_never_reach_another_tenants_versions() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let services = Arc::new(Services::new(store.clone(), clock(), Arc::new(Quiet)));
    let versions = Arc::new(Versions::new(store.clone(), clock(), Arc::new(Quiet)));
    let stages = Arc::new(Stages::new(store.clone(), clock(), Arc::new(Quiet)));
    let events = Arc::new(StageEvents::new(store, clock(), Arc::new(Quiet)));
    let app = app_over(
        projects,
        stages,
        services,
        rules(),
        versions,
        events,
        trains(),
    );
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let stage = made["stages"][0]["id"].as_str();
    let stage = match stage {
        Some(id) => id.to_owned(),
        None => {
            let (_, _, listed) = send(
                &app,
                "acme",
                "GET",
                &format!("/projects/{project}/stages"),
                None,
                None,
            )
            .await?;
            listed["items"][0]["id"]
                .as_str()
                .ok_or("stage id")?
                .to_owned()
        }
    };
    let (_, _, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"S"}"#),
    )
    .await?;
    let service = service["id"].as_str().ok_or("service id")?.to_owned();
    let (_, _, version) = send(
        &app,
        "acme",
        "PUT",
        &format!("/services/{service}/versions/1.0.0"),
        None,
        Some("{}"),
    )
    .await?;
    let id = version["id"].as_str().ok_or("version id")?.to_owned();
    let path = format!("/service-versions/{id}/stage-events");
    let body =
        json!({"stageId": stage, "kind": "planned", "plannedDate": "2027-01-15"}).to_string();
    let (status, _, _) = send(&app, "acme", "POST", &path, None, Some(&body)).await?;
    assert_eq!(status, StatusCode::CREATED);
    let rollback = json!({"stageId": stage, "kind": "rolledBack", "reason": "x"}).to_string();
    for (method, request_body) in [
        ("GET", None),
        ("POST", Some(body.as_str())),
        ("POST", Some(rollback.as_str())),
    ] {
        let (status, _, answer) = send(&app, "other", method, &path, None, request_body).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}");
        assert!(!answer.to_string().contains("2027-01-15"), "{answer}");
    }
    let (_, _, history) = send(&app, "acme", "GET", &path, None, None).await?;
    assert_eq!(history["items"].as_array().map(Vec::len), Some(1));
    let (_, _, seen) = send(
        &app,
        "other",
        "GET",
        &format!("/service-versions/{id}"),
        None,
        None,
    )
    .await?;
    assert_eq!(seen["status"], json!(404));
    Ok(())
}

/// Trains, members, milestones and the timeline of another tenant: 404 or empty,
/// and nothing of the train leaks.
#[tokio::test]
async fn train_operations_never_reach_another_tenants_trains() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let services = Arc::new(Services::new(store.clone(), clock(), Arc::new(Quiet)));
    let versions = Arc::new(Versions::new(store.clone(), clock(), Arc::new(Quiet)));
    let stages = Arc::new(Stages::new(store.clone(), clock(), Arc::new(Quiet)));
    let events = Arc::new(StageEvents::new(store.clone(), clock(), Arc::new(Quiet)));
    let app = app_over(
        projects,
        stages,
        services,
        rules(),
        versions,
        events,
        trains_over(store),
    );
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"S"}"#),
    )
    .await?;
    let service = service["id"].as_str().ok_or("service id")?.to_owned();
    let (_, _, version) = send(
        &app,
        "acme",
        "PUT",
        &format!("/services/{service}/versions/1.0.0"),
        None,
        Some("{}"),
    )
    .await?;
    let version = version["id"].as_str().ok_or("version id")?.to_owned();
    let (status, _, train) = send(
        &app,
        "acme",
        "PUT",
        &format!("/projects/{project}/trains/Secret-Train"),
        None,
        Some(r#"{"startDate":"2027-01-01","endDate":"2027-03-31"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    let id = train["id"].as_str().ok_or("train id")?.to_owned();
    let member = format!("/trains/{id}/members/{version}");
    let (status, _, _) = send(&app, "acme", "PUT", &member, None, None).await?;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _, _) = send(
        &app,
        "acme",
        "PUT",
        &format!("/trains/{id}/milestones/Freeze"),
        None,
        Some(r#"{"plannedDate":"2027-02-01"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);

    let trains = format!("/trains/{id}");
    let milestone = format!("/trains/{id}/milestones/Freeze");
    let reached = format!("{milestone}/reached");
    let requests: Vec<(&str, String, Option<&str>)> = vec![
        ("GET", trains.clone(), None),
        ("PATCH", trains.clone(), Some(r#"{"archived":true}"#)),
        ("GET", format!("{trains}/members"), None),
        ("PUT", member.clone(), None),
        ("DELETE", member.clone(), None),
        ("GET", format!("{trains}/milestones"), None),
        (
            "PUT",
            milestone.clone(),
            Some(r#"{"plannedDate":"2027-02-02"}"#),
        ),
        ("DELETE", milestone, None),
        (
            "POST",
            reached,
            Some(r#"{"reachedAt":"2027-02-01T00:00:00Z"}"#),
        ),
        ("GET", format!("/projects/{project}/trains"), None),
        (
            "PUT",
            format!("/projects/{project}/trains/Mine"),
            Some(r#"{"startDate":"2027-01-01","endDate":"2027-01-31"}"#),
        ),
    ];
    for (method, path, body) in requests {
        let (status, _, answer) = send(&app, "other", method, &path, None, body).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        assert!(
            !answer.to_string().contains("Secret-Train"),
            "{method} {path}: {answer}"
        );
    }
    let (status, _, answer) = send(
        &app,
        "other",
        "GET",
        &format!("/service-versions/{version}/trains"),
        None,
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!answer.to_string().contains("Secret-Train"), "{answer}");
    let (status, _, answer) = send(
        &app,
        "other",
        "GET",
        "/timeline?from=2027-01-01&to=2027-06-30",
        None,
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["items"], json!([]));
    // acme's train is untouched
    let (status, _, again) = send(&app, "acme", "GET", &trains, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["archived"], json!(false));
    Ok(())
}

#[tokio::test]
async fn keys_of_another_tenant_are_neither_listed_nor_revocable() -> TestResult {
    let app = router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(
            Authentication::Tokens(Arc::new(Authenticator::new(
                Arc::new(Verifier),
                Arc::new(Directory),
                ClaimSettings::default(),
            ))),
            api_key_routes(keys()),
        ),
        Arc::new(Metrics::new()),
    );
    let (status, _, created) = send(
        &app,
        "acme",
        "POST",
        "/me/api-keys",
        None,
        Some(r#"{"name":"ci","expiresAt":"2002-01-01T00:00:00Z"}"#),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["apiKey"]["id"].as_str().ok_or("no id")?.to_owned();

    let (status, _, theirs) = send(&app, "other", "GET", "/me/api-keys", None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(theirs["items"], json!([]), "{theirs}");
    let (status, _, _) = send(
        &app,
        "other",
        "DELETE",
        &format!("/me/api-keys/{id}"),
        None,
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, _, own) = send(&app, "acme", "GET", "/me/api-keys", None, None).await?;
    assert_eq!(own["items"][0]["id"], json!(id));
    assert!(own["items"][0]["revokedAt"].is_null(), "{own}");
    Ok(())
}

/// The staging board of another tenant's project: 404, the same as an unknown project,
/// and the owner's board keeps its data.
#[tokio::test]
async fn the_staging_board_never_reaches_another_tenants_project() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let services = Arc::new(Services::new(store.clone(), clock(), Arc::new(Quiet)));
    let app = app_with_routes(
        project_routes(projects)
            .merge(service_routes(services))
            .merge(staging_routes(Arc::new(StagingBoard::new(
                store.clone(),
                store,
            )))),
    );
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"Secret-Service"}"#),
    )
    .await?;
    let path = format!("/projects/{project}/staging");
    let (status, _, body) = send(&app, "other", "GET", &path, None, None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.to_string().contains("Secret-Service"), "{body}");
    let past = format!("{path}?asOf=2027-01-03T00:00:00Z");
    let (status, _, body) = send(&app, "other", "GET", &past, None, None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.to_string().contains("Secret-Service"), "{body}");
    let (status, _, own) = send(&app, "acme", "GET", &path, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(own["rows"][0]["serviceName"], "Secret-Service");
    Ok(())
}

/// The schedule of another tenant's projects: empty, never the owner's entries.
#[tokio::test]
async fn the_schedule_never_shows_another_tenants_entries() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let projects = Arc::new(Projects::new(store.clone(), clock(), Arc::new(Quiet)));
    let services = Arc::new(Services::new(store.clone(), clock(), Arc::new(Quiet)));
    let versions = Arc::new(Versions::new(store.clone(), clock(), Arc::new(Quiet)));
    let events = Arc::new(StageEvents::new(store.clone(), clock(), Arc::new(Quiet)));
    let app = app_with_routes(
        project_routes(projects)
            .merge(service_routes(services))
            .merge(stage_routes(Arc::new(Stages::new(
                store.clone(),
                clock(),
                Arc::new(Quiet),
            ))))
            .merge(version_routes(versions, events.clone()))
            .merge(stage_event_routes(events))
            .merge(schedule_routes(schedule_over(store.clone())))
            .merge(release_overview_routes(overview_over(store.clone()))),
    );
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"Secret-Service"}"#),
    )
    .await?;
    let service = service["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, version) = send(
        &app,
        "acme",
        "PUT",
        &format!("/services/{service}/versions/1.0.0"),
        None,
        Some("{}"),
    )
    .await?;
    let version = version["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, stages) = send(
        &app,
        "acme",
        "GET",
        &format!("/projects/{project}/stages"),
        None,
        None,
    )
    .await?;
    let stage = stages["items"][0]["id"].as_str().ok_or("stage")?.to_owned();
    let (status, _, body) = send(
        &app,
        "acme",
        "POST",
        &format!("/service-versions/{version}/stage-events"),
        None,
        Some(&format!(
            r#"{{"stageId":"{stage}","kind":"planned","plannedDate":"2002-01-10"}}"#
        )),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let path = "/schedule?from=2002-01-01&to=2002-01-31";
    let (status, _, own) = send(&app, "acme", "GET", path, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(own["items"][0]["serviceName"], "Secret-Service", "{own}");
    let (status, _, theirs) = send(&app, "other", "GET", path, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(theirs["items"], json!([]), "{theirs}");
    let filtered = format!("{path}&projectId={project}&serviceId={service}");
    let (_, _, theirs) = send(&app, "other", "GET", &filtered, None, None).await?;
    assert_eq!(theirs["items"], json!([]), "{theirs}");
    Ok(())
}

/// REQ-REL-010: another tenant's releases are not found and not listed, over
/// REST and MCP.
#[tokio::test]
async fn releases_of_another_tenant_are_never_shown() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let events = Arc::new(StageEvents::new(store.clone(), clock(), Arc::new(Quiet)));
    let routes = project_routes(Arc::new(Projects::new(
        store.clone(),
        clock(),
        Arc::new(Quiet),
    )))
    .merge(service_routes(Arc::new(Services::new(
        store.clone(),
        clock(),
        Arc::new(Quiet),
    ))))
    .merge(stage_routes(Arc::new(Stages::new(
        store.clone(),
        clock(),
        Arc::new(Quiet),
    ))))
    .merge(version_routes(
        Arc::new(Versions::new(store.clone(), clock(), Arc::new(Quiet))),
        events.clone(),
    ))
    .merge(stage_event_routes(events))
    .merge(release_overview_routes(overview_over(store)));
    let authentication = Authentication::Tokens(Arc::new(Authenticator::new(
        Arc::new(Verifier),
        Arc::new(Directory),
        ClaimSettings::default(),
    )));
    let app = router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(authentication, routes),
        Arc::new(Metrics::new()),
    );
    let (_, _, made) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"P"}"#),
    )
    .await?;
    let project = made["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"Secret-Service"}"#),
    )
    .await?;
    let service = service["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, version) = send(
        &app,
        "acme",
        "PUT",
        &format!("/services/{service}/versions/1.0.0"),
        None,
        Some("{}"),
    )
    .await?;
    let version = version["id"].as_str().ok_or("id")?.to_owned();
    let (_, _, stages) = send(
        &app,
        "acme",
        "GET",
        &format!("/projects/{project}/stages"),
        None,
        None,
    )
    .await?;
    let stage = stages["items"][0]["id"].as_str().ok_or("stage")?.to_owned();
    let (status, _, body) = send(
        &app,
        "acme",
        "POST",
        &format!("/service-versions/{version}/stage-events"),
        None,
        Some(&format!(
            r#"{{"stageId":"{stage}","kind":"planned","plannedDate":"2002-01-10"}}"#
        )),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let range = "/releases?from=2002-01-01&to=2002-01-31";
    let one = format!("/releases/{version}");
    // The control: the owner sees both, or the probe proves nothing.
    for path in [range, one.as_str()] {
        let (status, _, own) = send(&app, "acme", "GET", path, None, None).await?;
        assert_eq!(status, StatusCode::OK, "{own}");
        assert!(own.to_string().contains("Secret-Service"), "{own}");
    }
    let (status, _, theirs) = send(&app, "other", "GET", &one, None, None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND, "{theirs}");
    let filtered = format!("{range}&projectId={project}&stageId={stage}");
    for path in [range, filtered.as_str()] {
        let (status, _, theirs) = send(&app, "other", "GET", path, None, None).await?;
        assert_eq!(status, StatusCode::OK, "{theirs}");
        assert_eq!(theirs["items"], json!([]), "{theirs}");
        assert_eq!(theirs["counts"]["overdue"], 0, "{theirs}");
    }
    for (name, arguments) in [
        ("get_release", json!({"serviceVersionId": version})),
        (
            "list_releases",
            json!({"from": "2002-01-01", "to": "2002-01-31", "projectId": project}),
        ),
    ] {
        let theirs = mcp_call(&app, "other", name, arguments.clone()).await?;
        let text = theirs.to_string();
        assert!(
            !text.contains("Secret") && !text.contains(&version),
            "{text}"
        );
        let own = mcp_call(&app, "acme", name, arguments).await?;
        assert!(own.to_string().contains("Secret-Service"), "{own}");
    }
    // Without a token there is no answer at all.
    for path in [range, one.as_str()] {
        let (status, _, _) = send(&app, "nobody", "GET", path, None, None).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    Ok(())
}

// ---- MCP tools (task T8b.8) ----

#[tokio::test]
async fn sprint_rest_and_mcp_operations_never_reach_another_tenant() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let routes = project_routes(Arc::new(Projects::new(
        store.clone(),
        clock(),
        Arc::new(Quiet),
    )))
    .merge(sprint_routes(sprints_over(store)));
    let authentication = Authentication::Tokens(Arc::new(Authenticator::new(
        Arc::new(Verifier),
        Arc::new(Directory),
        ClaimSettings::default(),
    )));
    let app = router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(authentication, routes),
        Arc::new(Metrics::new()),
    );
    let (_, _, project) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"Secret-Project"}"#),
    )
    .await?;
    let project = project["id"].as_str().ok_or("project id")?;
    let sprint_path = format!("/projects/{project}/sprint-schedule");
    let (status, etag, _) = send(&app, "acme", "GET", &sprint_path, None, None).await?;
    assert_eq!(status, StatusCode::OK);
    let etag = etag.ok_or("sprint ETag")?;
    let create =
        r#"{"action":"create","startDate":"2027-01-06","startNumber":4,"cycleWeeks":3,"months":1}"#;
    let (status, etag, _) =
        send(&app, "acme", "PUT", &sprint_path, Some(&etag), Some(create)).await?;
    assert_eq!(status, StatusCode::OK);
    let etag = etag.ok_or("updated sprint ETag")?;
    for (method, body) in [("GET", None), ("PUT", Some(create))] {
        let (status, _, answer) =
            send(&app, "other", method, &sprint_path, Some(&etag), body).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}: {answer}");
    }
    for (tool, arguments) in [
        ("get_sprint_schedule", json!({"projectId": project})),
        (
            "change_sprint_schedule",
            json!({"projectId": project, "etag": etag, "body": {"action":"extend", "endExclusive":"2027-03-06"}}),
        ),
    ] {
        let answer = mcp_call(&app, "other", tool, arguments).await?;
        assert_eq!(
            answer["result"]["structuredContent"]["status"], 404,
            "{answer}"
        );
    }
    let (_, _, unchanged) = send(&app, "acme", "GET", &sprint_path, None, None).await?;
    assert_eq!(unchanged["endExclusive"], "2027-02-06");
    Ok(())
}

/// Every tool whose REST route is mounted in this harness is called as the
/// second tenant with the first tenant's real ids. It must never succeed and
/// never show a word of the first tenant's data. Tools whose route is not
/// mounted here (packages, SBOMs, dependencies) are named in the failure
/// message when they are new, so none is skipped unnoticed; they are covered
/// by the REST isolation tests of their own crates.
#[tokio::test]
async fn mcp_tools_never_reach_another_tenants_data() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let stage_events = Arc::new(StageEvents::new(store.clone(), clock(), Arc::new(Quiet)));
    let version_uc = Arc::new(Versions::new(store.clone(), clock(), Arc::new(Quiet)));
    let routes = project_routes(Arc::new(Projects::new(
        store.clone(),
        clock(),
        Arc::new(Quiet),
    )))
    .merge(stage_routes(Arc::new(Stages::new(
        store.clone(),
        clock(),
        Arc::new(Quiet),
    ))))
    .merge(service_routes(Arc::new(Services::new(
        store.clone(),
        clock(),
        Arc::new(Quiet),
    ))))
    .merge(stage_rule_routes(Arc::new(StageRules::new(
        store.clone(),
        Arc::new(Quiet),
    ))))
    .merge(train_routes(TrainApi {
        trains: trains_over(store.clone()),
        versions: version_uc.clone(),
        events: stage_events.clone(),
    }))
    .merge(version_routes(version_uc, stage_events.clone()))
    .merge(release_routes(
        releases_over(store.clone()),
        stage_events.clone(),
    ))
    .merge(stage_event_routes(stage_events))
    .merge(schedule_routes(schedule_over(store.clone())))
    .merge(release_overview_routes(overview_over(store.clone())))
    .merge(sprint_routes(sprints_over(store.clone())))
    .merge(staging_routes(board_over(store.clone())))
    .merge(history_routes(history()))
    .merge(webhook_routes(webhooks_over(store)));
    let authentication = Authentication::Tokens(Arc::new(Authenticator::new(
        Arc::new(Verifier),
        Arc::new(Directory),
        ClaimSettings::default(),
    )));
    let app = router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(authentication, routes),
        Arc::new(Metrics::new()),
    );

    // Tenant acme owns a project with a stage, a service, a version and a train.
    let id_of = |value: &Value| -> Result<String, Box<dyn std::error::Error>> {
        Ok(value["id"].as_str().ok_or("id")?.to_owned())
    };
    let (_, _, project) = send(
        &app,
        "acme",
        "POST",
        "/projects",
        None,
        Some(r#"{"name":"Secret-Project"}"#),
    )
    .await?;
    let project = id_of(&project)?;
    let (_, _, stage) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/stages"),
        None,
        Some(r#"{"name":"Secret-Stage"}"#),
    )
    .await?;
    let (_, _, service) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/services"),
        None,
        Some(r#"{"name":"Secret-Service"}"#),
    )
    .await?;
    let service = id_of(&service)?;
    let (_, _, version) = send(
        &app,
        "acme",
        "PUT",
        &format!("/services/{service}/versions/1.0.0"),
        None,
        Some(r#"{"releaseNotes":"Secret notes"}"#),
    )
    .await?;
    let (_, _, train) = send(
        &app,
        "acme",
        "PUT",
        &format!("/projects/{project}/trains/Secret-Train"),
        None,
        Some(r#"{"startDate":"2027-01-01","endDate":"2027-03-31"}"#),
    )
    .await?;
    let train_id = id_of(&train)?;
    let milestone_path = format!("/trains/{train_id}/milestones/Secret-Train");
    let (created, _, _) = send(
        &app,
        "acme",
        "PUT",
        &milestone_path,
        None,
        Some(r#"{"plannedDate":"2027-03-01"}"#),
    )
    .await?;
    assert_eq!(created, StatusCode::CREATED);
    let denied = mcp_call(
        &app,
        "other",
        "delete_milestone",
        json!({"trainId": train_id, "name": "Secret-Train"}),
    )
    .await?;
    assert_eq!(denied["result"]["structuredContent"]["status"], 404);
    let denied = mcp_call(
        &app,
        "other",
        "record_stage_event",
        json!({
            "serviceVersionId": version["id"],
            "idempotencyKey": "foreign-rollback",
            "body": {"stageId": stage["id"], "kind": "rolledBack", "reason": "x"},
        }),
    )
    .await?;
    assert_eq!(denied["result"]["structuredContent"]["status"], 404);
    let (_, _, milestones) = send(
        &app,
        "acme",
        "GET",
        &format!("/trains/{train_id}/milestones"),
        None,
        None,
    )
    .await?;
    assert_eq!(milestones["items"][0]["name"], "Secret-Train");
    let version_id = id_of(&version)?;
    let (added, _, _) = send(
        &app,
        "acme",
        "PUT",
        &format!("/trains/{train_id}/members/{version_id}"),
        None,
        None,
    )
    .await?;
    assert_eq!(added, StatusCode::CREATED);
    let removed = mcp_call(
        &app,
        "other",
        "remove_train_member",
        json!({"trainId": train_id, "serviceVersionId": version_id}),
    )
    .await?;
    assert_eq!(removed["result"]["structuredContent"]["status"], 404);
    let (_, _, members) = send(
        &app,
        "acme",
        "GET",
        &format!("/trains/{train_id}/members"),
        None,
        None,
    )
    .await?;
    assert_eq!(members["items"].as_array().map(Vec::len), Some(1));
    for named in ["Secret-Project", project.as_str()] {
        let body = json!({"project": named, "service": "s", "version": "1", "stage": "x"});
        let denied = mcp_call(&app, "other", "register_release", json!({"body": body})).await?;
        assert_eq!(denied["result"]["structuredContent"]["status"], 422);
        assert!(!denied.to_string().contains("Secret"), "{denied}");
    }
    let (created, _, webhook) = send(
        &app,
        "acme",
        "POST",
        &format!("/projects/{project}/webhooks"),
        None,
        Some(
            r#"{"name":"Secret-Hook","url":"https://hooks.example.com/x","events":["release.recorded"]}"#,
        ),
    )
    .await?;
    assert_eq!(created, StatusCode::CREATED, "{webhook}");
    let ids = json!({
        "webhookId": webhook["webhook"]["id"],
        "projectId": project,
        "stageId": id_of(&stage)?,
        "serviceId": service,
        "serviceVersionId": id_of(&version)?,
        "trainId": id_of(&train)?,
        "version": "1.0.0",
        "name": "Secret-Train",
    });

    let mounted: BTreeSet<(String, String)> = [
        builtin_operations(),
        project_routes(projects()).operations().to_vec(),
        sprint_routes(sprints_over(Arc::new(InMemoryProjects::default())))
            .operations()
            .to_vec(),
        stage_routes(stages()).operations().to_vec(),
        service_routes(services()).operations().to_vec(),
        stage_rule_routes(rules()).operations().to_vec(),
        version_routes(versions(), events()).operations().to_vec(),
        stage_event_routes(events()).operations().to_vec(),
        release_routes(releases(), events()).operations().to_vec(),
        history_routes(history()).operations().to_vec(),
        train_routes(train_api()).operations().to_vec(),
        schedule_routes(schedule_over(Arc::new(InMemoryProjects::default())))
            .operations()
            .to_vec(),
        release_overview_routes(overview_over(Arc::new(InMemoryProjects::default())))
            .operations()
            .to_vec(),
        staging_routes(board_over(Arc::new(InMemoryProjects::default())))
            .operations()
            .to_vec(),
        webhook_routes(webhooks_over(Arc::new(InMemoryProjects::default())))
            .operations()
            .to_vec(),
    ]
    .into_iter()
    .flatten()
    .map(|o| (o.method.to_owned(), o.path))
    .collect();

    let mut probed = 0;
    let mut not_mounted = Vec::new();
    for tool in tracersaurus_api::mcp_contract()["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let name = tool["name"].as_str().ok_or("tool name")?;
        let (method, path) = tool["rest"]
            .as_str()
            .and_then(|r| r.split_once(' '))
            .ok_or("rest")?;
        if !mounted.contains(&(method.to_owned(), path.to_owned())) {
            not_mounted.push(name.to_owned());
            continue;
        }
        let has_path_id = path.contains('{');
        if !has_path_id && method != "GET" {
            // Creating something names no foreign id: it makes the caller's own.
            // `register_release` names its project in the body: probed above.
            continue;
        }
        let mut arguments = serde_json::Map::new();
        for required in tool["inputSchema"]["required"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            let key = required.as_str().ok_or("required")?;
            let value = match key {
                "body" => json!({}),
                "etag" => json!("\"1\""),
                "idempotencyKey" => json!("cross-tenant-key-1"),
                other => ids
                    .get(other)
                    .cloned()
                    .ok_or_else(|| format!("{name}: no fixture value for argument {other}"))?,
            };
            arguments.insert(key.to_owned(), value);
        }
        let as_other = mcp_call(&app, "other", name, Value::Object(arguments.clone())).await?;
        assert!(
            !as_other.to_string().contains("Secret"),
            "{name} showed acme data to another tenant: {as_other}"
        );
        let succeeded = as_other["result"]["structuredContent"]["status"]
            .as_u64()
            .is_some_and(|s| s < 300);
        if has_path_id {
            assert!(
                !succeeded,
                "{name} succeeded for another tenant: {as_other}"
            );
        }
        if method == "GET" && has_path_id {
            // The probe is meaningful: the owner gets the same call answered.
            let as_owner = mcp_call(&app, "acme", name, Value::Object(arguments)).await?;
            assert_eq!(
                as_owner["result"]["structuredContent"]["status"], 200,
                "{name}: the owner's call must work, or the probe proves nothing: {as_owner}"
            );
        }
        probed += 1;
    }
    assert!(probed >= 20, "only {probed} tools probed");
    // Not covered here: the tools of operations this harness does not mount.
    not_mounted.sort();
    assert_eq!(
        not_mounted,
        [
            "add_dependency",
            "find_dependents",
            "find_service_dependents",
            "get_dependency_graph",
            "get_package",
            "get_sbom",
            "list_dependencies",
            "list_sboms",
            "list_tag_keys",
            "remove_dependency",
            "search_packages",
            "update_package_tags",
            "upload_sbom",
        ],
        "the tools without a probe changed: mount the routes of a new tool here, \
         and shorten this list for a tool that now has one"
    );
    Ok(())
}

async fn mcp_call(
    app: &Router,
    token: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": arguments}});
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(message.to_string()))?,
        )
        .await?;
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A history with one entry of acme's, kept apart by tenant as RLS does
/// (the database side is in `infrastructure/tests/history.rs`).
struct AcmeHistory;

impl HistoryRepository for AcmeHistory {
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        _: &'a ChangeQuery,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<ChangeItem>, HistoryError>> + Send + 'a>,
    > {
        let rows = (tenant.as_str() == ACME).then(|| ChangeItem {
            id: 1,
            at: std::time::SystemTime::UNIX_EPOCH,
            actor_kind: "user".to_owned(),
            actor_id: "acme-user".to_owned(),
            actor_name: "Ada".to_owned(),
            entity: "project".to_owned(),
            operation: "create".to_owned(),
            project_id: None,
            service_id: None,
            service_version_id: None,
            subject: "shop".to_owned(),
            changes: json!({ "release_notes": [null, "secret"] }),
        });
        Box::pin(async move { Ok(rows.into_iter().collect()) })
    }
}

fn history() -> Arc<History> {
    Arc::new(History::new(Arc::new(AcmeHistory)))
}

#[tokio::test]
async fn req_aud_005_changes_of_another_tenant_are_never_listed() -> TestResult {
    for (token, expected) in [("acme", 1), ("other", 0)] {
        let app = app_with_routes(history_routes(history()));
        let (status, _, body) = send(&app, token, "GET", "/changes", None, None).await?;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["items"].as_array().map(Vec::len), Some(expected));
        if token == "acme" {
            assert_eq!(body["items"][0]["changes"][0]["field"], "releaseNotes");
        }
    }
    let app = app_with_routes(history_routes(history()));
    for bad in ["sort=at", "entity=apiKey", "from=yesterday", "projectId=1"] {
        let (status, _, body) =
            send(&app, "acme", "GET", &format!("/changes?{bad}"), None, None).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
    }
    Ok(())
}
