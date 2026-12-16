//! The write rate limit per tenant (task T1.15): writes beyond the limit are
//! 429 with `Retry-After`, reads and the other operations are not counted.

use std::{sync::Arc, time::SystemTime};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use tracersaurus_api::{Authentication, Limits, Metrics, project_routes, router_observed, v1};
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
        v1(
            Authentication::Dev(Box::new(context)),
            project_routes(projects).with_write_limit(per_minute),
        ),
        Arc::new(Metrics::new()),
    )
}

async fn send(
    app: &Router,
    method: &str,
    body: Option<&str>,
) -> Result<(StatusCode, Option<String>, Value), Box<dyn std::error::Error>> {
    let mut request = Request::builder().method(method).uri("/api/v1/projects");
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.unwrap_or("").to_owned()))?)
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

#[tokio::test]
async fn writes_beyond_the_limit_are_429_with_retry_after_and_reads_go_on() -> TestResult {
    let app = app(2);
    for name in ["one", "two"] {
        let (status, _, _) = send(&app, "POST", Some(&format!(r#"{{"name":"{name}"}}"#))).await?;
        assert_eq!(status, StatusCode::CREATED, "{name}");
    }
    let (status, retry, body) = send(&app, "POST", Some(r#"{"name":"three"}"#)).await?;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(retry.is_some_and(|r| r.parse::<u64>().is_ok_and(|s| s >= 1)));
    assert!(
        body["detail"].as_str().is_some_and(|d| d.contains("write")),
        "{body}"
    );
    for _ in 0..5 {
        let (status, _, _) = send(&app, "GET", None).await?;
        assert_eq!(status, StatusCode::OK, "reads are not counted");
    }
    Ok(())
}

#[tokio::test]
async fn a_limit_of_zero_switches_it_off() -> TestResult {
    let app = app(0);
    for index in 0..5 {
        let (status, _, _) = send(&app, "POST", Some(&format!(r#"{{"name":"p{index}"}}"#))).await?;
        assert_eq!(status, StatusCode::CREATED);
    }
    Ok(())
}
