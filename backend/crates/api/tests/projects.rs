//! HTTP behavior of the project operations (REQ-PROJ-001 to 005): statuses,
//! headers, the order of the If-Match checks, and the problem bodies.

use std::{sync::Arc, time::SystemTime};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{Authentication, Limits, Metrics, project_routes, router_observed, v1};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    quotas::{QuotaError, QuotaLimits, QuotaUsage, Quotas, Resource},
    testing::InMemoryProjects,
};
use tracersaurus_domain::{Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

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

/// Both callers share one store, so a test can seed with one and read with the other.
struct World {
    projects: Arc<Projects>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    World {
        projects: Arc::new(Projects::new(store, clock, Arc::new(Quiet))),
    }
}

fn caller(tenant: &str, role: Role) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(tenant)?,
        tenant: TenantName::new("acme")?,
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    })
}

fn app(world: &World, tenant: &str, role: Role) -> Router {
    let context = caller(tenant, role).unwrap_or_else(|e| unreachable!("{e}"));
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(
            Authentication::Dev(Box::new(context)),
            project_routes(world.projects.clone()),
        ),
        Arc::new(Metrics::new()),
    )
}

struct Reply {
    status: StatusCode,
    etag: Option<String>,
    location: Option<String>,
    body: Value,
}

async fn send(
    app: Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Result<Reply, Box<dyn std::error::Error>> {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"));
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app
        .oneshot(request.body(Body::from(body.unwrap_or("").to_owned()))?)
        .await?;
    let status = response.status();
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (etag, location) = (header("etag"), header("location"));
    let bytes = response.into_body().collect().await?.to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok(Reply {
        status,
        etag,
        location,
        body,
    })
}

async fn create(w: &World, body: Value) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::User),
        "POST",
        "/projects",
        &[],
        Some(&body.to_string()),
    )
    .await
}

#[tokio::test]
async fn req_proj_001_a_project_is_created_with_etag_and_location() -> TestResult {
    let w = world();
    let reply = create(
        &w,
        json!({"name": "Payments", "description": "Payment platform", "labels": ["team-billing"]}),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::CREATED);
    let id = reply.body["id"].as_str().ok_or("id")?;
    assert_eq!(
        reply.location.as_deref(),
        Some(format!("/api/v1/projects/{id}").as_str())
    );
    assert!(
        reply
            .etag
            .as_deref()
            .is_some_and(|e| e.starts_with('"') && e.ends_with('"'))
    );
    assert_eq!(reply.body["name"], "Payments");
    assert_eq!(reply.body["archived"], false);
    assert_eq!(reply.body["audit"]["createdBy"]["kind"], "user");
    assert_eq!(
        reply.body["audit"]["createdBy"]["displayName"],
        "Release Manager"
    );
    assert_eq!(reply.body["audit"]["createdAt"], "2027-01-15T08:00:00Z");
    assert!(reply.body["audit"].get("updatedAt").is_none());
    Ok(())
}

#[tokio::test]
async fn req_proj_005_a_viewer_reads_but_cannot_write() -> TestResult {
    let w = world();
    let made = create(&w, json!({"name": "Payments"})).await?;
    let id = made.body["id"].as_str().ok_or("id")?.to_owned();
    let read = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/projects/{id}"),
        &[],
        None,
    )
    .await?;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.etag, made.etag);
    let write = send(
        app(&w, ACME, Role::Viewer),
        "POST",
        "/projects",
        &[],
        Some(r#"{"name":"x"}"#),
    )
    .await?;
    assert_eq!(write.status, StatusCode::FORBIDDEN);
    let patch = send(
        app(&w, ACME, Role::Viewer),
        "PATCH",
        &format!("/projects/{id}"),
        &[("if-match", made.etag.as_deref().ok_or("etag")?)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(patch.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn req_proj_003_a_taken_name_is_a_conflict() -> TestResult {
    let w = world();
    create(&w, json!({"name": "Payments"})).await?;
    let again = create(&w, json!({"name": "Payments"})).await?;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let other_case = create(&w, json!({"name": "payments"})).await?;
    assert_eq!(other_case.status, StatusCode::CREATED);
    Ok(())
}

#[tokio::test]
async fn req_proj_004_rule_breaks_are_422_with_every_field() -> TestResult {
    let w = world();
    let reply = create(
        &w,
        json!({"name": " ", "labels": ["Bad Label"], "stages": []}),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let pointers: Vec<&str> = reply.body["errors"]
        .as_array()
        .ok_or("errors")?
        .iter()
        .filter_map(|e| e["pointer"].as_str())
        .collect();
    for wanted in ["/name", "/labels/0", "/stages"] {
        assert!(pointers.contains(&wanted), "{wanted} in {pointers:?}");
    }
    let unknown = create(&w, json!({"name": "A", "colour": "red"})).await?;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    let missing = create(&w, json!({})).await?;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}

#[tokio::test]
async fn req_proj_004_broken_json_is_400_and_a_wrong_media_type_415() -> TestResult {
    let w = world();
    let broken = send(
        app(&w, ACME, Role::User),
        "POST",
        "/projects",
        &[],
        Some("{"),
    )
    .await?;
    assert_eq!(broken.status, StatusCode::BAD_REQUEST);
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/projects")
        .header("content-type", "text/plain")
        .body(Body::from("{}"))?;
    let response = app(&w, ACME, Role::User).oneshot(request).await?;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    Ok(())
}

#[tokio::test]
async fn req_proj_005_an_update_needs_a_fresh_etag() -> TestResult {
    let w = world();
    let made = create(&w, json!({"name": "Payments"})).await?;
    let id = made.body["id"].as_str().ok_or("id")?.to_owned();
    let path = format!("/projects/{id}");
    let etag = made.etag.clone().ok_or("etag")?;
    let patch = |headers: Vec<(&'static str, String)>, body: &'static str| {
        let (w, path) = (&w, path.clone());
        async move {
            let headers: Vec<(&str, &str)> =
                headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
            send(
                app(w, ACME, Role::User),
                "PATCH",
                &path,
                &headers,
                Some(body),
            )
            .await
        }
    };

    let none = patch(vec![], r#"{"archived":true}"#).await?;
    assert_eq!(none.status, StatusCode::PRECONDITION_REQUIRED);
    for bad in ["*", "W/\"1\"", "123"] {
        let reply = patch(vec![("if-match", bad.to_owned())], r#"{"archived":true}"#).await?;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let stale = patch(
        vec![("if-match", "\"1\"".to_owned())],
        r#"{"archived":true}"#,
    )
    .await?;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    // The body is checked last: a stale ETag wins over a bad body.
    let stale_bad = patch(vec![("if-match", "\"1\"".to_owned())], r#"{"name":""}"#).await?;
    assert_eq!(stale_bad.status, StatusCode::PRECONDITION_FAILED);
    let invalid = patch(vec![("if-match", etag.clone())], r#"{"name":""}"#).await?;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    let empty = patch(vec![("if-match", etag.clone())], "{}").await?;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);

    let done = patch(vec![("if-match", etag.clone())], r#"{"archived":true}"#).await?;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(done.body["archived"], true);
    assert!(done.body["audit"]["updatedAt"].is_string());
    assert_ne!(done.etag.as_deref(), Some(etag.as_str()));
    let again = patch(vec![("if-match", etag)], r#"{"archived":false}"#).await?;
    assert_eq!(again.status, StatusCode::PRECONDITION_FAILED);
    Ok(())
}

#[tokio::test]
async fn an_unknown_or_foreign_project_is_404() -> TestResult {
    let w = world();
    let made = create(&w, json!({"name": "Payments"})).await?;
    let id = made.body["id"].as_str().ok_or("id")?.to_owned();
    let foreign = send(
        app(&w, OTHER, Role::User),
        "GET",
        &format!("/projects/{id}"),
        &[],
        None,
    )
    .await?;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND);
    let absent = send(
        app(&w, ACME, Role::User),
        "GET",
        "/projects/00000000-0000-4000-8000-0000000000ff",
        &[],
        None,
    )
    .await?;
    assert_eq!(absent.status, StatusCode::NOT_FOUND);
    let not_an_id = send(
        app(&w, ACME, Role::User),
        "GET",
        "/projects/nope",
        &[],
        None,
    )
    .await?;
    assert_eq!(not_an_id.status, StatusCode::NOT_FOUND);
    let patch = send(
        app(&w, OTHER, Role::User),
        "PATCH",
        &format!("/projects/{id}"),
        &[("if-match", made.etag.as_deref().ok_or("etag")?)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(patch.status, StatusCode::NOT_FOUND);
    Ok(())
}

async fn pointers_of(reply: &Reply) -> Vec<String> {
    reply.body["errors"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|e| e["pointer"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// #254: PostgreSQL cannot store U+0000, so it is refused at the edge.
#[tokio::test]
async fn a_nul_character_is_refused_in_a_body_a_query_and_a_path() -> TestResult {
    let w = world();
    let reply = create(&w, json!({"name": "shop", "labels": ["a\u{0}b"]})).await?;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(pointers_of(&reply).await, ["/labels/0"]);

    for query in ["?q=%00", "?name=a%00b", "?q=ok&q=%00"] {
        let reply = list(&w, query).await?;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(pointers_of(&reply).await.len(), 1, "{query}");
    }

    let reply = send(
        app(&w, ACME, Role::User),
        "GET",
        "/api/v1/projects/a%00b",
        &[],
        None,
    )
    .await?;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn req_proj_004_each_invalid_input_names_its_field() -> TestResult {
    let w = world();
    let many_labels: Vec<String> = (0..21).map(|i| format!("l{i}")).collect();
    let many_stages: Vec<String> = (0..21).map(|i| format!("s{i}")).collect();
    let cases = [
        (json!({"name": "shop", "labels": ["Payments!"]}), "/labels"),
        (json!({"name": "shop", "labels": many_labels}), "/labels"),
        (json!({"name": "shop", "stages": many_stages}), "/stages"),
        (json!({"name": "shop", "stages": ["qa", "qa"]}), "/stages"),
        (json!({"name": "shop", "owner": "me"}), "/owner"),
    ];
    for (body, field) in cases {
        let reply = create(&w, body.clone()).await?;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let pointers = pointers_of(&reply).await;
        assert!(
            pointers
                .iter()
                .any(|p| p == field || p.starts_with(&format!("{field}/"))),
            "{field} in {pointers:?} for {body}"
        );
    }
    Ok(())
}

// ---- search (T2.2, REQ-PROJ-006) ----

async fn list(w: &World, query: &str) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::Viewer),
        "GET",
        &format!("/projects{query}"),
        &[],
        None,
    )
    .await
}

fn names(reply: &Reply) -> Vec<String> {
    reply.body["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn req_proj_006_projects_are_listed_filtered_and_paged() -> TestResult {
    let w = world();
    create(&w, json!({"name": "shop", "labels": ["web"]})).await?;
    create(
        &w,
        json!({"name": "shop-admin", "labels": ["web", "internal"]}),
    )
    .await?;
    create(&w, json!({"name": "billing", "labels": ["payments"]})).await?;
    assert_eq!(
        names(&list(&w, "").await?),
        ["billing", "shop", "shop-admin"]
    );
    assert_eq!(
        names(&list(&w, "?sort=-name").await?),
        ["shop-admin", "shop", "billing"]
    );
    assert_eq!(names(&list(&w, "?q=SHOP").await?), ["shop", "shop-admin"]);
    assert_eq!(names(&list(&w, "?name=shop").await?), ["shop"]);
    assert_eq!(
        names(&list(&w, "?label=web").await?),
        ["shop", "shop-admin"]
    );
    assert_eq!(
        names(&list(&w, "?label=web&label=internal").await?),
        ["shop-admin"]
    );
    assert!(names(&list(&w, "?q=bill&label=web").await?).is_empty());

    let first = list(&w, "?limit=2").await?;
    assert_eq!(names(&first), ["billing", "shop"]);
    let cursor = first.body["nextCursor"].as_str().ok_or("nextCursor")?;
    let second = list(&w, &format!("?limit=2&cursor={cursor}")).await?;
    assert_eq!(names(&second), ["shop-admin"]);
    assert!(second.body.get("nextCursor").is_none());
    // A cursor belongs to the sort it was made for.
    let wrong = list(&w, &format!("?limit=2&sort=-name&cursor={cursor}")).await?;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn req_proj_006_bad_queries_are_400_and_tenants_stay_apart() -> TestResult {
    let w = world();
    create(&w, json!({"name": "shop"})).await?;
    for bad in [
        "?limit=0",
        "?limit=201",
        "?sort=owner",
        "?label=Bad!",
        "?colour=red",
        "?cursor=zzz",
    ] {
        assert_eq!(
            list(&w, bad).await?.status,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    let other = send(app(&w, OTHER, Role::User), "GET", "/projects", &[], None).await?;
    assert_eq!(other.status, StatusCode::OK);
    assert!(names(&other).is_empty());
    Ok(())
}

#[tokio::test]
async fn labels_are_offered_for_autocomplete() -> TestResult {
    let w = world();
    create(&w, json!({"name": "a", "labels": ["web", "critical"]})).await?;
    create(&w, json!({"name": "b", "labels": ["web"]})).await?;
    let all = send(app(&w, ACME, Role::Viewer), "GET", "/labels", &[], None).await?;
    assert_eq!(all.status, StatusCode::OK);
    assert_eq!(
        all.body["items"],
        json!([{"label": "critical", "count": 1}, {"label": "web", "count": 2}])
    );
    let prefix = send(app(&w, ACME, Role::Viewer), "GET", "/labels?q=W", &[], None).await?;
    assert_eq!(prefix.body["items"], json!([{"label": "web", "count": 2}]));
    let paged = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        "/labels?limit=1",
        &[],
        None,
    )
    .await?;
    let cursor = paged.body["nextCursor"].as_str().ok_or("cursor")?;
    let rest = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/labels?limit=1&cursor={cursor}"),
        &[],
        None,
    )
    .await?;
    assert_eq!(rest.body["items"], json!([{"label": "web", "count": 2}]));
    assert!(rest.body.get("nextCursor").is_none());
    let other = send(app(&w, OTHER, Role::User), "GET", "/labels", &[], None).await?;
    assert_eq!(other.body["items"], json!([]));
    Ok(())
}

const GOLDEN_DATASET: &str = include_str!("../../../../tests/golden/v1/dataset.json");
const GOLDEN_SEARCH: &str = include_str!("../../../../tests/golden/v1/expected/search.json");

/// The `projects-*` cases of the golden `search.json`, on the golden dataset's
/// projects (created through the API, in the dataset's order).
#[tokio::test]
async fn req_proj_006_golden_project_search_cases() -> TestResult {
    let dataset: Value = serde_json::from_str(GOLDEN_DATASET)?;
    let search: Value = serde_json::from_str(GOLDEN_SEARCH)?;
    let w = world();
    let mut names_by_ref = std::collections::HashMap::new();
    for step in dataset["steps"].as_array().ok_or("steps")? {
        if step["op"] != "createProject" {
            continue;
        }
        let tenant = if step["as"] == "gina" { OTHER } else { ACME };
        let made = send(
            app(&w, tenant, Role::User),
            "POST",
            "/projects",
            &[],
            Some(&step["body"].to_string()),
        )
        .await?;
        assert_eq!(made.status, StatusCode::CREATED, "{step}");
        names_by_ref.insert(
            step["ref"].as_str().ok_or("ref")?.to_owned(),
            step["body"]["name"].as_str().ok_or("name")?.to_owned(),
        );
    }
    let mut checked = 0;
    for case in search["cases"].as_array().ok_or("cases")? {
        let id = case["id"].as_str().ok_or("id")?;
        if !id.starts_with("projects-") {
            continue;
        }
        let mut pairs = Vec::new();
        for (key, value) in case["params"].as_object().ok_or("params")? {
            let values = value
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![value.clone()]);
            for v in values {
                pairs.push(format!("{key}={}", v.as_str().ok_or("string param")?));
            }
        }
        let tenant = if case["as"] == "gina" { OTHER } else { ACME };
        let query = if pairs.is_empty() {
            String::new()
        } else {
            format!("?{}", pairs.join("&"))
        };
        let reply = send(
            app(&w, tenant, Role::Viewer),
            "GET",
            &format!("/projects{query}"),
            &[],
            None,
        )
        .await?;
        assert_eq!(reply.status, StatusCode::OK, "{id}");
        let expected: Vec<String> = case["expect"]["projects"]
            .as_array()
            .ok_or("expect")?
            .iter()
            .filter_map(|r| r.as_str().and_then(|r| names_by_ref.get(r)).cloned())
            .collect();
        assert_eq!(names(&reply), expected, "{id}");
        checked += 1;
    }
    assert_eq!(checked, 6);
    Ok(())
}

struct Used(u64);

impl QuotaUsage for Used {
    fn used<'a>(
        &'a self,
        _: &'a TenantId,
        _: Resource,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, QuotaError>> + Send + 'a>>
    {
        Box::pin(async move { Ok(self.0) })
    }
}

#[tokio::test]
async fn a_project_beyond_the_tenant_limit_is_429_and_names_the_limit() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    let quotas = Quotas::new(
        Arc::new(Used(3)),
        QuotaLimits {
            projects: 3,
            ..QuotaLimits::default()
        },
    );
    let world = World {
        projects: Arc::new(
            Projects::new(store, clock, Arc::new(Quiet)).with_quotas(Arc::new(quotas)),
        ),
    };
    let reply = send(
        app(&world, ACME, Role::User),
        "POST",
        "/projects",
        &[],
        Some(r#"{"name":"over the limit"}"#),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        reply.body["type"],
        "https://tracersaurus.dev/problems/quota-exceeded"
    );
    assert!(
        reply.body["detail"]
            .as_str()
            .is_some_and(|d| d.contains("projects") && d.contains('3'))
    );
    Ok(())
}
