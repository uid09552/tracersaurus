//! The middleware every request passes through: trace id and problem
//! rendering (outermost), panic catching, then, for API routes only, the
//! concurrency and rate limits. Probes skip the limits so a busy service is
//! still probed, never throttled into a restart loop.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use axum::{
    extract::{ConnectInfo, MatchedPath, Request, State},
    http::{HeaderValue, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tokio::sync::Semaphore;

use crate::{metrics::Metrics, problem::ApiError};

/// Identifies one request in responses, problems and (later) logs.
#[derive(Debug, Clone)]
pub struct TraceId(pub String);

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 32 hex characters, unique per process and unpredictable enough to not be
/// guessed. It is an identifier, not a secret.
fn new_trace_id() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let state = RandomState::new();
    let mut high = state.build_hasher();
    high.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let mut low = state.build_hasher();
    low.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    format!("{:016x}{:016x}", high.finish(), low.finish())
}

/// A caller's `X-Request-Id` is reused only if it is short and plain.
fn accept_request_id(value: &HeaderValue) -> Option<String> {
    let text = value.to_str().ok()?;
    let plain = !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    plain.then(|| text.to_owned())
}

/// Outermost: assigns the trace id, turns every error response into a problem
/// that carries it, and echoes it as `X-Request-Id`.
pub async fn finalize(mut request: Request, next: Next) -> Response {
    let trace_id = request
        .headers()
        .get("x-request-id")
        .and_then(accept_request_id)
        .unwrap_or_else(new_trace_id);
    request.extensions_mut().insert(TraceId(trace_id.clone()));

    let mut response = rendered(next.run(request).await, &trace_id);
    if let Ok(value) = HeaderValue::from_str(&trace_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}

/// `response` with its error written out as a problem, if it has one. Errors
/// leave the handlers without a body until the trace id is known.
pub(crate) fn rendered(response: Response, trace_id: &str) -> Response {
    let problem = match response.extensions().get::<ApiError>() {
        Some(error) => Some(error.clone()),
        None => {
            let status = response.status();
            let is_problem = response
                .headers()
                .get(header::CONTENT_TYPE)
                .is_some_and(|value| value == "application/problem+json");
            (status.is_client_error() || status.is_server_error()) && !is_problem
        }
        .then(|| ApiError::from_status(response.status())),
    };
    let Some(problem) = problem else {
        return response;
    };
    let mut rendered = problem.render(trace_id);
    // Keep headers set by inner layers (`Allow`, `Retry-After`, ...).
    for (name, value) in response.headers() {
        if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
            rendered.headers_mut().append(name.clone(), value.clone());
        }
    }
    rendered
}

/// Turns a panic in a handler into a generic 500; the message is dropped.
pub fn panic_response(_panic: Box<dyn std::any::Any + Send + 'static>) -> Response {
    // The panic message may carry request data, so it never reaches the client;
    // the panic hook has already printed it for operators.
    ApiError::internal().into_response()
}

/// Sheds load when too many requests are in flight.
#[derive(Clone)]
pub struct ConcurrencyLimit(Arc<Semaphore>);

impl ConcurrencyLimit {
    pub fn new(max: usize) -> Self {
        Self(Arc::new(Semaphore::new(max)))
    }
}

pub async fn limit_concurrency(
    State(limit): State<ConcurrencyLimit>,
    request: Request,
    next: Next,
) -> Response {
    match limit.0.clone().try_acquire_owned() {
        Ok(_permit) => next.run(request).await,
        Err(_) => ApiError::overloaded().into_response(),
    }
}

/// Whether the request is an SBOM upload, the one operation with a larger
/// body limit.
fn is_upload(request: &Request) -> bool {
    let path = request.uri().path().trim_end_matches('/');
    let mut segments = path.rsplit('/');
    request.method() == axum::http::Method::POST
        && segments.next() == Some("sboms")
        && segments.next().is_some()
        && segments.next() == Some("service-versions")
}

/// Holds every request except an SBOM upload to `limit` bytes. An upload's
/// body is left unread here: its handler reads it after authentication, within
/// its own limit.
pub async fn limit_body(State(limit): State<usize>, request: Request, next: Next) -> Response {
    if is_upload(&request) {
        return next.run(request).await;
    }
    let declared = request
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok());
    if declared.is_some_and(|length| length > limit) {
        return ApiError::payload_too_large().into_response();
    }
    let (parts, body) = request.into_parts();
    match axum::body::to_bytes(body, limit).await {
        Ok(bytes) => {
            next.run(Request::from_parts(parts, axum::body::Body::from(bytes)))
                .await
        }
        Err(_) => ApiError::payload_too_large().into_response(),
    }
}

/// A token bucket per source address: `per_minute` tokens, refilled evenly.
pub struct RateLimiter<K = IpAddr> {
    per_minute: f64,
    buckets: Mutex<HashMap<K, (f64, Instant)>>,
}

/// Idle buckets are dropped once the table grows past this.
const MAX_TRACKED_SOURCES: usize = 10_000;

impl<K: std::hash::Hash + Eq> RateLimiter<K> {
    pub fn new(per_minute: u32) -> Self {
        Self {
            per_minute: f64::from(per_minute.max(1)),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// `Ok` when the request may proceed, else the seconds to wait.
    pub fn check(&self, source: K, now: Instant) -> Result<(), u64> {
        let per_second = self.per_minute / 60.0;
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        if buckets.len() > MAX_TRACKED_SOURCES {
            buckets.retain(|_, (tokens, at)| {
                *tokens + now.duration_since(*at).as_secs_f64() * per_second < self.per_minute
            });
        }
        let (tokens, at) = buckets.entry(source).or_insert((self.per_minute, now));
        let refilled = *tokens + now.duration_since(*at).as_secs_f64() * per_second;
        *tokens = refilled.min(self.per_minute);
        *at = now;
        if *tokens >= 1.0 {
            *tokens -= 1.0;
            Ok(())
        } else {
            Err(((1.0 - *tokens) / per_second).ceil().max(1.0) as u64)
        }
    }
}

/// The source is the TCP peer. `X-Forwarded-For` is never trusted here: any
/// client could set it. Behind a gateway every request shares the gateway's
/// address, so the gateway should rate limit per client too; per-principal
/// limits arrive with authentication (T1.5).
pub async fn limit_rate(
    State(limiter): State<Arc<RateLimiter<IpAddr>>>,
    request: Request,
    next: Next,
) -> Response {
    let source = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |info| info.0.ip());
    match limiter.check(source, Instant::now()) {
        Ok(()) => next.run(request).await,
        Err(retry_after) => ApiError::too_many_requests(retry_after).into_response(),
    }
}

/// Who made the request, once authentication has run. The authentication layer
/// (T1.5) puts it in the response extensions, so the request log can name the
/// tenant and user without the logger knowing about tokens.
#[derive(Debug, Clone)]
pub struct Identity {
    pub tenant_id: String,
    pub user: String,
}

/// One log line and the RED metrics per request. Only whitelisted fields are
/// logged: ids, method, route template, status and time. Never headers, query
/// strings, raw paths or bodies, so tokens and API keys cannot leak here.
pub async fn observe(
    State(metrics): State<Arc<Metrics>>,
    request: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    let method = request.method().as_str().to_owned();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unmatched".to_owned(), |path| path.as_str().to_owned());
    let trace_id = request
        .extensions()
        .get::<TraceId>()
        .map(|id| id.0.clone())
        .unwrap_or_default();

    let response = next.run(request).await;

    let elapsed = started.elapsed();
    let status = response.status().as_u16();
    metrics.record(&method, &route, status, elapsed);
    if let Some(call) = response.extensions().get::<crate::metrics::McpCall>() {
        metrics.record_tool(*call);
    }
    let identity = response.extensions().get::<Identity>();
    let tenant_id = identity.map(|identity| identity.tenant_id.as_str());
    let user = identity.map(|identity| identity.user.as_str());
    let duration_ms = elapsed.as_secs_f64() * 1000.0;
    if status >= 500 {
        tracing::error!(
            %trace_id, %method, %route, status, duration_ms, tenant_id, user, "request"
        );
    } else {
        tracing::info!(
            %trace_id, %method, %route, status, duration_ms, tenant_id, user, "request"
        );
    }
    response
}

/// Counts the writes (every method but GET, HEAD and OPTIONS) of the caller's
/// tenant, one bucket per tenant (task T1.15). It sits inside the
/// authentication layer, so the caller is known; a tenant that writes too
/// fast gets 429 with `Retry-After` and does not slow another tenant.
pub async fn limit_writes(
    State(limiter): State<Arc<RateLimiter<String>>>,
    request: Request,
    next: Next,
) -> Response {
    use axum::http::Method;
    let write = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    let tenant = request
        .extensions()
        .get::<tracersaurus_application::auth::AuthContext>()
        .map(|context| context.tenant_id.to_string());
    if let (true, Some(tenant)) = (write, tenant)
        && let Err(retry_after) = limiter.check(tenant, Instant::now())
    {
        return ApiError::write_rate_limited(retry_after).into_response();
    }
    next.run(request).await
}

/// Counts the calls to `/mcp` of one caller: the API key when one was used,
/// else the user (task T8b.6). It sits inside the authentication layer; a
/// runaway agent gets 429 with `Retry-After` and does not slow other callers.
pub async fn limit_mcp_calls(
    State(limiter): State<Arc<RateLimiter<String>>>,
    request: Request,
    next: Next,
) -> Response {
    let caller = request
        .extensions()
        .get::<tracersaurus_application::auth::AuthContext>()
        .map(|context| {
            context.api_key_id.as_ref().map_or_else(
                || format!("user:{}:{}", context.tenant_id, context.user_id),
                |key| format!("key:{key}"),
            )
        });
    if let Some(caller) = caller
        && let Err(retry_after) = limiter.check(caller, Instant::now())
    {
        return ApiError::mcp_rate_limited(retry_after).into_response();
    }
    next.run(request).await
}

#[cfg(test)]
mod write_limit_tests {
    use std::time::{Duration, Instant};

    use super::RateLimiter;

    #[test]
    fn each_tenant_has_its_own_bucket() {
        let limiter = RateLimiter::<String>::new(60);
        let now = Instant::now();
        for _ in 0..60 {
            assert!(limiter.check("acme".to_owned(), now).is_ok());
        }
        assert!(limiter.check("acme".to_owned(), now).is_err());
        assert!(limiter.check("globex".to_owned(), now).is_ok());
        assert!(
            limiter
                .check("acme".to_owned(), now + Duration::from_secs(2))
                .is_ok(),
            "the bucket refills"
        );
    }
}
