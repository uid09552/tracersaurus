//! HTTP behavior of the stage event operations (REQ-EVT-001 to 010): statuses,
//! the Idempotency-Key, corrections, the derived status on the version, and problem bodies.

use std::{sync::Arc, time::SystemTime};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, project_routes, router_observed, service_routes,
    stage_event_routes, stage_routes, v1, version_routes,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    services::Services,
    stage_events::StageEvents,
    stages::Stages,
    testing::InMemoryProjects,
    versions::Versions,
};
use tracersaurus_domain::{Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

struct World {
    projects: Arc<Projects>,
    services: Arc<Services>,
    versions: Arc<Versions>,
    stages: Arc<Stages>,
    events: Arc<StageEvents>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    World {
        projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        services: Arc::new(Services::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        versions: Arc::new(Versions::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        stages: Arc::new(Stages::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        events: Arc::new(StageEvents::new(store, clock, Arc::new(Quiet))),
    }
}

fn app(w: &World, tenant: &str, role: Role) -> Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(tenant).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    };
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(
            Authentication::Dev(Box::new(context)),
            project_routes(w.projects.clone())
                .merge(service_routes(w.services.clone()))
                .merge(version_routes(w.versions.clone(), w.events.clone()))
                .merge(stage_routes(w.stages.clone()))
                .merge(stage_event_routes(w.events.clone())),
        ),
        Arc::new(Metrics::new()),
    )
}

struct Reply {
    status: StatusCode,
    body: Value,
}

fn send(
    app: Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> impl std::future::Future<Output = Result<Reply, Box<dyn std::error::Error>>> + use<> {
    let (method, path) = (method.to_owned(), path.to_owned());
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
        .collect();
    let body = body.map(str::to_owned);
    async move {
        let mut request = Request::builder()
            .method(method.as_str())
            .uri(format!("/api/v1{path}"));
        if body.is_some() {
            request = request.header("content-type", "application/json");
        }
        for (name, value) in &headers {
            request = request.header(name, value);
        }
        let response = app
            .oneshot(request.body(Body::from(body.unwrap_or_default()))?)
            .await?;
        let status = response.status();
        let bytes = response.into_body().collect().await?.to_bytes();
        Ok(Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        })
    }
}

async fn project(w: &World) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let made = send(
        app(w, ACME, Role::User),
        "POST",
        "/projects",
        &[],
        Some(&json!({ "name": "shop" }).to_string()),
    )
    .await?;
    let id = made.body["id"].as_str().ok_or("project id")?.to_owned();
    let stages = send(
        app(w, ACME, Role::User),
        "GET",
        &format!("/projects/{id}/stages"),
        &[],
        None,
    )
    .await?;
    let ids = stages.body["items"]
        .as_array()
        .ok_or("stages")?
        .iter()
        .map(|s| s["id"].as_str().map(str::to_owned).ok_or("stage id"))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((id, ids))
}

/// A version of a new service, and the stages of its project.
async fn version(w: &World) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let (project, stages) = project(w).await?;
    let service = send(
        app(w, ACME, Role::User),
        "POST",
        &format!("/projects/{project}/services"),
        &[],
        Some(&json!({"name":"orders"}).to_string()),
    )
    .await?;
    let service = service.body["id"].as_str().ok_or("service id")?.to_owned();
    let made = send(
        app(w, ACME, Role::User),
        "PUT",
        &format!("/services/{service}/versions/1.0.0"),
        &[],
        Some("{}"),
    )
    .await?;
    Ok((
        made.body["id"].as_str().ok_or("version id")?.to_owned(),
        stages,
    ))
}

async fn record(
    w: &World,
    version: &str,
    key: Option<&str>,
    body: &Value,
) -> Result<Reply, Box<dyn std::error::Error>> {
    let headers: Vec<(&str, &str)> = key.map(|k| ("idempotency-key", k)).into_iter().collect();
    send(
        app(w, ACME, Role::User),
        "POST",
        &format!("/service-versions/{version}/stage-events"),
        &headers,
        Some(&body.to_string()),
    )
    .await
}

async fn history(
    w: &World,
    version: &str,
    query: &str,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::Viewer),
        "GET",
        &format!("/service-versions/{version}/stage-events{query}"),
        &[],
        None,
    )
    .await
}

#[tokio::test]
async fn a_planned_event_is_recorded_with_201_and_listed() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    let body = json!({"stageId": stages[0], "kind": "planned", "plannedDate": "2027-01-15"});
    let made = record(&w, &version, Some("key-00000001"), &body).await?;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["kind"], "planned");
    assert_eq!(made.body["plannedDate"], "2027-01-15");
    assert_eq!(made.body["source"], "manual");
    assert_eq!(made.body["recordedBy"]["id"], "user-1");
    let listed = history(&w, &version, "").await?;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body["items"].as_array().map(Vec::len), Some(1));
    Ok(())
}

#[tokio::test]
async fn the_key_is_required_and_a_replay_returns_200() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    let body = json!({"stageId": stages[0], "kind": "planned", "plannedDate": "2027-01-15"});
    for key in [None, Some("short")] {
        let refused = record(&w, &version, key, &body).await?;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    }
    let first = record(&w, &version, Some("key-00000001"), &body).await?;
    let again = record(&w, &version, Some("key-00000001"), &body).await?;
    assert_eq!(
        (first.status, again.status),
        (StatusCode::CREATED, StatusCode::OK)
    );
    assert_eq!(first.body, again.body);
    let other = json!({"stageId": stages[0], "kind": "planned", "plannedDate": "2027-01-16"});
    let clash = record(&w, &version, Some("key-00000001"), &other).await?;
    assert_eq!(clash.status, StatusCode::CONFLICT);
    Ok(())
}

#[tokio::test]
async fn broken_rules_are_422_with_the_field() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    for (body, pointer) in [
        (
            json!({"stageId": stages[0], "kind": "planned"}),
            "/plannedDate",
        ),
        (json!({"stageId": stages[0], "kind": "skipped"}), "/reason"),
        (
            json!({"stageId": stages[0], "kind": "released", "actualAt": "soon"}),
            "/actualAt",
        ),
        (
            json!({"stageId": stages[0], "kind": "released", "actualAt": "9999-12-31T23:59:59-10:00"}),
            "/actualAt",
        ),
        (json!({"stageId": stages[0], "kind": "later"}), "/kind"),
        (
            json!({"stageId": stages[0], "kind": "planned", "plannedDate": "2027-01-15", "x": 1}),
            "/x",
        ),
    ] {
        let refused = record(&w, &version, Some("key-00000001"), &body).await?;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            refused.body.to_string().contains(pointer),
            "{}",
            refused.body
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_second_release_conflicts_unless_it_corrects_the_first() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    let released =
        json!({"stageId": stages[0], "kind": "released", "actualAt": "2027-01-16T09:30:00Z"});
    let first = record(&w, &version, Some("key-00000001"), &released).await?;
    assert_eq!(first.status, StatusCode::CREATED);
    let second = record(&w, &version, Some("key-00000002"), &released).await?;
    assert_eq!(second.status, StatusCode::CONFLICT);
    let correction = json!({
        "stageId": stages[0], "kind": "released", "actualAt": "2027-01-16T08:00:00Z",
        "supersedes": first.body["id"], "reason": "wrong time"
    });
    let fixed = record(&w, &version, Some("key-00000003"), &correction).await?;
    assert_eq!(fixed.status, StatusCode::CREATED, "{}", fixed.body);
    let listed = history(&w, &version, "").await?;
    assert_eq!(listed.body["items"][0]["supersededBy"], fixed.body["id"]);
    Ok(())
}

#[tokio::test]
async fn the_version_shows_the_derived_status_and_the_release_time() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    let before = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/service-versions/{version}"),
        &[],
        None,
    )
    .await?;
    assert_eq!(
        before.body["stages"].as_array().map(Vec::len),
        Some(stages.len())
    );
    assert!(
        before.body["stages"]
            .as_array()
            .is_some_and(|s| s.iter().all(|s| s["state"] == "notPlanned"))
    );
    assert_eq!(before.body.get("releasedAt"), None);
    let plan = json!({"stageId": stages[0], "kind": "planned", "plannedDate": "2027-01-15"});
    record(&w, &version, Some("key-00000001"), &plan).await?;
    let after = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/service-versions/{version}"),
        &[],
        None,
    )
    .await?;
    assert_eq!(after.body["stages"][0]["state"], "planned");
    assert_eq!(after.body["stages"][0]["plannedDate"], "2027-01-15");
    Ok(())
}

#[tokio::test]
async fn the_history_filters_by_stage_and_pages() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    for (n, stage) in [&stages[0], &stages[1], &stages[0]].into_iter().enumerate() {
        let body =
            json!({"stageId": stage, "kind": "planned", "plannedDate": format!("2027-01-1{n}")});
        record(&w, &version, Some(&format!("key-0000000{n}")), &body).await?;
    }
    let only = history(&w, &version, &format!("?stageId={}", stages[0])).await?;
    assert_eq!(only.body["items"].as_array().map(Vec::len), Some(2));
    let first = history(&w, &version, "?limit=2").await?;
    assert_eq!(first.body["items"].as_array().map(Vec::len), Some(2));
    let cursor = first.body["nextCursor"]
        .as_str()
        .ok_or("cursor")?
        .to_owned();
    let rest = history(&w, &version, &format!("?limit=2&cursor={cursor}")).await?;
    assert_eq!(rest.body["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(rest.body.get("nextCursor"), None);
    // A cursor made for another filter is refused.
    let wrong = history(
        &w,
        &version,
        &format!("?stageId={}&cursor={cursor}", stages[0]),
    )
    .await?;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    for query in ["?stageId=nope", "?sort=-recordedAt", "?other=1"] {
        assert_eq!(
            history(&w, &version, query).await?.status,
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_viewer_cannot_record_and_an_unknown_version_is_404() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    let body = json!({"stageId": stages[0], "kind": "planned", "plannedDate": "2027-01-15"});
    let denied = send(
        app(&w, ACME, Role::Viewer),
        "POST",
        &format!("/service-versions/{version}/stage-events"),
        &[("idempotency-key", "key-00000001")],
        Some(&body.to_string()),
    )
    .await?;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let back = json!({"stageId": stages[0], "kind": "rolledBack", "reason": "x"});
    let denied = send(
        app(&w, ACME, Role::Viewer),
        "POST",
        &format!("/service-versions/{version}/stage-events"),
        &[("idempotency-key", "key-00000002")],
        Some(&back.to_string()),
    )
    .await?;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let unknown = "30000000-0000-4000-8000-0000000000ff";
    assert_eq!(
        record(&w, unknown, Some("key-00000001"), &body)
            .await?
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        history(&w, unknown, "").await?.status,
        StatusCode::NOT_FOUND
    );
    Ok(())
}

/// Nanoseconds are valid RFC 3339; the refusal names the limit (#262).
#[tokio::test]
async fn a_time_with_nanoseconds_is_refused_with_the_limit() -> TestResult {
    let w = world();
    let (version, stages) = version(&w).await?;
    let body = json!({
        "stageId": stages[0], "kind": "released", "actualAt": "2026-12-01T10:00:00.123456789Z"
    });
    let refused = record(&w, &version, Some("key-00000001"), &body).await?;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        refused.body["errors"][0]["message"],
        "must be an RFC 3339 time with at most 6 fraction digits"
    );
    Ok(())
}
