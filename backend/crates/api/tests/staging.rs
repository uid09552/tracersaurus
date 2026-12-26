//! HTTP behavior of `getStagingBoard` (REQ-BOARD-001 to 003): the shape, query
//! checks, paging and the roles.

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
    stage_event_routes, stage_routes, staging_routes, v1, version_routes,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    services::Services,
    stage_events::StageEvents,
    stages::Stages,
    staging_board::StagingBoard,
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
    board: Arc<StagingBoard>,
}

/// One store behind all use cases.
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
        events: Arc::new(StageEvents::new(
            store.clone(),
            clock.clone(),
            Arc::new(Quiet),
        )),
        board: Arc::new(StagingBoard::new(store.clone(), store)),
    }
}

fn app(w: &World, role: Role) -> Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Train Engineer".to_owned(),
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
                .merge(stage_event_routes(w.events.clone()))
                .merge(staging_routes(w.board.clone())),
        ),
        Arc::new(Metrics::new()),
    )
}

struct Reply {
    status: StatusCode,
    body: Value,
}

async fn send(
    w: &World,
    role: Role,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Result<Reply, Box<dyn std::error::Error>> {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"));
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app(w, role)
        .oneshot(request.body(Body::from(body.unwrap_or_default().to_owned()))?)
        .await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok(Reply {
        status,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    })
}

async fn user(
    w: &World,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(w, Role::User, method, path, &[], body).await
}

fn text(value: &Value) -> Result<String, Box<dyn std::error::Error>> {
    Ok(value.as_str().ok_or("not a string")?.to_owned())
}

async fn setup(w: &World) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let project = user(w, "POST", "/projects", Some(r#"{"name":"shop"}"#)).await?;
    let id = text(&project.body["id"])?;
    let stages = user(w, "GET", &format!("/projects/{id}/stages"), None).await?;
    let ids = stages.body["items"]
        .as_array()
        .ok_or("stages")?
        .iter()
        .map(|s| text(&s["id"]))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((id, ids))
}

async fn version(
    w: &World,
    project: &str,
    service: &str,
    version: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let made = user(
        w,
        "POST",
        &format!("/projects/{project}/services"),
        Some(&json!({"name": service}).to_string()),
    )
    .await;
    let service_id = match made {
        Ok(r) if r.status == StatusCode::CREATED => text(&r.body["id"])?,
        _ => {
            let found = user(
                w,
                "GET",
                &format!("/projects/{project}/services?name={service}"),
                None,
            )
            .await?;
            text(&found.body["items"][0]["id"])?
        }
    };
    let made = user(
        w,
        "PUT",
        &format!("/services/{service_id}/versions/{version}"),
        Some("{}"),
    )
    .await?;
    text(&made.body["id"])
}

async fn record(w: &World, version: &str, key: &str, body: Value) -> TestResult {
    let sent = send(
        w,
        Role::User,
        "POST",
        &format!("/service-versions/{version}/stage-events"),
        &[("idempotency-key", key)],
        Some(&body.to_string()),
    )
    .await?;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    Ok(())
}

#[tokio::test]
async fn the_board_has_a_row_per_service_and_a_cell_per_stage() -> TestResult {
    let w = world();
    let (project, stages) = setup(&w).await?;
    let v340 = version(&w, &project, "orders", "3.4.0").await?;
    let v350 = version(&w, &project, "orders", "3.5.0").await?;
    version(&w, &project, "cart", "1.0.0").await?;
    let prod = stages.last().ok_or("stage")?;
    record(
        &w,
        &v340,
        "board-key-0001",
        json!({"stageId": prod, "kind": "released", "actualAt": "2027-01-16T09:30:00Z"}),
    )
    .await?;
    record(
        &w,
        &v350,
        "board-key-0002",
        json!({"stageId": prod, "kind": "planned", "plannedDate": "2027-02-02"}),
    )
    .await?;
    let board = send(
        &w,
        Role::Viewer,
        "GET",
        &format!("/projects/{project}/staging"),
        &[],
        None,
    )
    .await?;
    assert_eq!(board.status, StatusCode::OK);
    assert_eq!(board.body["projectId"], json!(project));
    assert_eq!(
        board.body["stages"].as_array().map(Vec::len),
        Some(stages.len())
    );
    let rows = board.body["rows"].as_array().ok_or("rows")?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["serviceName"], "cart");
    assert_eq!(rows[1]["serviceName"], "orders");
    let cells = rows[1]["cells"].as_array().ok_or("cells")?;
    assert_eq!(cells.len(), stages.len());
    let cell = &cells[stages.len() - 1];
    assert_eq!(cell["stageId"], json!(prod));
    assert_eq!(cell["requirement"], "optional");
    assert_eq!(cell["latestReleased"]["version"], "3.4.0");
    assert_eq!(cell["latestReleased"]["actualAt"], "2027-01-16T09:30:00Z");
    assert_eq!(cell["nextPlanned"]["version"], "3.5.0");
    assert_eq!(cell["nextPlanned"]["plannedDate"], "2027-02-02");
    // a cell without data has neither field
    assert!(cells[0].get("latestReleased").is_none());
    assert!(cells[0].get("nextPlanned").is_none());
    assert!(board.body.get("nextCursor").is_none());
    Ok(())
}

#[tokio::test]
async fn the_board_pages_and_rejects_bad_queries() -> TestResult {
    let w = world();
    let (project, _) = setup(&w).await?;
    for name in ["a", "b", "c"] {
        version(&w, &project, name, "1.0.0").await?;
    }
    let path = format!("/projects/{project}/staging");
    let first = user(&w, "GET", &format!("{path}?limit=2"), None).await?;
    assert_eq!(first.body["rows"].as_array().map(Vec::len), Some(2));
    let cursor = text(&first.body["nextCursor"])?;
    let second = user(&w, "GET", &format!("{path}?limit=2&cursor={cursor}"), None).await?;
    assert_eq!(second.body["rows"].as_array().map(Vec::len), Some(1));
    assert!(second.body.get("nextCursor").is_none());
    for bad in [
        "?includeArchived=maybe",
        "?limit=0",
        "?cursor=nonsense",
        "?unknown=1",
    ] {
        let answer = user(&w, "GET", &format!("{path}{bad}"), None).await?;
        assert!(
            answer.status == StatusCode::BAD_REQUEST
                || answer.status == StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            answer.status
        );
    }
    let unknown = user(
        &w,
        "GET",
        "/projects/00000000-0000-4000-8000-0000000000ff/staging",
        None,
    )
    .await?;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    Ok(())
}

/// REQ-BOARD-005: `asOf` is repeated in the answer, in UTC, and a cursor
/// belongs to one `asOf`.
#[tokio::test]
async fn the_past_board_repeats_its_time_and_binds_the_cursor_to_it() -> TestResult {
    let w = world();
    let (project, stages) = setup(&w).await?;
    let prod = stages.last().ok_or("stage")?;
    for (n, name) in ["a", "b", "c"].into_iter().enumerate() {
        let id = version(&w, &project, name, "1.0.0").await?;
        record(
            &w,
            &id,
            &format!("past-key-000{n}"),
            json!({"stageId": prod, "kind": "released", "actualAt": "2027-01-02T10:00:00Z"}),
        )
        .await?;
    }
    let path = format!("/projects/{project}/staging");
    let get = async |query: &str| {
        send(
            &w,
            Role::Viewer,
            "GET",
            &format!("{path}{query}"),
            &[],
            None,
        )
        .await
    };
    let then = get("?limit=2&asOf=2027-01-03T01:00:00%2B01:00").await?;
    assert_eq!(then.status, StatusCode::OK, "{}", then.body);
    assert_eq!(then.body["asOf"], "2027-01-03T00:00:00Z");
    let cursor = text(&then.body["nextCursor"])?;
    // The same time written differently is the same asOf.
    let second = get(&format!(
        "?limit=2&asOf=2027-01-03T00:00:00Z&cursor={cursor}"
    ))
    .await?;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["rows"][0]["serviceName"], "c");

    let current = get("?limit=2").await?;
    assert!(current.body.get("asOf").is_none(), "{}", current.body);
    let plain = text(&current.body["nextCursor"])?;
    for refused in [
        format!("?limit=2&asOf=2027-01-04T00:00:00Z&cursor={cursor}"),
        format!("?limit=2&cursor={cursor}"),
        format!("?limit=2&asOf=2027-01-03T00:00:00Z&cursor={plain}"),
    ] {
        let answer = get(&refused).await?;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{refused}");
    }
    for bad in ["yesterday", "2027-01-03", "", "2027-01-03T00:00:00"] {
        let answer = get(&format!("?asOf={bad}")).await?;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(answer.body["errors"][0]["pointer"], "#/query/asOf", "{bad}");
    }
    let twice = get("?asOf=2027-01-03T00:00:00Z&asOf=2027-01-03T00:00:00Z").await?;
    assert_eq!(twice.status, StatusCode::BAD_REQUEST);
    Ok(())
}
