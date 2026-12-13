//! Logs and metrics of the shared HTTP layer (task T1.9): one structured log
//! line per request that never carries secrets, and RED metrics labelled by
//! route template, never by raw path.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::Path,
    http::{Request, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use http_body_util::BodyExt;
use tower::ServiceExt;
use tracersaurus_api::{ApiError, Identity, Limits, Metrics, metrics_router, router_observed};
use tracersaurus_application::ports::Readiness;
use tracing_subscriber::fmt::MakeWriter;

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

/// Collects what the subscriber writes, so tests can read the log lines.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn text(&self) -> String {
        let bytes = self.0.lock().map(|b| b.clone()).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

struct Writer(Captured);

impl io::Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Ok(mut bytes) = (self.0).0.lock() {
            bytes.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Writer;

    fn make_writer(&'a self) -> Writer {
        Writer(self.clone())
    }
}

async fn thing(Path(id): Path<String>) -> impl IntoResponse {
    let mut response = format!("thing {id}").into_response();
    if id.starts_with("tenanted") {
        response.extensions_mut().insert(Identity {
            tenant_id: "tenant-a".to_owned(),
            user: "alice".to_owned(),
        });
    }
    response
}

async fn fail() -> ApiError {
    ApiError::internal()
}

fn app(metrics: Arc<Metrics>) -> Router {
    let routes = Router::new()
        .route("/things/{id}", get(thing))
        .route("/fail", get(fail));
    router_observed(
        Limits {
            rate_limit_per_minute: 100_000,
            ..Limits::default()
        },
        Arc::new(Ready),
        routes,
        metrics,
    )
}

async fn call(app: &Router, request: Request<Body>) -> (StatusCode, String) {
    let response = match app.clone().oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    };
    let status = response.status();
    let header = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let _ = response.into_body().collect().await;
    (status, header)
}

fn get_request(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap_or_default()
}

/// One global subscriber for the whole test binary: scoped subscribers race
/// with `tracing`'s process-wide callsite cache when tests run in parallel.
/// Tests tell their lines apart by the request ids they send.
fn captured() -> &'static Captured {
    static CAPTURED: OnceLock<Captured> = OnceLock::new();
    CAPTURED.get_or_init(|| {
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(captured.clone())
            .finish();
        // Fails only if another subscriber is already set; then lines are not captured
        // and the tests that read them fail loudly.
        let _ = tracing::subscriber::set_global_default(subscriber);
        captured
    })
}

/// The captured log lines that mention `marker`.
fn lines_with(marker: &str) -> Vec<String> {
    captured()
        .text()
        .lines()
        .filter(|line| line.contains(marker))
        .map(str::to_owned)
        .collect()
}

/// A request that carries a caller-chosen request id, so its log line can be found.
fn with_id(path: &str, id: &str) -> Request<Body> {
    Request::get(path)
        .header("x-request-id", id)
        .body(Body::empty())
        .unwrap_or_default()
}

#[tokio::test]
async fn a_request_log_has_the_ids_and_the_route_template() {
    captured();
    let app = app(Arc::new(Metrics::new()));

    let (_, trace_id) = call(&app, with_id("/things/abc-12345", "log-fields-1")).await;

    let log = lines_with("log-fields-1").join("\n");
    assert_eq!(trace_id, "log-fields-1");
    assert!(log.contains("\"trace_id\":\"log-fields-1\""), "{log}");
    assert!(log.contains("\"route\":\"/things/{id}\""), "{log}");
    assert!(log.contains("\"status\":200"), "{log}");
    assert!(log.contains("\"method\":\"GET\""), "{log}");
    assert!(log.contains("duration_ms"), "{log}");
    assert!(
        !log.contains("abc-12345"),
        "the raw path must not be logged: {log}"
    );
}

#[tokio::test]
async fn the_tenant_and_user_are_logged_when_the_request_was_authenticated() {
    captured();
    let app = app(Arc::new(Metrics::new()));

    call(&app, with_id("/things/tenanted-1", "tenant-log-1")).await;

    let log = lines_with("tenant-log-1").join("\n");
    assert!(log.contains("\"tenant_id\":\"tenant-a\""), "{log}");
    assert!(log.contains("\"user\":\"alice\""), "{log}");
}

#[tokio::test]
async fn tokens_and_api_keys_never_reach_the_logs() {
    captured();
    let app = app(Arc::new(Metrics::new()));
    let request = Request::get("/things/abc?token=query-secret&cursor=cursor-secret")
        .header("x-request-id", "redact-1")
        .header(header::AUTHORIZATION, "Bearer eyJ.token-secret.sig")
        .header("x-api-key", "trsk_abc_apikey-secret")
        .header(header::COOKIE, "session=cookie-secret")
        .body(Body::empty())
        .unwrap_or_default();

    call(&app, request).await;
    call(&app, with_id("/fail", "redact-2")).await;
    call(&app, with_id("/nope", "redact-3")).await;

    let log = lines_with("redact-").join("\n");
    assert_eq!(
        log.lines().count(),
        3,
        "every request is logged once: {log}"
    );
    for secret in [
        "token-secret",
        "apikey-secret",
        "trsk_",
        "query-secret",
        "cursor-secret",
        "cookie-secret",
        "Bearer",
        "authorization",
    ] {
        assert!(
            !log.to_lowercase().contains(&secret.to_lowercase()),
            "{secret} leaked: {log}"
        );
    }
}

#[tokio::test]
async fn server_errors_are_logged_at_error_level_and_client_errors_at_info() {
    captured();
    let app = app(Arc::new(Metrics::new()));

    call(&app, with_id("/fail", "level-500")).await;
    call(&app, with_id("/nope", "level-404")).await;

    let server_error = lines_with("level-500");
    let client_error = lines_with("level-404");
    assert_eq!(server_error.len(), 1, "{server_error:?}");
    assert!(
        server_error[0].contains("\"level\":\"ERROR\""),
        "{}",
        server_error[0]
    );
    assert_eq!(client_error.len(), 1, "{client_error:?}");
    assert!(
        client_error[0].contains("\"level\":\"INFO\""),
        "{}",
        client_error[0]
    );
}

#[tokio::test]
async fn metrics_are_labelled_by_route_template_never_by_raw_path() {
    let metrics = Arc::new(Metrics::new());
    let app = app(metrics.clone());

    call(&app, get_request("/things/a1")).await;
    call(&app, get_request("/things/b2")).await;
    call(&app, get_request("/fail")).await;
    call(&app, get_request("/nope/attacker-chosen")).await;
    call(&app, get_request("/healthz")).await;

    let text = metrics.render();
    assert!(
        text.contains(r#"http_requests_total{method="GET",route="/things/{id}",status="200"} 2"#),
        "{text}"
    );
    assert!(
        text.contains(r#"http_requests_total{method="GET",route="/fail",status="500"} 1"#),
        "{text}"
    );
    assert!(
        text.contains(r#"http_requests_total{method="GET",route="unmatched",status="404"} 1"#),
        "{text}"
    );
    assert!(text.contains(r#"route="/healthz""#), "{text}");
    for raw in ["a1", "b2", "attacker-chosen", "/nope"] {
        assert!(!text.contains(raw), "{raw} became a label: {text}");
    }
}

#[tokio::test]
async fn durations_are_a_histogram_per_route() {
    let metrics = Arc::new(Metrics::new());
    let app = app(metrics.clone());
    call(&app, get_request("/things/x")).await;

    let text = metrics.render();
    assert!(
        text.contains("# TYPE http_request_duration_seconds histogram"),
        "{text}"
    );
    assert!(
        text.contains(
            r#"http_request_duration_seconds_bucket{method="GET",route="/things/{id}",le="+Inf"} 1"#
        ),
        "{text}"
    );
    assert!(
        text.contains(
            r#"http_request_duration_seconds_count{method="GET",route="/things/{id}"} 1"#
        ),
        "{text}"
    );
    assert!(
        text.contains("http_request_duration_seconds_sum{"),
        "{text}"
    );
}

#[tokio::test]
async fn an_unknown_http_method_cannot_create_labels() {
    let metrics = Arc::new(Metrics::new());
    let app = app(metrics.clone());
    for method in ["BREW", "PROPFIND", "X-ATTACK-1"] {
        let request = Request::builder()
            .method(method)
            .uri("/things/x")
            .body(Body::empty())
            .unwrap_or_default();
        call(&app, request).await;
    }
    let text = metrics.render();
    assert!(text.contains(r#"method="OTHER""#), "{text}");
    assert!(
        !text.contains("BREW") && !text.contains("PROPFIND"),
        "{text}"
    );
}

#[tokio::test]
async fn gauges_such_as_pool_saturation_are_exported() {
    let metrics = Arc::new(Metrics::new());
    metrics.add_gauge("db_pool_connections", "Open database connections.", || 3.0);
    let text = metrics.render();
    assert!(text.contains("# TYPE db_pool_connections gauge"), "{text}");
    assert!(text.contains("db_pool_connections 3"), "{text}");
}

#[tokio::test]
async fn the_metrics_endpoint_is_on_its_own_router_not_on_the_public_one() {
    let metrics = Arc::new(Metrics::new());
    let public = app(metrics.clone());
    let (status, _) = call(&public, get_request("/metrics")).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "the public router must not serve /metrics"
    );

    call(&public, get_request("/things/x")).await;
    let internal = metrics_router(metrics);
    let response = match internal.oneshot(get_request("/metrics")).await {
        Ok(response) => response,
        Err(never) => match never {},
    };
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    assert!(content_type.starts_with("text/plain"), "{content_type}");
    let body = response
        .into_body()
        .collect()
        .await
        .map(|c| c.to_bytes())
        .unwrap_or_default();
    assert!(String::from_utf8_lossy(&body).contains("http_requests_total"));
}

#[tokio::test]
async fn timing_is_measured_for_slow_handlers() {
    let metrics = Arc::new(Metrics::new());
    metrics.record("GET", "/slow", 200, Duration::from_millis(300));
    let text = metrics.render();
    assert!(
        text.contains(
            r#"http_request_duration_seconds_bucket{method="GET",route="/slow",le="0.25"} 0"#
        ),
        "{text}"
    );
    assert!(
        text.contains(
            r#"http_request_duration_seconds_bucket{method="GET",route="/slow",le="0.5"} 1"#
        ),
        "{text}"
    );
}
