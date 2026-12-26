//! `POST /releases` and the MCP tool `register_release` over HTTP (REQ-VER-009
//! to 011): statuses, headers, problem types and roles. The rules themselves
//! are tested in the application crate.

use std::{sync::Arc, time::SystemTime};

use axum::{Router, body::Body, http::Request};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, project_routes, release_routes, router_observed, v1_with_mcp,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    releases::Releases,
    stage_events::StageEvents,
    testing::InMemoryProjects,
};
use tracersaurus_domain::{Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;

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

fn app(store: &Arc<InMemoryProjects>, role: Role) -> Result<Router, Box<dyn std::error::Error>> {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new("0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f")?,
        tenant: TenantName::new("acme")?,
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    };
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    let quiet = Arc::new(Quiet);
    let events = Arc::new(StageEvents::new(
        store.clone(),
        clock.clone(),
        quiet.clone(),
    ));
    let releases = Arc::new(Releases::new(store.clone(), clock.clone(), quiet.clone()));
    let routes = project_routes(Arc::new(Projects::new(store.clone(), clock, quiet)))
        .merge(release_routes(releases, events));
    Ok(router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(Authentication::Dev(Box::new(context)), routes),
        Arc::new(Metrics::new()),
    ))
}

struct Reply {
    status: u16,
    location: Option<String>,
    etag: bool,
    body: Value,
}

async fn post(app: &Router, path: &str, body: Value) -> Result<Reply, Box<dyn std::error::Error>> {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))?;
    let response = app.clone().oneshot(request).await?;
    let status = response.status().as_u16();
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (location, etag) = (header("location"), header("etag").is_some());
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok(Reply {
        status,
        location,
        etag,
        body: serde_json::from_slice(&bytes)?,
    })
}

async fn shop() -> Result<(Arc<InMemoryProjects>, Router), Box<dyn std::error::Error>> {
    let store = Arc::new(InMemoryProjects::default());
    let app = app(&store, Role::User)?;
    let made = post(
        &app,
        "/api/v1/projects",
        json!({"name": "shop", "stages": ["int", "prod"]}),
    )
    .await?;
    assert_eq!(made.status, 201);
    Ok((store, app))
}

const RELEASES: &str = "/api/v1/releases";

#[tokio::test]
async fn a_release_is_created_then_repeated_then_refused_for_another_date() -> TestResult {
    let (_, app) = shop().await?;
    let mut body = json!({"project": "shop", "service": "orders", "version": "1.0.0",
        "stage": "prod", "releaseNotes": "First", "tags": {"commit": "abc"}});
    let made = post(&app, RELEASES, body.clone()).await?;
    assert_eq!(made.status, 201, "{}", made.body);
    let id = made.body["id"].as_str().ok_or("id")?;
    assert_eq!(
        made.location.as_deref(),
        Some(format!("/api/v1/service-versions/{id}").as_str())
    );
    assert!(made.etag);
    assert_eq!(made.body["serviceName"], "orders");
    assert_eq!(made.body["releaseNotes"], "First");
    assert_eq!(made.body["stages"][1]["state"], "released");

    let again = post(&app, RELEASES, body.clone()).await?;
    assert_eq!((again.status, again.location), (200, None));
    assert_eq!(again.body, made.body);

    body["date"] = json!("2027-01-01");
    let refused = post(&app, RELEASES, body).await?;
    assert_eq!(refused.status, 409);
    assert_eq!(
        refused.body["type"],
        "https://tracersaurus.dev/problems/stage-already-released"
    );
    let detail = refused.body["detail"].as_str().unwrap_or_default();
    assert!(detail.contains("2027-01-15T08:00:00"), "{detail}");
    Ok(())
}

#[tokio::test]
async fn bad_bodies_are_refused_with_every_problem() -> TestResult {
    let (_, app) = shop().await?;
    let unknown_field = json!({"project": "shop", "service": "s", "version": "1", "stages": "x"});
    assert_eq!(post(&app, RELEASES, unknown_field).await?.status, 422);
    let body = json!({"project": "shop", "service": "s", "version": "a b", "stage": "nope",
        "date": "2027-13-01"});
    let refused = post(&app, RELEASES, body).await?;
    assert_eq!(refused.status, 422);
    let pointers: Vec<&str> = refused.body["errors"]
        .as_array()
        .ok_or("errors")?
        .iter()
        .filter_map(|e| e["pointer"].as_str())
        .collect();
    assert_eq!(pointers, ["/version", "/date", "/stage"]);
    assert_eq!(refused.body["allowed"], json!(["int", "prod"]));
    Ok(())
}

#[tokio::test]
async fn a_viewer_cannot_register_a_release() -> TestResult {
    let (store, _) = shop().await?;
    let viewer = app(&store, Role::Viewer)?;
    let body = json!({"project": "shop", "service": "orders", "version": "1.0.0"});
    assert_eq!(post(&viewer, RELEASES, body).await?.status, 403);
    Ok(())
}

#[tokio::test]
async fn the_mcp_tool_does_the_same() -> TestResult {
    let (_, app) = shop().await?;
    let body = json!({"project": "shop", "service": "orders", "version": "1.0.0", "stage": "int"});
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "register_release", "arguments": {"body": body}}});
    let answer = post(&app, "/mcp", message).await?;
    let by_tool = &answer.body["result"]["structuredContent"]["data"];
    assert_eq!(by_tool["stages"][0]["state"], "released", "{}", answer.body);
    let by_rest = post(&app, RELEASES, body).await?;
    assert_eq!(by_rest.status, 200);
    assert_eq!(by_rest.body["id"], by_tool["id"]);
    Ok(())
}
