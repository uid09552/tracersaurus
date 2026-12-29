//! REST adapter. Translates HTTP into application calls.
//!
//! Handlers stay thin. This crate holds the shared HTTP layer (task T1.6):
//! one problem shape ([`ApiError`]), cursor paging ([`Page`], [`Cursor`]),
//! list parameters ([`QuerySpec`]), strict bodies ([`ValidJson`]) and the
//! limits, applied once in [`router_with`]. The probes are `/healthz`
//! (liveness) and `/readyz` (readiness).

mod api_keys;
mod auth;
mod dependencies;
mod dependency_graph;
mod dependents;
mod dev;
mod docs;
mod failed_keys;
mod history;
mod json;
mod mcp;
mod metrics;
mod nul;
pub mod openapi;
mod package_tags;
mod packages;
mod pagination;
mod problem;
mod projects;
mod query;
mod release_overview;
mod releases;
mod sboms;
mod schedule;
mod services;
mod sprints;
mod stack;
mod stage_events;
mod stage_rules;
mod stages;
mod staging;
mod trains;
mod versions;
mod webhooks;

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::{from_fn, from_fn_with_state},
    routing::get,
};
use tower_http::{
    catch_panic::CatchPanicLayer, limit::RequestBodyLimitLayer, timeout::TimeoutLayer,
};
use tracersaurus_application::ports::Readiness;

pub use api_keys::routes as api_key_routes;
pub use auth::{
    Authentication, McpOptions, Operation, Secured, builtin_operations, v1, v1_with_mcp,
    v1_with_mcp_options,
};
pub use dependencies::routes as dependency_routes;
pub use dependency_graph::routes as dependency_graph_routes;
pub use dependents::routes as dependents_routes;
pub use docs::routes as docs_routes;
pub use history::routes as history_routes;
pub use json::ValidJson;
pub use mcp::contract as mcp_contract;
pub use metrics::{McpCall, Metrics, metrics_router};
pub use package_tags::routes as package_tag_routes;
pub use packages::routes as package_routes;
pub use pagination::{Cursor, MAX_CURSOR_LEN, Page};
pub use problem::{ApiError, FieldError};
pub use projects::routes as project_routes;
pub use query::{ListQuery, QuerySpec, Sort};
pub use release_overview::routes as release_overview_routes;
pub use releases::routes as release_routes;
pub use sboms::routes as sbom_routes;
pub use schedule::routes as schedule_routes;
pub use services::routes as service_routes;
pub use sprints::routes as sprint_routes;
pub use stack::{Identity, TraceId};
pub use stage_events::routes as stage_event_routes;
pub use stage_rules::routes as stage_rule_routes;
pub use stages::routes as stage_routes;
pub use staging::routes as staging_routes;
pub use trains::{TrainApi, routes as train_routes};
pub use versions::routes as version_routes;
pub use webhooks::routes as webhook_routes;

use stack::{ConcurrencyLimit, RateLimiter};

/// Limits applied to every request, set in one place.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum request body size in bytes.
    pub max_body_bytes: usize,
    /// Maximum body size of an SBOM upload (`POST /service-versions/{id}/sboms`).
    pub max_upload_bytes: usize,
    /// Maximum time to produce a response.
    pub request_timeout: Duration,
    /// Requests handled at once; more get a 503.
    pub max_concurrent_requests: usize,
    /// Requests per minute from one source address; more get a 429.
    pub rate_limit_per_minute: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body_bytes: 1024 * 1024,
            max_upload_bytes: 10 * 1024 * 1024,
            request_timeout: Duration::from_secs(30),
            max_concurrent_requests: 512,
            rate_limit_per_minute: 600,
        }
    }
}

/// The router with the probes and no API routes.
pub fn router(limits: Limits, readiness: Arc<dyn Readiness>) -> Router {
    router_with(limits, readiness, Router::new())
}

/// The router with the shared stack around `routes`. The concurrency and rate
/// limits apply to `routes` only; the probes are exempt.
pub fn router_with(limits: Limits, readiness: Arc<dyn Readiness>, routes: Router) -> Router {
    router_observed(limits, readiness, routes, Arc::new(Metrics::new()))
}

/// Like [`router_with`], recording request metrics into `metrics` and writing
/// one log line per request.
pub fn router_observed(
    limits: Limits,
    readiness: Arc<dyn Readiness>,
    routes: Router,
    metrics: Arc<Metrics>,
) -> Router {
    build(limits, readiness, routes, metrics, false)
}

/// Like [`router_observed`] for `--dev-mode`: every response carries
/// `X-Tracersaurus-Dev-Mode: true`, and requests for a `Host` or from an
/// `Origin` that is not loopback get 403. Nothing else here changes; who the
/// caller is stays the job of the authentication layer.
pub fn router_dev_mode(
    limits: Limits,
    readiness: Arc<dyn Readiness>,
    routes: Router,
    metrics: Arc<Metrics>,
) -> Router {
    build(limits, readiness, routes, metrics, true)
}

fn build(
    limits: Limits,
    readiness: Arc<dyn Readiness>,
    routes: Router,
    metrics: Arc<Metrics>,
    dev_mode: bool,
) -> Router {
    let limited = routes
        .layer(from_fn_with_state(
            Arc::new(RateLimiter::new(limits.rate_limit_per_minute)),
            stack::limit_rate,
        ))
        .layer(from_fn_with_state(
            ConcurrencyLimit::new(limits.max_concurrent_requests),
            stack::limit_concurrency,
        ));
    let router = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .with_state(readiness)
        .merge(limited)
        .fallback(|| async { ApiError::not_found() })
        .method_not_allowed_fallback(|| async { ApiError::method_not_allowed() })
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            limits.request_timeout,
        ))
        // The outer layer refuses anything above the largest limit, by
        // `Content-Length` and while reading; the inner one holds every other
        // operation to the normal limit.
        .layer(from_fn_with_state(limits.max_body_bytes, stack::limit_body))
        .layer(RequestBodyLimitLayer::new(
            limits.max_body_bytes.max(limits.max_upload_bytes),
        ))
        .layer(CatchPanicLayer::custom(stack::panic_response))
        .layer(from_fn_with_state(metrics, stack::observe));
    // Inside `finalize`, so a refusal is rendered as a normal problem body,
    // and outside everything else, so every response is marked.
    let router = if dev_mode {
        router.layer(from_fn(dev::guard))
    } else {
        router
    };
    router.layer(from_fn(stack::finalize))
}

/// Liveness: the process is running and serving requests.
async fn healthz() -> StatusCode {
    StatusCode::OK
}

/// Readiness: 200 when the database is reachable and migrations are applied,
/// 503 otherwise. The body says nothing about why, so it leaks nothing.
async fn readyz(State(readiness): State<Arc<dyn Readiness>>) -> StatusCode {
    if readiness.is_ready().await {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

#[cfg(test)]
mod tests {
    use std::{future::Future, pin::Pin, sync::Arc};

    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    use tracersaurus_application::ports::Readiness;

    use super::{Limits, router};

    struct Stub(bool);

    impl Readiness for Stub {
        fn is_ready(&self) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
            Box::pin(async move { self.0 })
        }
    }

    fn app(ready: bool) -> axum::Router {
        router(Limits::default(), Arc::new(Stub(ready)))
    }

    async fn status(app: axum::Router, path: &str) -> StatusCode {
        app.oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn readyz_is_ok_when_ready() {
        assert_eq!(status(app(true), "/readyz").await, StatusCode::OK);
    }

    #[tokio::test]
    async fn readyz_is_unavailable_when_not_ready() {
        assert_eq!(
            status(app(false), "/readyz").await,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn healthz_stays_ok_when_not_ready() {
        assert_eq!(status(app(false), "/healthz").await, StatusCode::OK);
    }

    #[tokio::test]
    async fn healthz_returns_ok() {
        let response = app(true)
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn unknown_route_returns_not_found() {
        let response = app(true)
            .oneshot(Request::get("/nope").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn oversized_body_is_rejected() {
        let limits = Limits {
            max_body_bytes: 4,
            ..Limits::default()
        };
        let response = router(limits, Arc::new(Stub(true)))
            .oneshot(
                Request::post("/healthz")
                    .header("content-length", "10")
                    .body(Body::from("0123456789"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}
