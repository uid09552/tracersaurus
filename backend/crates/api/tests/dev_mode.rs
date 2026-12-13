//! The HTTP side of dev mode (task T1.12, design section 6): the marker
//! header on every response and the `Host` and `Origin` checks that block DNS
//! rebinding and cross-site calls to a developer's localhost.

use std::{future::Future, pin::Pin, sync::Arc};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
    routing::get,
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use tracersaurus_api::{Limits, Metrics, router_dev_mode, router_observed};
use tracersaurus_application::ports::Readiness;

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

fn app(dev: bool) -> Router {
    let routes = Router::new().route("/thing", get(|| async { "ok" }));
    let (limits, ready, metrics) = (Limits::default(), Arc::new(Ready), Arc::new(Metrics::new()));
    if dev {
        router_dev_mode(limits, ready, routes, metrics)
    } else {
        router_observed(limits, ready, routes, metrics)
    }
}

async fn call(
    app: Router,
    path: &str,
    host: Option<&str>,
    origin: Option<&str>,
) -> Result<(StatusCode, Option<String>, Value), Box<dyn std::error::Error>> {
    let mut request = Request::get(path);
    if let Some(host) = host {
        request = request.header("host", host);
    }
    if let Some(origin) = origin {
        request = request.header("origin", origin);
    }
    let response = app.oneshot(request.body(Body::empty())?).await?;
    let status = response.status();
    let marker = response
        .headers()
        .get("x-tracersaurus-dev-mode")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await?.to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, marker, body))
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn every_response_carries_the_marker_header() -> TestResult {
    for path in ["/healthz", "/readyz", "/thing", "/no/such/path"] {
        let (_, marker, _) = call(app(true), path, Some("localhost:8080"), None).await?;
        assert_eq!(marker.as_deref(), Some("true"), "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn normal_mode_has_no_marker_and_no_host_check() -> TestResult {
    let (status, marker, _) = call(app(false), "/thing", Some("api.example.com"), None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(marker, None);
    Ok(())
}

#[tokio::test]
async fn only_loopback_host_names_are_accepted() -> TestResult {
    for host in [
        "localhost",
        "localhost:8080",
        "127.0.0.1:8080",
        "[::1]:8080",
        "[::1]",
    ] {
        let (status, _, _) = call(app(true), "/thing", Some(host), None).await?;
        assert_eq!(status, StatusCode::OK, "{host}");
    }
    for host in [
        "evil.example.com",
        "localhost.evil.com",
        "127.0.0.1.evil.com:80",
        "0.0.0.0:8080",
        "",
    ] {
        let (status, marker, body) = call(app(true), "/thing", Some(host), None).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "{host:?}");
        assert_eq!(marker.as_deref(), Some("true"), "even a refusal is marked");
        assert_eq!(body["status"], 403);
        assert!(body["traceId"].is_string(), "a normal problem body: {body}");
    }
    let (status, _, _) = call(app(true), "/thing", None, None).await?;
    assert_eq!(status, StatusCode::FORBIDDEN, "no Host at all");
    Ok(())
}

#[tokio::test]
async fn a_foreign_origin_is_refused_and_a_local_one_is_not() -> TestResult {
    for origin in [
        "http://localhost:4200",
        "http://127.0.0.1:4200",
        "http://[::1]:4200",
    ] {
        let (status, _, _) = call(app(true), "/thing", Some("localhost"), Some(origin)).await?;
        assert_eq!(status, StatusCode::OK, "{origin}");
    }
    for origin in [
        "https://evil.example.com",
        "http://localhost.evil.com",
        "null",
        "garbage",
    ] {
        let (status, _, _) = call(app(true), "/thing", Some("localhost"), Some(origin)).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "{origin}");
    }
    Ok(())
}
