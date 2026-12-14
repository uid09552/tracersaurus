//! HTTP behavior of the service version operations (REQ-VER-001 to 005): statuses,
//! headers, idempotent PUT, the order of the If-Match checks, sorting, paging
//! and problem bodies.

use std::{sync::Arc, time::SystemTime};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, project_routes, router_observed, service_routes,
    stage_event_routes, v1, version_routes,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    services::Services,
    stage_events::StageEvents,
    testing::InMemoryProjects,
    versions::Versions,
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

struct World {
    projects: Arc<Projects>,
    services: Arc<Services>,
    versions: Arc<Versions>,
    events: Arc<StageEvents>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    World {
        projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        services: Arc::new(Services::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        versions: Arc::new(Versions::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        events: Arc::new(StageEvents::new(store, clock, Arc::new(Quiet))),
    }
}

fn app(w: &World, tenant: &str, role: Role) -> Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(tenant).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    };
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(
            Authentication::Dev(Box::new(context)),
            project_routes(w.projects.clone())
                .merge(service_routes(w.services.clone()))
                .merge(version_routes(w.versions.clone(), w.events.clone()))
                .merge(stage_event_routes(w.events.clone())),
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

fn send(
    app: Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> impl std::future::Future<Output = Result<Reply, Box<dyn std::error::Error>>> + use<> {
    let (method, path) = (method.to_owned(), path.to_owned());
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
        .collect();
    let body = body.map(str::to_owned);
    async move {
        let mut request = Request::builder()
            .method(method.as_str())
            .uri(format!("/api/v1{path}"));
        if body.is_some() {
            request = request.header("content-type", "application/json");
        }
        for (name, value) in &headers {
            request = request.header(name, value);
        }
        let response = app
            .oneshot(request.body(Body::from(body.unwrap_or_default()))?)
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
        Ok(Reply {
            status,
            etag,
            location,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        })
    }
}

async fn project(w: &World, name: &str) -> Result<String, Box<dyn std::error::Error>> {
    let body = json!({ "name": name }).to_string();
    let made = send(
        app(w, ACME, Role::User),
        "POST",
        "/projects",
        &[],
        Some(&body),
    )
    .await?;
    Ok(made.body["id"].as_str().ok_or("project id")?.to_owned())
}

async fn service(w: &World) -> Result<String, Box<dyn std::error::Error>> {
    let p = project(w, "shop").await?;
    let made = send(
        app(w, ACME, Role::User),
        "POST",
        &format!("/projects/{p}/services"),
        &[],
        Some(&json!({"name":"orders"}).to_string()),
    )
    .await?;
    Ok(made.body["id"].as_str().ok_or("service id")?.to_owned())
}

async fn put(
    w: &World,
    service: &str,
    version: &str,
    headers: &[(&str, &str)],
    body: Value,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::User),
        "PUT",
        &format!("/services/{service}/versions/{version}"),
        headers,
        Some(&body.to_string()),
    )
    .await
}

async fn patch_version(
    w: &World,
    id: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::User),
        "PATCH",
        &format!("/service-versions/{id}"),
        headers,
        Some(body),
    )
    .await
}

async fn list(w: &World, service: &str, query: &str) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::Viewer),
        "GET",
        &format!("/services/{service}/versions{query}"),
        &[],
        None,
    )
    .await
}

fn versions(reply: &Reply) -> Vec<String> {
    reply.body["items"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|e| e["version"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn req_ver_004_put_creates_then_updates_with_etag_and_location() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let first = put(&w, &s, "3.4.0", &[], json!({"releaseNotes":"First draft"})).await?;
    assert_eq!(first.status, StatusCode::CREATED);
    let id = first.body["id"].as_str().ok_or("id")?;
    assert_eq!(
        first.location.as_deref(),
        Some(format!("/api/v1/service-versions/{id}").as_str())
    );
    assert!(first.etag.is_some());
    assert_eq!(first.body["version"], "3.4.0");
    assert_eq!(first.body["serviceName"], "orders");
    assert_eq!(first.body["archived"], false);
    // Without events every stage of the project is notPlanned (T4.2).
    assert!(
        first.body["stages"]
            .as_array()
            .is_some_and(|s| !s.is_empty() && s.iter().all(|s| s["state"] == "notPlanned"))
    );
    assert!(first.body.get("releasedAt").is_none());

    let second = put(
        &w,
        &s,
        "3.4.0",
        &[],
        json!({"releaseNotes":"Final","tags":{"commit":"abc123"}}),
    )
    .await?;
    assert_eq!(second.status, StatusCode::OK);
    assert!(second.location.is_none());
    assert_eq!(second.body["id"], first.body["id"]);
    assert_eq!(second.body["releaseNotes"], "Final");
    assert_eq!(second.body["tags"]["commit"], "abc123");
    assert_eq!(versions(&list(&w, &s, "").await?), ["3.4.0"]);
    Ok(())
}

#[tokio::test]
async fn the_same_put_twice_gives_the_same_response() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let body = json!({"releaseNotes":"Notes","tags":{"k":"v"}});
    put(&w, &s, "1.0.0", &[], body.clone()).await?;
    let once = put(&w, &s, "1.0.0", &[], body.clone()).await?;
    let twice = put(&w, &s, "1.0.0", &[], body).await?;
    assert_eq!(once.status, StatusCode::OK);
    assert_eq!(twice.status, StatusCode::OK);
    assert_eq!(once.body, twice.body);
    assert_eq!(once.etag, twice.etag);
    Ok(())
}

#[tokio::test]
async fn req_ver_001_look_alike_versions_are_different_and_percent_encoding_is_decoded()
-> TestResult {
    let w = world();
    let s = service(&w).await?;
    for v in ["1.2", "1.2.0", "v1.2.0", "2.4.0%2Bbuild.7"] {
        let reply = put(&w, &s, v, &[], json!({})).await?;
        assert_eq!(reply.status, StatusCode::CREATED, "{v}");
    }
    assert_eq!(
        list(&w, &s, "").await?.body["items"]
            .as_array()
            .map(Vec::len),
        Some(4)
    );
    let plus = list(&w, &s, "?sort=version").await?;
    assert!(versions(&plus).contains(&"2.4.0+build.7".to_owned()));
    Ok(())
}

#[tokio::test]
async fn req_ver_005_invalid_version_strings_are_422_and_create_nothing() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let long = "a".repeat(129);
    for bad in ["-1.0", "1.0%20beta", "1.0%2F2", long.as_str()] {
        let reply = put(&w, &s, bad, &[], json!({})).await?;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(
            reply.body["errors"][0]["pointer"], "#/path/version",
            "{bad}"
        );
    }
    assert!(versions(&list(&w, &s, "").await?).is_empty());
    Ok(())
}

#[tokio::test]
async fn a_bad_body_is_422_and_notes_are_capped() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let unknown = put(&w, &s, "1.0.0", &[], json!({"owner":"x"})).await?;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    let long = put(
        &w,
        &s,
        "1.0.0",
        &[],
        json!({"releaseNotes":"x".repeat(65537)}),
    )
    .await?;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
    let tags = put(&w, &s, "1.0.0", &[], json!({"tags":{"Bad Key":"v"}})).await?;
    assert_eq!(tags.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(versions(&list(&w, &s, "").await?).is_empty());
    Ok(())
}

#[tokio::test]
async fn a_viewer_can_read_but_not_write() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let made = put(&w, &s, "1.0.0", &[], json!({})).await?;
    let id = made.body["id"].as_str().ok_or("id")?;
    let denied = send(
        app(&w, ACME, Role::Viewer),
        "PUT",
        &format!("/services/{s}/versions/2.0.0"),
        &[],
        Some("{}"),
    )
    .await?;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let patch = send(
        app(&w, ACME, Role::Viewer),
        "PATCH",
        &format!("/service-versions/{id}"),
        &[("if-match", made.etag.as_deref().ok_or("etag")?)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(patch.status, StatusCode::FORBIDDEN);
    let read = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/service-versions/{id}"),
        &[],
        None,
    )
    .await?;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.etag, made.etag);
    Ok(())
}

#[tokio::test]
async fn put_checks_if_match_first_then_the_archived_rule() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let made = put(&w, &s, "1.0.0", &[], json!({"releaseNotes":"a"})).await?;
    let etag = made.etag.clone().ok_or("etag")?;
    let id = made.body["id"].as_str().ok_or("id")?.to_owned();

    let stale = put(
        &w,
        &s,
        "1.0.0",
        &[("if-match", "\"1\"")],
        json!({"releaseNotes":"b"}),
    )
    .await?;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    let weak = put(
        &w,
        &s,
        "1.0.0",
        &[("if-match", "*")],
        json!({"releaseNotes":"b"}),
    )
    .await?;
    assert_eq!(weak.status, StatusCode::BAD_REQUEST);
    let fine = put(
        &w,
        &s,
        "1.0.0",
        &[("if-match", &etag)],
        json!({"releaseNotes":"b"}),
    )
    .await?;
    assert_eq!(fine.status, StatusCode::OK);

    let archived = send(
        app(&w, ACME, Role::User),
        "PATCH",
        &format!("/service-versions/{id}"),
        &[("if-match", fine.etag.as_deref().ok_or("etag")?)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(archived.status, StatusCode::OK);
    let blocked = put(&w, &s, "1.0.0", &[], json!({"releaseNotes":"c"})).await?;
    assert_eq!(blocked.status, StatusCode::CONFLICT);
    assert_eq!(
        blocked.body["type"],
        "https://tracersaurus.dev/problems/version-archived"
    );
    // If-Match comes first: a stale one is 412, not 409.
    let first = put(&w, &s, "1.0.0", &[("if-match", "\"1\"")], json!({})).await?;
    assert_eq!(first.status, StatusCode::PRECONDITION_FAILED);
    Ok(())
}

#[tokio::test]
async fn patch_checks_in_the_promised_order_and_can_restore() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let made = put(&w, &s, "1.0.0", &[], json!({"releaseNotes":"a"})).await?;
    let id = made.body["id"].as_str().ok_or("id")?.to_owned();
    let etag = made.etag.clone().ok_or("etag")?;
    assert_eq!(
        patch_version(&w, &id, &[], r#"{"archived":true}"#)
            .await?
            .status,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        patch_version(&w, &id, &[("if-match", "W/\"1\"")], "{}")
            .await?
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        patch_version(&w, &id, &[("if-match", "\"1\"")], "{}")
            .await?
            .status,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        patch_version(&w, &id, &[("if-match", &etag)], "{}")
            .await?
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let archived = patch_version(
        &w,
        &id,
        &[("if-match", &etag)],
        r#"{"archived":true,"tags":{"a":"b"}}"#,
    )
    .await?;
    assert_eq!(archived.status, StatusCode::OK);
    assert_eq!(archived.body["archived"], true);
    assert_eq!(archived.body["tags"]["a"], "b");
    assert!(archived.body["audit"]["updatedAt"].is_string());
    // Archived versions can still be changed by PATCH, and restored.
    let restore_etag = archived.etag.clone().ok_or("etag")?;
    let restored = patch_version(
        &w,
        &id,
        &[("if-match", &restore_etag)],
        r#"{"archived":false}"#,
    )
    .await?;
    assert_eq!(restored.body["archived"], false);
    Ok(())
}

#[tokio::test]
async fn req_ver_002_versions_sort_by_the_documented_order_and_page_with_a_cursor() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    for v in ["1.10.0", "1.9.0", "main", "nightly", "1.10.0-rc.1"] {
        put(&w, &s, v, &[], json!({})).await?;
    }
    assert_eq!(
        versions(&list(&w, &s, "?sort=version").await?),
        ["1.9.0", "1.10.0-rc.1", "1.10.0", "main", "nightly"]
    );
    assert_eq!(
        versions(&list(&w, &s, "?sort=-version").await?),
        ["1.10.0", "1.10.0-rc.1", "1.9.0", "nightly", "main"]
    );
    for sort in ["version", "-version", "createdAt", "-createdAt"] {
        let all = versions(&list(&w, &s, &format!("?sort={sort}")).await?);
        let mut seen = Vec::new();
        let mut query = format!("?sort={sort}&limit=2");
        loop {
            let page = list(&w, &s, &query).await?;
            assert_eq!(page.status, StatusCode::OK);
            seen.extend(versions(&page));
            match page.body["nextCursor"].as_str() {
                Some(cursor) => query = format!("?sort={sort}&limit=2&cursor={cursor}"),
                None => break,
            }
        }
        assert_eq!(seen, all, "{sort}");
    }
    let wrong = list(&w, &s, "?sort=version&limit=2").await?;
    let cursor = wrong.body["nextCursor"].as_str().ok_or("cursor")?;
    let mismatched = list(&w, &s, &format!("?sort=-version&cursor={cursor}")).await?;
    assert_eq!(mismatched.status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn filters_archived_and_tags_and_bad_queries() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    put(&w, &s, "1.0.0", &[], json!({"tags":{"env":"ci"}})).await?;
    let two = put(&w, &s, "2.0.0", &[], json!({})).await?;
    let id = two.body["id"].as_str().ok_or("id")?;
    send(
        app(&w, ACME, Role::User),
        "PATCH",
        &format!("/service-versions/{id}"),
        &[("if-match", two.etag.as_deref().ok_or("etag")?)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(versions(&list(&w, &s, "?sort=version").await?), ["1.0.0"]);
    assert_eq!(
        versions(&list(&w, &s, "?sort=version&includeArchived=true").await?),
        ["1.0.0", "2.0.0"]
    );
    assert_eq!(versions(&list(&w, &s, "?tag=env:ci").await?), ["1.0.0"]);
    assert_eq!(versions(&list(&w, &s, "?tag=env").await?), ["1.0.0"]);
    assert!(versions(&list(&w, &s, "?tag=env:prod").await?).is_empty());
    assert_eq!(
        list(&w, &s, "?tag=Bad%20Key").await?.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        list(&w, &s, "?includeArchived=maybe").await?.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        list(&w, &s, "?sort=name").await?.status,
        StatusCode::BAD_REQUEST
    );
    Ok(())
}

#[tokio::test]
async fn another_tenant_gets_404_everywhere() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let made = put(&w, &s, "1.0.0", &[], json!({})).await?;
    let id = made.body["id"].as_str().ok_or("id")?;
    let other = |role| app(&w, OTHER, role);
    let calls = [
        ("GET", format!("/services/{s}/versions"), vec![], None),
        (
            "PUT",
            format!("/services/{s}/versions/1.0.0"),
            vec![],
            Some("{}"),
        ),
        ("GET", format!("/service-versions/{id}"), vec![], None),
        (
            "PATCH",
            format!("/service-versions/{id}"),
            vec![("if-match", made.etag.as_deref().ok_or("etag")?)],
            Some(r#"{"archived":true}"#),
        ),
    ];
    for (method, path, headers, body) in calls {
        let reply = send(other(Role::User), method, &path, &headers, body).await?;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    assert_eq!(versions(&list(&w, &s, "").await?), ["1.0.0"]);
    Ok(())
}

#[tokio::test]
async fn malformed_ids_are_404() -> TestResult {
    let w = world();
    let get = send(
        app(&w, ACME, Role::User),
        "GET",
        "/service-versions/not-an-id",
        &[],
        None,
    )
    .await?;
    assert_eq!(get.status, StatusCode::NOT_FOUND);
    let listed = list(&w, "not-an-id", "").await?;
    assert_eq!(listed.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn req_ver_003_the_service_shows_its_latest_version() -> TestResult {
    let w = world();
    let s = service(&w).await?;
    let latest = |w: &World, s: &str| {
        let (app, path) = (app(w, ACME, Role::Viewer), format!("/services/{s}"));
        async move { send(app, "GET", &path, &[], None).await }
    };
    assert!(latest(&w, &s).await?.body.get("latestVersion").is_none());
    for v in ["1.9.0", "nightly"] {
        put(&w, &s, v, &[], json!({})).await?;
    }
    assert_eq!(latest(&w, &s).await?.body["latestVersion"], "1.9.0");
    let rc = put(&w, &s, "2.0.0-rc.1", &[], json!({})).await?;
    assert_eq!(latest(&w, &s).await?.body["latestVersion"], "2.0.0-rc.1");
    // An archived version is not the latest.
    let id = rc.body["id"].as_str().ok_or("id")?;
    patch_version(
        &w,
        id,
        &[("if-match", rc.etag.as_deref().ok_or("etag")?)],
        r#"{"archived":true}"#,
    )
    .await?;
    assert_eq!(latest(&w, &s).await?.body["latestVersion"], "1.9.0");
    Ok(())
}
