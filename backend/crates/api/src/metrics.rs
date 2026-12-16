//! RED metrics (rate, errors, duration) in Prometheus text format, labelled by
//! route template, plus gauges such as pool saturation.
//!
//! Labels come from the router's templates (`/things/{id}`), never from the
//! raw path, and the method is one of a fixed set, so a client cannot create
//! labels. The text is served by [`metrics_router`] on a separate, non-public
//! listener.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use axum::{
    Router,
    extract::State,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};

/// Upper bounds of the duration buckets, in seconds.
const BUCKETS: [f64; 11] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// Most distinct routes tracked. Routes are templates, so this is a backstop.
const MAX_ROUTES: usize = 1_000;

const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[derive(Default)]
struct Histogram {
    /// Observations per bucket (not cumulative); the last slot is `+Inf`.
    buckets: [u64; BUCKETS.len() + 1],
    count: u64,
    sum: f64,
}

#[derive(Default)]
struct Recorded {
    requests: BTreeMap<(String, String, u16), u64>,
    durations: BTreeMap<(String, String), Histogram>,
    tools: BTreeMap<(&'static str, &'static str), u64>,
}

/// Which tool a request to `/mcp` called and how it ended. The MCP handler puts
/// it in the response extensions; [`crate::stack::observe`] counts it. Both
/// values come from fixed tables, never from the request.
#[derive(Debug, Clone, Copy)]
pub struct McpCall {
    pub tool: &'static str,
    pub outcome: &'static str,
}

struct Gauge {
    name: String,
    help: String,
    read: Box<dyn Fn() -> f64 + Send + Sync>,
}

/// The metrics registry. Cheap to share behind an `Arc`.
#[derive(Default)]
pub struct Metrics {
    state: Mutex<Recorded>,
    gauges: Mutex<Vec<Gauge>>,
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

impl Metrics {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one finished request.
    pub fn record(&self, method: &str, route: &str, status: u16, elapsed: Duration) {
        let method = if METHODS.contains(&method) {
            method
        } else {
            "OTHER"
        };
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let known = state
            .durations
            .keys()
            .any(|(_, existing)| existing == route);
        let route = if known || state.durations.len() < MAX_ROUTES {
            route
        } else {
            "other"
        };
        *state
            .requests
            .entry((method.to_owned(), route.to_owned(), status))
            .or_insert(0) += 1;
        let seconds = elapsed.as_secs_f64();
        let histogram = state
            .durations
            .entry((method.to_owned(), route.to_owned()))
            .or_default();
        let slot = BUCKETS
            .iter()
            .position(|bound| seconds <= *bound)
            .unwrap_or(BUCKETS.len());
        if let Some(count) = histogram.buckets.get_mut(slot) {
            *count += 1;
        }
        histogram.count += 1;
        histogram.sum += seconds;
    }

    /// Counts one MCP tool call.
    pub fn record_tool(&self, call: McpCall) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        *state.tools.entry((call.tool, call.outcome)).or_insert(0) += 1;
    }

    /// Adds a gauge that is read on every scrape.
    pub fn add_gauge(
        &self,
        name: &str,
        help: &str,
        read: impl Fn() -> f64 + Send + Sync + 'static,
    ) {
        self.gauges
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Gauge {
                name: name.to_owned(),
                help: help.to_owned(),
                read: Box::new(read),
            });
    }

    /// The Prometheus text exposition.
    pub fn render(&self) -> String {
        let mut out = String::new();
        {
            let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            out.push_str("# HELP http_requests_total Requests handled.\n");
            out.push_str("# TYPE http_requests_total counter\n");
            for ((method, route, status), count) in &state.requests {
                let route = escape(route);
                let _ = writeln!(
                    out,
                    "http_requests_total{{method=\"{method}\",route=\"{route}\",status=\"{status}\"}} {count}"
                );
            }
            out.push_str("# HELP mcp_tool_calls_total MCP tool calls by tool and outcome.\n");
            out.push_str("# TYPE mcp_tool_calls_total counter\n");
            for ((tool, outcome), count) in &state.tools {
                let _ = writeln!(
                    out,
                    "mcp_tool_calls_total{{tool=\"{tool}\",outcome=\"{outcome}\"}} {count}"
                );
            }
            out.push_str("# HELP http_request_duration_seconds Time to answer a request.\n");
            out.push_str("# TYPE http_request_duration_seconds histogram\n");
            for ((method, route), histogram) in &state.durations {
                let route = escape(route);
                let labels = format!("method=\"{method}\",route=\"{route}\"");
                let mut cumulative = 0;
                for (index, bound) in BUCKETS.iter().enumerate() {
                    cumulative += histogram.buckets.get(index).copied().unwrap_or(0);
                    let _ = writeln!(
                        out,
                        "http_request_duration_seconds_bucket{{{labels},le=\"{bound}\"}} {cumulative}"
                    );
                }
                let _ = writeln!(
                    out,
                    "http_request_duration_seconds_bucket{{{labels},le=\"+Inf\"}} {}",
                    histogram.count
                );
                let _ = writeln!(
                    out,
                    "http_request_duration_seconds_sum{{{labels}}} {}",
                    histogram.sum
                );
                let _ = writeln!(
                    out,
                    "http_request_duration_seconds_count{{{labels}}} {}",
                    histogram.count
                );
            }
        }
        for gauge in self
            .gauges
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            let _ = writeln!(out, "# HELP {} {}", gauge.name, gauge.help);
            let _ = writeln!(out, "# TYPE {} gauge", gauge.name);
            let _ = writeln!(out, "{} {}", gauge.name, (gauge.read)());
        }
        out
    }
}

async fn scrape(State(metrics): State<Arc<Metrics>>) -> Response {
    let mut response = metrics.render().into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    response
}

/// `GET /metrics`. Serve it on its own listener, never on the public one.
pub fn metrics_router(metrics: Arc<Metrics>) -> Router {
    Router::new()
        .route("/metrics", get(scrape))
        .with_state(metrics)
}
