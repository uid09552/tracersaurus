//! HTTP behavior of the service operations (REQ-SVC-001 to 004): statuses,
//! headers, the order of the If-Match checks, filters, paging and problem bodies.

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
    Authentication, Limits, Metrics, project_routes, router_observed, service_routes, v1,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    quotas::{QuotaError, QuotaLimits, QuotaUsage, Quotas, Resource},
    services::Services,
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

struct World {
    projects: Arc<Projects>,
    services: Arc<Services>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    World {
        projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        services: Arc::new(Services::new(store, clock, Arc::new(Quiet))),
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
            project_routes(w.projects.clone()).merge(service_routes(w.services.clone())),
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

async fn register(
    w: &World,
    project: &str,
    body: Value,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::User),
        "POST",
        &format!("/projects/{project}/services"),
        &[],
        Some(&body.to_string()),
    )
    .await
}

fn pointers(reply: &Reply) -> Vec<String> {
    reply.body["errors"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|e| e["pointer"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn names(reply: &Reply) -> Vec<String> {
    reply.body["items"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|e| e["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn req_svc_001_a_service_is_registered_with_etag_and_location() -> TestResult {
    let w = world();
    let p = project(&w, "shop").await?;
    let made = register(
        &w,
        &p,
        json!({"name":"orders","description":"d","purl":"pkg:generic/acme/orders","tags":{"team":"checkout"}}),
    )
    .await?;
    assert_eq!(made.status, StatusCode::CREATED);
    let id = made.body["id"].as_str().ok_or("id")?;
    assert_eq!(
        made.location.as_deref(),
        Some(format!("/api/v1/services/{id}").as_str())
    );
    assert!(made.etag.is_some());
    assert_eq!(made.body["projectId"], p);
    assert_eq!(made.body["tags"], json!({"team":"checkout"}));
    assert_eq!(made.body["purl"], "pkg:generic/acme/orders");
    assert_eq!(made.body["archived"], false);
    assert_eq!(made.body["audit"]["createdBy"]["id"], "user-1");
    let read = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/services/{id}"),
        &[],
        None,
    )
    .await?;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.etag, made.etag);
    assert_eq!(read.body, made.body);
    // a service without tags still answers with an empty object
    let bare = register(&w, &p, json!({"name":"bare"})).await?;
    assert_eq!(bare.body["tags"], json!({}));
    assert!(bare.body.get("purl").is_none());
    Ok(())
}

#[tokio::test]
async fn req_svc_001_a_viewer_reads_but_cannot_write() -> TestResult {
    let w = world();
    let p = project(&w, "shop").await?;
    let made = register(&w, &p, json!({"name":"orders"})).await?;
    let id = made.body["id"].as_str().ok_or("id")?;
    let denied = send(
        app(&w, ACME, Role::Viewer),
        "POST",
        &format!("/projects/{p}/services"),
        &[],
        Some(r#"{"name":"x"}"#),
    )
    .await?;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let denied = send(
        app(&w, ACME, Role::Viewer),
        "PATCH",
        &format!("/services/{id}"),
        &[("if-match", made.etag.as_deref().unwrap_or(""))],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let listed = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/projects/{p}/services"),
        &[],
        None,
    )
    .await?;
    assert_eq!(names(&listed), ["orders"]);
    Ok(())
}

#[tokio::test]
async fn req_svc_002_a_taken_name_is_a_conflict_in_the_same_project_only() -> TestResult {
    let w = world();
    let (shop, billing) = (project(&w, "shop").await?, project(&w, "billing").await?);
    assert_eq!(
        register(&w, &shop, json!({"name":"orders"})).await?.status,
        StatusCode::CREATED
    );
    assert_eq!(
        register(&w, &shop, json!({"name":"orders"})).await?.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        register(&w, &billing, json!({"name":"orders"}))
            .await?
            .status,
        StatusCode::CREATED
    );
    Ok(())
}

#[tokio::test]
async fn req_svc_001_and_004_rule_breaks_are_422_with_every_field() -> TestResult {
    let w = world();
    let p = project(&w, "shop").await?;
    let long = "v".repeat(257);
    for (body, pointer) in [
        (
            json!({"name":"o","purl":"pkg:generic/acme/orders@1.0.0"}),
            "/purl",
        ),
        (json!({"name":"o","tags":{"Team":"x"}}), "/tags/Team"),
        (json!({"name":"o","tags":{"team":long}}), "/tags/team"),
        (json!({"name":" "}), "/name"),
        (json!({"name":"o","owner":"x"}), "/owner"),
    ] {
        let reply = register(&w, &p, body.clone()).await?;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(pointers(&reply), [pointer], "{body}");
    }
    let many: serde_json::Map<String, Value> =
        (0..51).map(|i| (format!("k{i}"), json!(""))).collect();
    let reply = register(&w, &p, json!({"name":"o","tags":many})).await?;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    // a tag value that is not a string is a shape error, also 422
    let reply = register(&w, &p, json!({"name":"o","tags":{"k":1}})).await?;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let broken = send(
        app(&w, ACME, Role::User),
        "POST",
        &format!("/projects/{p}/services"),
        &[],
        Some("{"),
    )
    .await?;
    assert_eq!(broken.status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn an_update_needs_a_fresh_etag_and_keeps_the_order_of_checks() -> TestResult {
    let w = world();
    let p = project(&w, "shop").await?;
    let made = register(&w, &p, json!({"name":"orders","tags":{"a":"1"}})).await?;
    let id = made.body["id"].as_str().ok_or("id")?.to_owned();
    let etag = made.etag.clone().ok_or("etag")?;
    let path = format!("/services/{id}");
    let patch = |headers: Vec<(&'static str, String)>, body: &'static str, who: &str| {
        let headers: Vec<(String, String)> = headers
            .into_iter()
            .map(|(n, v)| (n.to_owned(), v))
            .collect();
        let (app, path) = (app(&w, who, Role::User), path.clone());
        async move {
            let pairs: Vec<(&str, &str)> = headers
                .iter()
                .map(|(n, v)| (n.as_str(), v.as_str()))
                .collect();
            send(app, "PATCH", &path, &pairs, Some(body)).await
        }
    };
    assert_eq!(
        patch(vec![], r#"{"archived":true}"#, ACME).await?.status,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        patch(
            vec![("if-match", "W/\"1\"".into())],
            r#"{"archived":true}"#,
            ACME
        )
        .await?
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        patch(
            vec![("if-match", "\"1\"".into())],
            r#"{"archived":true}"#,
            ACME
        )
        .await?
        .status,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        patch(
            vec![("if-match", etag.clone())],
            r#"{"archived":true}"#,
            OTHER
        )
        .await?
        .status,
        StatusCode::NOT_FOUND
    );
    let bad = patch(
        vec![("if-match", etag.clone())],
        r#"{"tags":{"Bad":""}}"#,
        ACME,
    )
    .await?;
    assert_eq!(
        (bad.status, pointers(&bad)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            vec!["/tags/Bad".to_owned()]
        )
    );
    let empty = patch(vec![("if-match", etag.clone())], "{}", ACME).await?;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let name = patch(
        vec![("if-match", etag.clone())],
        r#"{"name":"renamed"}"#,
        ACME,
    )
    .await?;
    assert_eq!(name.status, StatusCode::UNPROCESSABLE_ENTITY);
    let ok = patch(
        vec![("if-match", etag.clone())],
        r#"{"tags":{"b":"2"},"description":"d"}"#,
        ACME,
    )
    .await?;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.body["tags"], json!({"b":"2"}));
    assert_ne!(ok.etag.as_deref(), Some(etag.as_str()));
    assert_eq!(
        patch(vec![("if-match", etag)], r#"{"archived":true}"#, ACME)
            .await?
            .status,
        StatusCode::PRECONDITION_FAILED
    );
    Ok(())
}

#[tokio::test]
async fn an_unknown_or_foreign_project_or_service_is_404() -> TestResult {
    let w = world();
    let p = project(&w, "shop").await?;
    let made = register(&w, &p, json!({"name":"orders"})).await?;
    let id = made.body["id"].as_str().ok_or("id")?.to_owned();
    for path in [
        "/projects/not-an-id/services".to_owned(),
        "/projects/00000000-0000-4000-8000-0000000000ff/services".to_owned(),
        format!("/projects/{p}/services"),
        "/services/nope".to_owned(),
        format!("/services/{id}"),
    ] {
        let reply = send(app(&w, OTHER, Role::User), "GET", &path, &[], None).await?;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
    let reply = send(
        app(&w, OTHER, Role::User),
        "POST",
        &format!("/projects/{p}/services"),
        &[],
        Some(r#"{"name":"x"}"#),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn req_svc_003_services_are_listed_filtered_paged_and_archived_ones_hidden() -> TestResult {
    let w = world();
    let p = project(&w, "shop").await?;
    for (name, team) in [
        ("orders", "checkout"),
        ("order-history", "data"),
        ("cart", "checkout"),
    ] {
        register(&w, &p, json!({"name":name,"tags":{"team":team}})).await?;
    }
    let list = |query: String| {
        let (app, path) = (
            app(&w, ACME, Role::Viewer),
            format!("/projects/{p}/services{query}"),
        );
        async move { send(app, "GET", &path, &[], None).await }
    };
    for (query, expected) in [
        ("?q=ORDER", vec!["order-history", "orders"]),
        ("?name=orders", vec!["orders"]),
        ("?tag=team:checkout", vec!["cart", "orders"]),
        ("?tag=team", vec!["cart", "order-history", "orders"]),
        ("?tag=team:checkout&tag=team:data", vec![]),
        ("?sort=-name", vec!["orders", "order-history", "cart"]),
    ] {
        let reply = list(query.to_owned()).await?;
        assert_eq!(reply.status, StatusCode::OK, "{query}");
        assert_eq!(names(&reply), expected, "{query}");
    }
    let first = list("?limit=2".to_owned()).await?;
    assert_eq!(names(&first), ["cart", "order-history"]);
    let cursor = first.body["nextCursor"]
        .as_str()
        .ok_or("cursor")?
        .to_owned();
    let second = list(format!("?limit=2&cursor={cursor}")).await?;
    assert_eq!(names(&second), ["orders"]);
    assert!(second.body.get("nextCursor").is_none());
    for bad in [
        "?tag=Team",
        "?tag=a&tag=b&tag=c&tag=d&tag=e&tag=f&tag=g&tag=h&tag=i&tag=j&tag=k",
        "?sort=bogus",
        "?cursor=garbage",
        "?nope=1",
    ] {
        assert_eq!(
            list(bad.to_owned()).await?.status,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    // archive one: it leaves the list
    let cart = names(&list("?name=cart".to_owned()).await?);
    assert_eq!(cart, ["cart"]);
    let id = list("?name=cart".to_owned()).await?.body["items"][0]["id"]
        .as_str()
        .ok_or("id")?
        .to_owned();
    let etag = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/services/{id}"),
        &[],
        None,
    )
    .await?
    .etag
    .ok_or("etag")?;
    let done = send(
        app(&w, ACME, Role::User),
        "PATCH",
        &format!("/services/{id}"),
        &[("if-match", &etag)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(
        names(&list(String::new()).await?),
        ["order-history", "orders"]
    );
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

/// The tenant limit on services (task T1.15): at the limit the next one is 429
/// and the problem names the limit; a project is still allowed.
#[tokio::test]
async fn a_service_beyond_the_tenant_limit_is_429_and_names_the_limit() -> TestResult {
    let mut w = world();
    let quotas = Quotas::new(
        Arc::new(Used(2)),
        QuotaLimits {
            services: 2,
            ..QuotaLimits::default()
        },
    );
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    w.projects = Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet)));
    w.services =
        Arc::new(Services::new(store, clock, Arc::new(Quiet)).with_quotas(Arc::new(quotas)));
    let id = project(&w, "P").await?;
    let reply = register(&w, &id, json!({"name": "one too many"})).await?;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        reply.body["type"],
        "https://tracersaurus.dev/problems/quota-exceeded"
    );
    assert!(
        reply.body["detail"]
            .as_str()
            .is_some_and(|d| d.contains("services") && d.contains('2')),
        "{}",
        reply.body
    );
    Ok(())
}
