//! The MCP call limit per caller (task T8b.6): calls beyond the limit are 429
//! with `Retry-After`; the REST routes are not counted.

use std::{sync::Arc, time::SystemTime};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, McpOptions, Metrics, project_routes, router_observed,
    v1_with_mcp_options,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    testing::InMemoryProjects,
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

fn app(per_minute: u32) -> Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    };
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    let projects = Arc::new(Projects::new(
        Arc::new(InMemoryProjects::default()),
        clock,
        Arc::new(Quiet),
    ));
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp_options(
            Authentication::Dev(Box::new(context)),
            project_routes(projects),
            McpOptions {
                authentication: None,
                rate_per_minute: per_minute,
            },
        ),
        Arc::new(Metrics::new()),
    )
}

async fn post(
    app: &Router,
    path: &str,
    body: &str,
) -> Result<(StatusCode, Option<String>, Value), Box<dyn std::error::Error>> {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))?,
        )
        .await?;
    let status = response.status();
    let retry = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        retry,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

const LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;

#[tokio::test]
async fn calls_beyond_the_limit_are_429_and_the_rest_api_is_not_counted() -> TestResult {
    let app = app(3);
    for n in 0..3 {
        let (status, _, _) = post(&app, "/mcp", LIST).await?;
        assert_eq!(status, StatusCode::OK, "call {n}");
    }
    let (status, retry, body) = post(&app, "/mcp", LIST).await?;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert!(retry.is_some(), "Retry-After is set");
    assert!(
        body["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("MCP call limit"),
        "{body}"
    );
    // REST reads and writes still pass.
    let rest = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/projects")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(rest.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn zero_switches_the_limit_off() -> TestResult {
    let app = app(0);
    for _ in 0..50 {
        let (status, _, _) = post(&app, "/mcp", LIST).await?;
        assert_eq!(status, StatusCode::OK);
    }
    Ok(())
}
