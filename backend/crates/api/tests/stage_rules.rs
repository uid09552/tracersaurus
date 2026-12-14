//! HTTP behavior of the stage-rule operations (REQ-SVC-005, REQ-SVC-006): statuses,
//! the ETag, the order of the If-Match checks and the problem bodies.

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
    Authentication, Limits, Metrics, project_routes, router_observed, service_routes, stage_routes,
    stage_rule_routes, v1,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    services::Services,
    stage_rules::StageRules,
    stages::Stages,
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
    stages: Arc<Stages>,
    rules: Arc<StageRules>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    World {
        projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        services: Arc::new(Services::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        stages: Arc::new(Stages::new(store.clone(), clock, Arc::new(Quiet))),
        rules: Arc::new(StageRules::new(store, Arc::new(Quiet))),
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
                .merge(stage_routes(w.stages.clone()))
                .merge(stage_rule_routes(w.rules.clone())),
        ),
        Arc::new(Metrics::new()),
    )
}

struct Reply {
    status: StatusCode,
    etag: Option<String>,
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
        let etag = header("etag");
        let bytes = response.into_body().collect().await?.to_bytes();
        Ok(Reply {
            status,
            etag,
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

/// A project with its default stages and a service; returns the service ID and the stage IDs in order.
async fn seed(w: &World, name: &str) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let p = project(w, name).await?;
    let made = send(
        app(w, ACME, Role::User),
        "POST",
        &format!("/projects/{p}/services"),
        &[],
        Some(r#"{"name":"orders"}"#),
    )
    .await?;
    let stages = send(
        app(w, ACME, Role::Viewer),
        "GET",
        &format!("/projects/{p}/stages"),
        &[],
        None,
    )
    .await?;
    let ids = stages.body["items"]
        .as_array()
        .ok_or("stages")?
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    Ok((
        made.body["id"].as_str().ok_or("service id")?.to_owned(),
        ids,
    ))
}

fn rules_of(reply: &Reply) -> Vec<(String, String)> {
    reply.body["items"]
        .as_array()
        .map(|l| {
            l.iter()
                .map(|r| {
                    (
                        r["stageId"].as_str().unwrap_or("").to_owned(),
                        r["requirement"].as_str().unwrap_or("").to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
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

async fn put(
    w: &World,
    who: &str,
    role: Role,
    service: &str,
    etag: Option<&str>,
    body: &str,
) -> Result<Reply, Box<dyn std::error::Error>> {
    let headers: Vec<(&str, &str)> = etag.map(|e| ("if-match", e)).into_iter().collect();
    send(
        app(w, who, role),
        "PUT",
        &format!("/services/{service}/stage-rules"),
        &headers,
        Some(body),
    )
    .await
}

#[tokio::test]
async fn req_svc_005_a_stage_without_a_rule_is_optional() -> TestResult {
    let w = world();
    let (service, stages) = seed(&w, "shop").await?;
    let got = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/services/{service}/stage-rules"),
        &[],
        None,
    )
    .await?;
    assert_eq!(got.status, StatusCode::OK);
    assert_eq!(got.etag.as_deref(), Some("\"0\""));
    let expected: Vec<(String, String)> = stages
        .iter()
        .map(|s| (s.clone(), "optional".to_owned()))
        .collect();
    assert_eq!(rules_of(&got), expected);
    assert_eq!(expected.len(), 3);
    Ok(())
}

#[tokio::test]
async fn req_svc_006_rules_are_replaced_as_a_whole() -> TestResult {
    let w = world();
    let (service, stages) = seed(&w, "shop").await?;
    let body = json!({"items":[{"stageId":stages[2],"requirement":"mandatory"}]}).to_string();
    let set = put(&w, ACME, Role::User, &service, Some("\"0\""), &body).await?;
    assert_eq!(set.status, StatusCode::OK);
    assert_eq!(set.etag.as_deref(), Some("\"1\""));
    assert_eq!(
        rules_of(&set),
        [
            (stages[0].clone(), "optional".into()),
            (stages[1].clone(), "optional".into()),
            (stages[2].clone(), "mandatory".into())
        ]
    );
    let body = json!({"items":[{"stageId":stages[1],"requirement":"mandatory"}]}).to_string();
    let again = put(&w, ACME, Role::User, &service, Some("\"1\""), &body).await?;
    assert_eq!(rules_of(&again)[1], (stages[1].clone(), "mandatory".into()));
    assert_eq!(rules_of(&again)[2], (stages[2].clone(), "optional".into()));
    let got = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/services/{service}/stage-rules"),
        &[],
        None,
    )
    .await?;
    assert_eq!((got.etag, got.body), (again.etag, again.body));
    Ok(())
}

#[tokio::test]
async fn only_a_user_may_set_rules_and_the_etag_checks_run_in_order() -> TestResult {
    let w = world();
    let (service, stages) = seed(&w, "shop").await?;
    let ok = json!({"items":[{"stageId":stages[0],"requirement":"mandatory"}]}).to_string();
    assert_eq!(
        put(&w, ACME, Role::Viewer, &service, Some("\"0\""), &ok)
            .await?
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        put(&w, OTHER, Role::User, &service, Some("\"0\""), &ok)
            .await?
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        put(&w, ACME, Role::User, &service, None, &ok).await?.status,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        put(&w, ACME, Role::User, &service, Some("*"), &ok)
            .await?
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        put(&w, ACME, Role::User, &service, Some("\"9\""), &ok)
            .await?
            .status,
        StatusCode::PRECONDITION_FAILED
    );
    let unchanged = send(
        app(&w, ACME, Role::Viewer),
        "GET",
        &format!("/services/{service}/stage-rules"),
        &[],
        None,
    )
    .await?;
    assert_eq!(unchanged.etag.as_deref(), Some("\"0\""));
    Ok(())
}

#[tokio::test]
async fn req_svc_006_bad_bodies_are_422_with_their_field() -> TestResult {
    let w = world();
    let (service, stages) = seed(&w, "shop").await?;
    let (_, other_stages) = seed(&w, "billing").await?;
    let unknown = "00000000-0000-4000-8000-0000000000ff";
    for (body, pointer) in [
        (
            json!({"items":[{"stageId":other_stages[0],"requirement":"mandatory"}]}),
            "/items/0/stageId",
        ),
        (
            json!({"items":[{"stageId":unknown,"requirement":"mandatory"}]}),
            "/items/0/stageId",
        ),
        (
            json!({"items":[{"stageId":"x","requirement":"mandatory"}]}),
            "/items/0/stageId",
        ),
        (
            json!({"items":[{"stageId":stages[0],"requirement":"mandatory"},{"stageId":stages[0],"requirement":"optional"}]}),
            "/items/1/stageId",
        ),
        (
            json!({"items":[{"stageId":stages[0],"requirement":"required"}]}),
            "",
        ),
        (json!({"items":[{"stageId":stages[0]}]}), ""),
        (json!({"items":[],"extra":1}), "/extra"),
        (json!({}), ""),
    ] {
        let reply = put(
            &w,
            ACME,
            Role::User,
            &service,
            Some("\"0\""),
            &body.to_string(),
        )
        .await?;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(pointers(&reply), [pointer], "{body}");
    }
    let broken = put(&w, ACME, Role::User, &service, Some("\"0\""), "{").await?;
    assert_eq!(broken.status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn an_unknown_or_foreign_service_is_404() -> TestResult {
    let w = world();
    let (service, _) = seed(&w, "shop").await?;
    for id in [
        service.as_str(),
        "nope",
        "00000000-0000-4000-8000-0000000000ff",
    ] {
        let who = if id == service { OTHER } else { ACME };
        let reply = send(
            app(&w, who, Role::User),
            "GET",
            &format!("/services/{id}/stage-rules"),
            &[],
            None,
        )
        .await?;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{id}");
    }
    Ok(())
}
