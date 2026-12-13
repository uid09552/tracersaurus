//! REST adapter. Translates HTTP into application calls.
//!
//! Handlers stay thin. There are no use cases yet, so the only routes are
//! the probes: `/healthz` (liveness) and `/readyz` (readiness).

use std::{sync::Arc, time::Duration};

use axum::{Router, extract::State, http::StatusCode, routing::get};
use tower_http::{limit::RequestBodyLimitLayer, timeout::TimeoutLayer, trace::TraceLayer};
use tracersaurus_application::ports::Readiness;

/// Limits applied to every request, set in one place.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum request body size in bytes.
    pub max_body_bytes: usize,
    /// Maximum time to produce a response.
    pub request_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body_bytes: 1024 * 1024,
            request_timeout: Duration::from_secs(30),
        }
    }
}

/// Builds the HTTP router with the shared middleware stack.
pub fn router(limits: Limits, readiness: Arc<dyn Readiness>) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .with_state(readiness)
        .layer(TraceLayer::new_for_http())
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            limits.request_timeout,
        ))
        .layer(RequestBodyLimitLayer::new(limits.max_body_bytes))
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
