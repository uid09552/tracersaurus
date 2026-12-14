//! HTTP behavior of the stage operations (REQ-STAGE-001 to 007).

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
    Authentication, Limits, Metrics, project_routes, router_observed, stage_routes, v1,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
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
    stages: Arc<Stages>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
    ));
    World {
        projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        stages: Arc::new(Stages::new(store, clock, Arc::new(Quiet))),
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
            project_routes(w.projects.clone()).merge(stage_routes(w.stages.clone())),
        ),
        Arc::new(Metrics::new()),
    )
}

struct Reply {
    status: StatusCode,
    location: Option<String>,
    body: Value,
}

fn send(
    app: Router,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> impl std::future::Future<Output = Result<Reply, Box<dyn std::error::Error>>> + use<> {
    let (method, path) = (method.to_owned(), path.to_owned());
    async move {
        let mut request = Request::builder()
            .method(method.as_str())
            .uri(format!("/api/v1{path}"));
        if body.is_some() {
            request = request.header("content-type", "application/json");
        }
        let payload = body.map(|b| b.to_string()).unwrap_or_default();
        let response = app.oneshot(request.body(Body::from(payload))?).await?;
        let status = response.status();
        let location = response
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = response.into_body().collect().await?.to_bytes();
        Ok(Reply {
            status,
            location,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        })
    }
}

async fn new_project(w: &World) -> Result<String, Box<dyn std::error::Error>> {
    let made = send(
        app(w, ACME, Role::User),
        "POST",
        "/projects",
        Some(json!({"name": "shop"})),
    )
    .await?;
    Ok(made.body["id"].as_str().ok_or("id")?.to_owned())
}

async fn stages(
    w: &World,
    project: &str,
    query: &str,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(w, ACME, Role::Viewer),
        "GET",
        &format!("/projects/{project}/stages{query}"),
        None,
    )
    .await
}

fn names(reply: &Reply) -> Vec<String> {
    reply.body["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn id_of(reply: &Reply, index: usize) -> String {
    reply.body["items"][index]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn req_stage_001_stages_are_listed_in_order() -> TestResult {
    let w = world();
    let p = new_project(&w).await?;
    let reply = stages(&w, &p, "").await?;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(names(&reply), ["dev", "qa", "prod"]);
    let prod = &reply.body["items"][2];
    assert_eq!(
        (prod["position"].as_i64(), prod["releaseOfRecord"].as_bool()),
        (Some(2), Some(true))
    );
    assert_eq!(prod["projectId"], p);
    assert_eq!(prod["archived"], false);
    assert_eq!(prod["audit"]["createdBy"]["displayName"], "Release Manager");
    assert_eq!(prod["audit"]["createdAt"], "2027-01-15T08:00:00Z");
    assert_eq!(
        stages(&w, &p, "?includeArchived=maybe").await?.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        stages(&w, &p, "?colour=red").await?.status,
        StatusCode::BAD_REQUEST
    );
    Ok(())
}

#[tokio::test]
async fn req_stage_002_a_stage_is_added_with_location_and_rules() -> TestResult {
    let w = world();
    let p = new_project(&w).await?;
    let path = format!("/projects/{p}/stages");
    let add = |name: &'static str| {
        send(
            app(&w, ACME, Role::User),
            "POST",
            &path,
            Some(json!({"name": name})),
        )
    };
    let made = add("canary").await?;
    assert_eq!(made.status, StatusCode::CREATED);
    let id = made.body["id"].as_str().ok_or("id")?;
    assert_eq!(
        made.location.as_deref(),
        Some(format!("/api/v1/projects/{p}/stages/{id}").as_str())
    );
    assert_eq!(
        (
            made.body["position"].as_i64(),
            made.body["releaseOfRecord"].as_bool()
        ),
        (Some(3), Some(false))
    );
    assert_eq!(add("QA").await?.status, StatusCode::CONFLICT);
    assert_eq!(add(" ").await?.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = send(
        app(&w, ACME, Role::User),
        "POST",
        &path,
        Some(json!({"name": "x", "colour": "red"})),
    )
    .await?;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    let viewer = send(
        app(&w, ACME, Role::Viewer),
        "POST",
        &path,
        Some(json!({"name": "x"})),
    )
    .await?;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);
    for i in 4..20 {
        send(
            app(&w, ACME, Role::User),
            "POST",
            &path,
            Some(json!({"name": format!("s{i}")})),
        )
        .await?;
    }
    assert_eq!(
        add("one-too-many").await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    Ok(())
}

#[tokio::test]
async fn req_stage_003_to_006_update_rename_flag_and_archive() -> TestResult {
    let w = world();
    let p = new_project(&w).await?;
    let list = stages(&w, &p, "").await?;
    let (dev, qa, prod) = (id_of(&list, 0), id_of(&list, 1), id_of(&list, 2));
    let patch = |id: &str, body: Value| {
        send(
            app(&w, ACME, Role::User),
            "PATCH",
            &format!("/projects/{p}/stages/{id}"),
            Some(body),
        )
    };

    let renamed = patch(&qa, json!({"name": "test"})).await?;
    assert_eq!(renamed.status, StatusCode::OK);
    assert_eq!(
        (renamed.body["id"].as_str(), renamed.body["name"].as_str()),
        (Some(qa.as_str()), Some("test"))
    );
    assert!(renamed.body["audit"]["updatedAt"].is_string());
    assert_eq!(
        patch(&qa, json!({"name": "dev"})).await?.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        patch(&qa, json!({})).await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        patch(&qa, json!({"releaseOfRecord": false})).await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        patch(&prod, json!({"archived": true})).await?.status,
        StatusCode::CONFLICT
    );

    let moved = patch(&dev, json!({"releaseOfRecord": true})).await?;
    assert_eq!(moved.body["releaseOfRecord"], true);
    let after = stages(&w, &p, "").await?;
    let flagged: Vec<&str> = after.body["items"]
        .as_array()
        .ok_or("items")?
        .iter()
        .filter(|s| s["releaseOfRecord"] == true)
        .filter_map(|s| s["name"].as_str())
        .collect();
    assert_eq!(flagged, ["dev"]);

    // REQ-STAGE-007: archived stages leave the list unless asked for.
    assert_eq!(
        patch(&prod, json!({"archived": true})).await?.status,
        StatusCode::OK
    );
    assert_eq!(names(&stages(&w, &p, "").await?), ["dev", "test"]);
    assert_eq!(
        names(&stages(&w, &p, "?includeArchived=true").await?),
        ["dev", "test", "prod"]
    );
    let viewer = send(
        app(&w, ACME, Role::Viewer),
        "PATCH",
        &format!("/projects/{p}/stages/{qa}"),
        Some(json!({"name": "x"})),
    )
    .await?;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn req_stage_004_reorder_replaces_the_whole_order() -> TestResult {
    let w = world();
    let p = new_project(&w).await?;
    let list = stages(&w, &p, "").await?;
    let ids: Vec<String> = (0..3).map(|i| id_of(&list, i)).collect();
    let put = |body: Value| {
        send(
            app(&w, ACME, Role::User),
            "PUT",
            &format!("/projects/{p}/stage-order"),
            Some(body),
        )
    };
    let done = put(json!({"stageIds": [ids[2], ids[0], ids[1]]})).await?;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(names(&done), ["prod", "dev", "qa"]);
    assert_eq!(names(&stages(&w, &p, "").await?), ["prod", "dev", "qa"]);
    for bad in [
        json!({"stageIds": [ids[0], ids[1]]}),
        json!({"stageIds": []}),
        json!({"stageIds": ["nope"]}),
        json!({}),
    ] {
        assert_eq!(
            put(bad.clone()).await?.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}"
        );
    }
    let viewer = send(
        app(&w, ACME, Role::Viewer),
        "PUT",
        &format!("/projects/{p}/stage-order"),
        Some(json!({"stageIds": ids})),
    )
    .await?;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn unknown_foreign_and_malformed_ids_are_404() -> TestResult {
    let w = world();
    let p = new_project(&w).await?;
    let stage = id_of(&stages(&w, &p, "").await?, 0);
    let absent = "00000000-0000-4000-8000-0000000000ff";
    let other = |m: &str, path: String, body: Option<Value>| {
        send(app(&w, OTHER, Role::User), m, &path, body)
    };
    assert_eq!(
        other("GET", format!("/projects/{p}/stages"), None)
            .await?
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        other(
            "POST",
            format!("/projects/{p}/stages"),
            Some(json!({"name": "x"}))
        )
        .await?
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        other(
            "PATCH",
            format!("/projects/{p}/stages/{stage}"),
            Some(json!({"name": "x"}))
        )
        .await?
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        other(
            "PUT",
            format!("/projects/{p}/stage-order"),
            Some(json!({"stageIds": [stage]}))
        )
        .await?
        .status,
        StatusCode::NOT_FOUND
    );
    let mine = |m: &str, path: String, body: Option<Value>| {
        send(app(&w, ACME, Role::User), m, &path, body)
    };
    assert_eq!(
        mine("GET", format!("/projects/{absent}/stages"), None)
            .await?
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        mine("GET", "/projects/nope/stages".to_owned(), None)
            .await?
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        mine(
            "PATCH",
            format!("/projects/{p}/stages/{absent}"),
            Some(json!({"name": "x"}))
        )
        .await?
        .status,
        StatusCode::NOT_FOUND
    );
    Ok(())
}
