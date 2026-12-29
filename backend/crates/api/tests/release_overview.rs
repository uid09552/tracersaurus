//! HTTP behavior of `listReleases` and `getRelease` beyond the scenarios of
//! `releases.feature`: roles, parameter validation (400), unknown releases
//! (404), limits (422), the cursor and the shape of an entry.

use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, release_overview_routes, router_observed, v1,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{FixedClock, Readiness},
    release_overview::ReleaseOverview,
    testing::InMemoryProjects,
};
use tracersaurus_domain::{Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
/// 2027-01-04T10:00:00Z.
const TODAY: u64 = 1_799_056_800;
const RANGE: &str = "from=2027-01-01&to=2027-01-31";

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

fn app(role: Role) -> Result<Router, Box<dyn std::error::Error>> {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME)?,
        tenant: TenantName::new("acme")?,
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Reader".to_owned(),
        role,
        api_key_id: None,
    };
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + Duration::from_secs(TODAY),
    ));
    let overview = Arc::new(ReleaseOverview::new(
        Arc::new(InMemoryProjects::default()),
        clock,
    ));
    Ok(router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(
            Authentication::Dev(Box::new(context)),
            release_overview_routes(overview),
        ),
        Arc::new(Metrics::new()),
    ))
}

async fn get(role: Role, path: &str) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let request = Request::builder()
        .uri(format!("/api/v1{path}"))
        .body(Body::empty())?;
    let response = app(role)?.oneshot(request).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

/// The pointers of the problem's field errors.
fn fields(body: &Value) -> Vec<&str> {
    body["errors"]
        .as_array()
        .map(|all| all.iter().filter_map(|e| e["pointer"].as_str()).collect())
        .unwrap_or_default()
}

#[tokio::test]
async fn req_rel_001_viewers_and_users_list_and_read() -> TestResult {
    for role in [Role::Viewer, Role::User] {
        let (status, body) = get(role, &format!("/releases?{RANGE}")).await?;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            json!({"items": [], "counts": {"open": 0, "overdue": 0, "dueSoon": 0, "released": 0}})
        );
        let (status, _) = get(role, &format!("/releases/{ACME}")).await?;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    Ok(())
}

#[tokio::test]
async fn req_rel_001_malformed_parameters_are_named() -> TestResult {
    let long = "x".repeat(101);
    for (query, field) in [
        ("to=2027-01-31".to_owned(), "from"),
        ("from=2027-01-01".to_owned(), "to"),
        ("from=1.1.2027&to=2027-01-31".to_owned(), "from"),
        (format!("{RANGE}&projectId=shop"), "projectId"),
        (format!("{RANGE}&stageId=1"), "stageId"),
        (format!("{RANGE}&status=late"), "status"),
        (format!("{RANGE}&q=a"), "q"),
        (format!("{RANGE}&q={long}"), "q"),
        (format!("{RANGE}&sort=version"), "sort"),
        (format!("{RANGE}&limit=51"), "limit"),
        (format!("{RANGE}&limit=0"), "limit"),
        (format!("{RANGE}&cursor=nonsense"), "cursor"),
        (format!("{RANGE}&serviceId={ACME}"), "serviceId"),
        (format!("{RANGE}&from=2027-01-02"), "from"),
    ] {
        let (status, body) = get(Role::Viewer, &format!("/releases?{query}")).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_eq!(
            fields(&body),
            [format!("#/query/{field}")],
            "{query}: {body}"
        );
    }
    let (status, _) = get(Role::Viewer, &format!("/releases?{RANGE}&limit=50")).await?;
    assert_eq!(status, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn req_rel_004_get_release_takes_an_id_and_no_parameters() -> TestResult {
    let (status, _) = get(Role::Viewer, "/releases/not-an-id").await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = get(Role::Viewer, &format!("/releases/{ACME}?limit=1")).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(fields(&body), ["#/query/limit"]);
    Ok(())
}
