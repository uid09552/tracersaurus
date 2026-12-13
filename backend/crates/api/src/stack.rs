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
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tokio::sync::Semaphore;

use crate::problem::ApiError;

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

    let mut response = next.run(request).await;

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
    if let Some(problem) = problem {
        let mut rendered = problem.render(&trace_id);
        // Keep headers set by inner layers (`Allow`, `Retry-After`, ...).
        for (name, value) in response.headers() {
            if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
                rendered.headers_mut().append(name.clone(), value.clone());
            }
        }
        response = rendered;
    }
    if let Ok(value) = HeaderValue::from_str(&trace_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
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

/// A token bucket per source address: `per_minute` tokens, refilled evenly.
pub struct RateLimiter {
    per_minute: f64,
    buckets: Mutex<HashMap<IpAddr, (f64, Instant)>>,
}

/// Idle buckets are dropped once the table grows past this.
const MAX_TRACKED_SOURCES: usize = 10_000;

impl RateLimiter {
    pub fn new(per_minute: u32) -> Self {
        Self {
            per_minute: f64::from(per_minute.max(1)),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// `Ok` when the request may proceed, else the seconds to wait.
    pub fn check(&self, source: IpAddr, now: Instant) -> Result<(), u64> {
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
    State(limiter): State<Arc<RateLimiter>>,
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
