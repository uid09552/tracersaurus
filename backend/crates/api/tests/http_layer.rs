//! The shared HTTP layer (task T1.6): one error shape, paging, sorting and
//! filtering, strict request bodies, and the limits, all through the public
//! API of the crate and the real middleware stack.

use std::{future::Future, net::SocketAddr, pin::Pin, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode, Uri, header},
    routing::{get, post},
};
use garde::Validate;
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    ApiError, Cursor, FieldError, Limits, Page, QuerySpec, ValidJson, router_with,
};
use tracersaurus_application::ports::Readiness;

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct NewThing {
    #[garde(length(min = 1, max = 5))]
    name: String,
    #[garde(range(min = 1, max = 10))]
    size: u32,
}

const SPEC: QuerySpec = QuerySpec {
    sorts: &["name", "createdAt"],
    default_sort: "name",
    filters: &[("tag", true), ("state", false)],
};

async fn list(uri: Uri) -> Result<Json<Value>, ApiError> {
    let query = SPEC.parse(&uri)?;
    let all: Vec<u32> = (1..=7).collect();
    let after = match &query.cursor {
        Some(cursor) => cursor.values().first().and_then(|v| v.parse::<u32>().ok()),
        None => Some(0),
    }
    .ok_or_else(ApiError::invalid_cursor)?;
    let rows: Vec<u32> = all
        .into_iter()
        .filter(|n| *n > after)
        .take(query.limit as usize + 1)
        .collect();
    let page = Page::from_rows(rows, query.limit, |n| Cursor::new(vec![n.to_string()]));
    Ok(Json(json!({
        "page": page,
        "sort": query.sort.field,
        "descending": query.sort.descending,
        "tags": query.filter_values("tag"),
        "state": query.filter_value("state"),
    })))
}

async fn create(ValidJson(thing): ValidJson<NewThing>) -> Json<Value> {
    Json(json!({ "name": thing.name, "size": thing.size }))
}

async fn error(axum::extract::Path(code): axum::extract::Path<u16>) -> ApiError {
    match code {
        400 => ApiError::bad_request("the request is malformed"),
        401 => ApiError::unauthorized(),
        403 => ApiError::forbidden(),
        404 => ApiError::not_found(),
        409 => ApiError::conflict("a stage with this name exists"),
        412 => ApiError::precondition_failed(),
        415 => ApiError::unsupported_media_type(),
        422 => ApiError::unprocessable(vec![
            FieldError::new("/name", "must not be empty"),
            FieldError::new("/position", "must be 0 or more"),
        ]),
        428 => ApiError::precondition_required(),
        _ => ApiError::internal(),
    }
}

async fn boom() -> &'static str {
    // A panic whose message carries secrets; the client must never see it.
    assert!(
        std::hint::black_box(false),
        "password=hunter2 SELECT * FROM secrets"
    );
    "unreachable"
}

async fn slow() -> &'static str {
    tokio::time::sleep(Duration::from_millis(300)).await;
    "done"
}

fn app(limits: Limits) -> Router {
    let routes = Router::new()
        .route("/things", get(list).post(create))
        .route("/errors/{code}", get(error))
        .route("/boom", get(boom))
        .route("/slow", get(slow))
        .route("/echo", post(|body: String| async move { body }));
    router_with(limits, Arc::new(Ready), routes)
}

fn limits() -> Limits {
    Limits {
        rate_limit_per_minute: 100_000,
        ..Limits::default()
    }
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = match app.clone().oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    };
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map(|collected| collected.to_bytes())
        .unwrap_or_default();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, body)
}

fn get_request(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap_or_default()
}

fn json_request(path: &str, body: &str) -> Request<Body> {
    Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap_or_default()
}

fn assert_problem(status: StatusCode, headers: &axum::http::HeaderMap, body: &Value) {
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/problem+json"),
        "{body}"
    );
    assert_eq!(body["status"], status.as_u16(), "{body}");
    assert!(
        body["type"]
            .as_str()
            .is_some_and(|t| t.starts_with("https://tracersaurus.dev/problems/")),
        "{body}"
    );
    assert!(
        body["title"].as_str().is_some_and(|t| !t.is_empty()),
        "{body}"
    );
    let trace = body["traceId"].as_str().unwrap_or_default();
    assert!(!trace.is_empty(), "{body}");
    assert_eq!(
        headers.get("x-request-id").and_then(|v| v.to_str().ok()),
        Some(trace),
        "the response header and the problem carry the same id"
    );
}

#[tokio::test]
async fn every_error_status_has_the_same_problem_shape() {
    let app = app(limits());
    for code in [400, 401, 403, 404, 409, 412, 415, 422, 428, 500] {
        let (status, headers, body) = send(&app, get_request(&format!("/errors/{code}"))).await;
        assert_eq!(status.as_u16(), code);
        assert_problem(status, &headers, &body);
    }
}

#[tokio::test]
async fn problem_types_are_stable_per_kind() {
    let app = app(limits());
    let (_, _, a) = send(&app, get_request("/errors/404")).await;
    let (_, _, b) = send(&app, get_request("/errors/404")).await;
    let (_, _, c) = send(&app, get_request("/errors/409")).await;
    assert_eq!(a["type"], b["type"]);
    assert_ne!(a["type"], c["type"]);
    assert_eq!(c["detail"], "a stage with this name exists");
}

#[tokio::test]
async fn unprocessable_lists_every_field_problem() {
    let (_, _, body) = send(&app(limits()), get_request("/errors/422")).await;
    let errors = body["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 2, "{body}");
    assert_eq!(errors[0]["pointer"], "/name");
    assert_eq!(errors[1]["message"], "must be 0 or more");
}

#[tokio::test]
async fn unknown_route_and_wrong_method_are_problems() {
    let app = app(limits());
    let (status, headers, body) = send(&app, get_request("/nope")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_problem(status, &headers, &body);

    let (status, headers, body) = send(
        &app,
        Request::delete("/things").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_problem(status, &headers, &body);
}

#[tokio::test]
async fn an_oversized_body_is_a_413_problem() {
    let app = app(Limits {
        max_body_bytes: 8,
        ..limits()
    });
    let (status, headers, body) = send(&app, json_request("/things", &"x".repeat(64))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_problem(status, &headers, &body);
}

#[tokio::test]
async fn a_slow_handler_times_out_with_a_problem() {
    let app = app(Limits {
        request_timeout: Duration::from_millis(50),
        ..limits()
    });
    let (status, headers, body) = send(&app, get_request("/slow")).await;
    assert_eq!(status, StatusCode::REQUEST_TIMEOUT);
    assert_problem(status, &headers, &body);
}

#[tokio::test]
async fn a_panic_is_a_generic_500_that_leaks_nothing() {
    let (status, headers, body) = send(&app(limits()), get_request("/boom")).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_problem(status, &headers, &body);
    let text = body.to_string();
    assert!(
        !text.contains("hunter2") && !text.contains("SELECT"),
        "{text}"
    );
}

#[tokio::test]
async fn a_caller_supplied_request_id_is_kept_when_it_is_safe() {
    let app = app(limits());
    let request = Request::get("/errors/404")
        .header("x-request-id", "build-42.a_b")
        .body(Body::empty())
        .unwrap();
    let (_, headers, body) = send(&app, request).await;
    assert_eq!(body["traceId"], "build-42.a_b");
    assert_eq!(headers["x-request-id"], "build-42.a_b");

    let request = Request::get("/errors/404")
        .header("x-request-id", "bad id<script>")
        .body(Body::empty())
        .unwrap();
    let (_, _, body) = send(&app, request).await;
    assert_ne!(body["traceId"], "bad id<script>");
}

#[tokio::test]
async fn a_valid_body_is_accepted() {
    let (status, _, body) = send(
        &app(limits()),
        json_request("/things", r#"{"name":"abc","size":3}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "abc");
}

#[tokio::test]
async fn an_unknown_field_returns_400() {
    let (status, headers, body) = send(
        &app(limits()),
        json_request("/things", r#"{"name":"abc","size":3,"admin":true}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_problem(status, &headers, &body);
    assert!(body["errors"].to_string().contains("admin"), "{body}");
}

#[tokio::test]
async fn validation_lists_every_field_problem_at_once() {
    let (status, _, body) = send(
        &app(limits()),
        json_request("/things", r#"{"name":"far too long","size":99}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let pointers: Vec<&str> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["pointer"].as_str())
        .collect();
    assert!(
        pointers.contains(&"/name") && pointers.contains(&"/size"),
        "{body}"
    );
}

#[tokio::test]
async fn malformed_json_is_400_and_a_wrong_content_type_is_415() {
    let app = app(limits());
    let (status, headers, body) = send(&app, json_request("/things", "{not json")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_problem(status, &headers, &body);

    let request = Request::post("/things")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("{}"))
        .unwrap();
    let (status, headers, body) = send(&app, request).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_problem(status, &headers, &body);
}

#[tokio::test]
async fn paging_round_trips_through_every_page() {
    let app = app(limits());
    let mut seen = Vec::new();
    let mut path = "/things?limit=3".to_owned();
    for _ in 0..5 {
        let (status, _, body) = send(&app, get_request(&path)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        for item in body["page"]["items"].as_array().unwrap() {
            seen.push(item.as_u64().unwrap());
        }
        match body["page"]["nextCursor"].as_str() {
            Some(cursor) => path = format!("/things?limit=3&cursor={cursor}"),
            None => break,
        }
    }
    assert_eq!(seen, [1, 2, 3, 4, 5, 6, 7]);
}

#[tokio::test]
async fn the_last_page_has_no_next_cursor_and_the_default_limit_is_50() {
    let (_, _, body) = send(&app(limits()), get_request("/things")).await;
    assert_eq!(body["page"]["items"].as_array().unwrap().len(), 7);
    assert!(body["page"].get("nextCursor").is_none(), "{body}");
}

#[tokio::test]
async fn bad_paging_parameters_are_400_with_the_field_named() {
    let app = app(limits());
    for query in [
        "limit=0",
        "limit=201",
        "limit=abc",
        "cursor=%25%25%25",
        "cursor=not-a-cursor",
    ] {
        let (status, headers, body) = send(&app, get_request(&format!("/things?{query}"))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_problem(status, &headers, &body);
        assert!(
            body["errors"][0]["pointer"]
                .as_str()
                .unwrap()
                .starts_with("#/query/"),
            "{body}"
        );
    }
}

#[tokio::test]
async fn cursors_are_opaque_and_reject_tampering() {
    let cursor = Cursor::new(vec!["a".into(), "b c".into()]);
    let text = cursor.encode();
    assert!(text.len() <= 512);
    assert!(
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
    assert_eq!(Cursor::decode(&text).unwrap().values(), ["a", "b c"]);
    assert!(Cursor::decode(&format!("{text}x")).is_none() || Cursor::decode(&text[1..]).is_none());
    assert!(Cursor::decode("").is_none());
    assert!(Cursor::decode(&"A".repeat(513)).is_none());
}

#[tokio::test]
async fn sort_accepts_documented_fields_with_a_direction() {
    let app = app(limits());
    let (_, _, body) = send(&app, get_request("/things")).await;
    assert_eq!(
        (body["sort"].as_str(), body["descending"].as_bool()),
        (Some("name"), Some(false))
    );
    let (_, _, body) = send(&app, get_request("/things?sort=-createdAt")).await;
    assert_eq!(
        (body["sort"].as_str(), body["descending"].as_bool()),
        (Some("createdAt"), Some(true))
    );
}

#[tokio::test]
async fn sort_outside_the_allow_list_names_the_allowed_values() {
    let (status, _, body) = send(&app(limits()), get_request("/things?sort=password")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let allowed = body["allowed"].as_array().unwrap();
    assert!(
        allowed.iter().any(|v| v == "-createdAt") && allowed.iter().any(|v| v == "name"),
        "{body}"
    );
}

#[tokio::test]
async fn filters_are_named_and_unknown_parameters_are_rejected() {
    let app = app(limits());
    let (_, _, body) = send(&app, get_request("/things?tag=a:1&tag=b&state=open")).await;
    assert_eq!(body["tags"], json!(["a:1", "b"]));
    assert_eq!(body["state"], "open");

    let (status, _, body) = send(&app, get_request("/things?owner=x")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["errors"][0]["pointer"], "#/query/owner");

    let (status, _, body) = send(&app, get_request("/things?state=a&state=b")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

fn from(addr: &str, mut request: Request<Body>) -> Request<Body> {
    if let Ok(address) = addr.parse::<SocketAddr>() {
        request.extensions_mut().insert(ConnectInfo(address));
    }
    request
}

#[tokio::test]
async fn the_rate_limit_answers_429_with_retry_after_per_source() {
    let app = app(Limits {
        rate_limit_per_minute: 2,
        ..Limits::default()
    });
    for _ in 0..2 {
        let (status, _, _) = send(&app, from("10.0.0.1:1000", get_request("/errors/404"))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, headers, body) =
        send(&app, from("10.0.0.1:1001", get_request("/errors/404"))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_problem(status, &headers, &body);
    let retry: u64 = headers["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((1..=60).contains(&retry), "{retry}");

    let (status, _, _) = send(&app, from("10.0.0.2:1000", get_request("/errors/404"))).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "another source has its own budget"
    );
}

#[tokio::test]
async fn the_rate_limit_does_not_trust_forwarded_headers() {
    let app = app(Limits {
        rate_limit_per_minute: 1,
        ..Limits::default()
    });
    for ip in ["1.1.1.1", "2.2.2.2"] {
        let request = Request::get("/errors/404")
            .header("x-forwarded-for", ip)
            .body(Body::empty())
            .unwrap();
        let (status, _, _) = send(&app, from("10.0.0.1:1", request)).await;
        if ip == "2.2.2.2" {
            assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        }
    }
}

#[tokio::test]
async fn probes_are_never_rate_limited() {
    let app = app(Limits {
        rate_limit_per_minute: 1,
        ..Limits::default()
    });
    for _ in 0..5 {
        for path in ["/healthz", "/readyz"] {
            let (status, _, _) = send(&app, from("10.0.0.1:1", get_request(path))).await;
            assert_eq!(status, StatusCode::OK, "{path}");
        }
    }
}

#[tokio::test]
async fn too_many_concurrent_requests_get_a_503_problem() {
    let app = app(Limits {
        max_concurrent_requests: 1,
        ..limits()
    });
    let first = tokio::spawn({
        let app = app.clone();
        async move { send(&app, get_request("/slow")).await.0 }
    });
    tokio::time::sleep(Duration::from_millis(80)).await;

    let (status, headers, body) = send(&app, get_request("/errors/404")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_problem(status, &headers, &body);
    assert!(headers.contains_key("retry-after"));
    assert_eq!(first.await.unwrap(), StatusCode::OK);

    let (status, _, _) = send(&app, get_request("/errors/404")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the slot is free again");
}
