//! HTTP behavior of the release train operations (REQ-TRN-001 to 016): statuses,
//! members, milestones, the timeline range and the roles.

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
    Authentication, Limits, Metrics, TrainApi, project_routes, router_observed, service_routes,
    stage_event_routes, stage_routes, train_routes, v1_with_mcp, version_routes,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    services::Services,
    stage_events::StageEvents,
    stages::Stages,
    testing::InMemoryProjects,
    trains::Trains,
    versions::Versions,
};
use tracersaurus_domain::{Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";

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
    stages: Arc<Stages>,
    events: Arc<StageEvents>,
    trains: Arc<Trains>,
    store: Arc<InMemoryProjects>,
}

/// The clock stands on 2027-01-15.
fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
    ));
    World {
        projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        services: Arc::new(Services::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        versions: Arc::new(Versions::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        stages: Arc::new(Stages::new(store.clone(), clock.clone(), Arc::new(Quiet))),
        events: Arc::new(StageEvents::new(
            store.clone(),
            clock.clone(),
            Arc::new(Quiet),
        )),
        trains: Arc::new(Trains::new(
            store.clone(),
            store.clone(),
            clock,
            Arc::new(Quiet),
        )),
        store,
    }
}

fn app(w: &World, role: Role) -> Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Train Engineer".to_owned(),
        role,
        api_key_id: None,
    };
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(
            Authentication::Dev(Box::new(context)),
            project_routes(w.projects.clone())
                .merge(service_routes(w.services.clone()))
                .merge(version_routes(w.versions.clone(), w.events.clone()))
                .merge(stage_routes(w.stages.clone()))
                .merge(stage_event_routes(w.events.clone()))
                .merge(train_routes(TrainApi {
                    trains: w.trains.clone(),
                    versions: w.versions.clone(),
                    events: w.events.clone(),
                })),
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
    w: &World,
    role: Role,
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
    let response = app(w, role)
        .oneshot(request.body(Body::from(body.unwrap_or_default().to_owned()))?)
        .await?;
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (status, etag, location) = (response.status(), header("etag"), header("location"));
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok(Reply {
        status,
        etag,
        location,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    })
}

async fn user(
    w: &World,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(w, Role::User, method, path, &[], body).await
}

fn text(value: &Value) -> Result<String, Box<dyn std::error::Error>> {
    Ok(value.as_str().ok_or("not a string")?.to_owned())
}

/// A project with a train "R1" (2027-01-01 to 2027-03-31).
async fn train(w: &World) -> Result<(String, String), Box<dyn std::error::Error>> {
    let project = user(w, "POST", "/projects", Some(r#"{"name":"shop"}"#)).await?;
    let project = text(&project.body["id"])?;
    let made = user(
        w,
        "PUT",
        &format!("/projects/{project}/trains/R1"),
        Some(r#"{"startDate":"2027-01-01","endDate":"2027-03-31"}"#),
    )
    .await?;
    assert_eq!(made.status, StatusCode::CREATED);
    Ok((project, text(&made.body["id"])?))
}

async fn mcp(w: &World, role: Role, message: Value) -> Result<Value, Box<dyn std::error::Error>> {
    let response = app(w, role)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(message.to_string()))?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok(serde_json::from_slice(&bytes)?)
}

fn delete_milestone_call(train: &str, name: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":1, "method":"tools/call", "params":{
        "name":"delete_milestone", "arguments":{"trainId":train, "name":name}
    }})
}

/// #255: field errors reach the assistant.
#[tokio::test]
async fn mcp_tool_errors_list_the_field_errors() -> TestResult {
    let w = world();
    let (project, _) = train(&w).await?;
    let answer = mcp(
        &w,
        Role::User,
        json!({"jsonrpc":"2.0", "id":1, "method":"tools/call", "params": {
            "name": "put_train",
            "arguments": {"projectId": project, "name": "R2",
                "body": {"startDate": "2027-02-02", "endDate": "2027-02-01"}}
        }}),
    )
    .await?;
    let problem = &answer["result"]["structuredContent"]["problem"];
    assert_eq!(problem["status"], 422, "{answer}");
    assert!(problem["errors"][0]["pointer"].is_string(), "{answer}");
    Ok(())
}

/// #254: the MCP tools refuse a NUL as REST does.
#[tokio::test]
async fn mcp_tools_refuse_a_nul_character() -> TestResult {
    let w = world();
    let (project, _) = train(&w).await?;
    for (name, arguments, status) in [
        ("list_projects", json!({"q": "a\u{0}b"}), 400),
        (
            "put_train",
            json!({"projectId": project, "name": "a\u{0}b",
                "body": {"startDate": "2027-02-01", "endDate": "2027-02-02"}}),
            422,
        ),
        (
            "put_train",
            json!({"projectId": project, "name": "R2", "body": {"description": "a\u{0}b",
                "startDate": "2027-02-01", "endDate": "2027-02-02"}}),
            422,
        ),
    ] {
        let call = json!({"jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params": {"name": name, "arguments": arguments}});
        let answer = mcp(&w, Role::User, call).await?;
        assert_eq!(
            answer["result"]["structuredContent"]["status"], status,
            "{name}: {answer}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn mcp_deletes_milestones_with_rest_roles_and_errors() -> TestResult {
    let w = world();
    let (_, id) = train(&w).await?;
    let base = format!("/trains/{id}/milestones");
    let list = json!({"jsonrpc":"2.0", "id":1, "method":"tools/list"});
    let user_tools = mcp(&w, Role::User, list.clone()).await?;
    let tool = user_tools["result"]["tools"]
        .as_array()
        .and_then(|tools| tools.iter().find(|t| t["name"] == "delete_milestone"))
        .ok_or("delete_milestone not offered")?;
    assert_eq!(tool["annotations"]["destructiveHint"], true);
    assert_eq!(tool["annotations"]["readOnlyHint"], false);
    assert_eq!(tool["inputSchema"]["required"], json!(["trainId", "name"]));
    let viewer_tools = mcp(&w, Role::Viewer, list).await?;
    assert!(
        !viewer_tools["result"]["tools"]
            .as_array()
            .ok_or("viewer tools")?
            .iter()
            .any(|t| t["name"] == "delete_milestone")
    );

    for (name, encoded) in [
        ("Code freeze", "Code%20freeze"),
        ("a/b%#?", "a%2Fb%25%23%3F"),
    ] {
        let made = user(
            &w,
            "PUT",
            &format!("{base}/{encoded}"),
            Some(r#"{"plannedDate":"2027-03-01"}"#),
        )
        .await?;
        assert_eq!(made.status, StatusCode::CREATED);
        let denied = mcp(&w, Role::Viewer, delete_milestone_call(&id, name)).await?;
        assert_eq!(denied["error"]["code"], -32003);
        assert_eq!(denied["error"]["data"]["status"], 403);
        let listed = user(&w, "GET", &base, None).await?;
        assert!(
            listed.body["items"]
                .as_array()
                .ok_or("items")?
                .iter()
                .any(|m| m["name"] == name)
        );
        let deleted = mcp(&w, Role::User, delete_milestone_call(&id, name)).await?;
        assert_eq!(
            deleted["result"]["structuredContent"],
            json!({"status":204,"data":null})
        );
        let repeated = mcp(&w, Role::User, delete_milestone_call(&id, name)).await?;
        assert_eq!(repeated["result"]["structuredContent"]["status"], 404);
    }

    user(
        &w,
        "PUT",
        &format!("{base}/Freeze"),
        Some(r#"{"plannedDate":"2027-03-01"}"#),
    )
    .await?;
    let etag = user(&w, "GET", &format!("/trains/{id}"), None)
        .await?
        .etag
        .ok_or("etag")?;
    let archived = send(
        &w,
        Role::User,
        "PATCH",
        &format!("/trains/{id}"),
        &[("if-match", &etag)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(archived.status, StatusCode::OK);
    let blocked = mcp(&w, Role::User, delete_milestone_call(&id, "Freeze")).await?;
    assert_eq!(blocked["result"]["structuredContent"]["status"], 409);
    let listed = user(&w, "GET", &base, None).await?;
    assert!(
        listed.body["items"]
            .as_array()
            .ok_or("items")?
            .iter()
            .any(|m| m["name"] == "Freeze")
    );
    Ok(())
}

async fn version(
    w: &World,
    project: &str,
    service: &str,
    version: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let found = user(w, "GET", &format!("/projects/{project}/services"), None).await?;
    let existing = found.body["items"]
        .as_array()
        .and_then(|items| items.iter().find(|s| s["name"] == service))
        .map(|s| text(&s["id"]));
    let service = match existing {
        Some(id) => id?,
        None => {
            let made = user(
                w,
                "POST",
                &format!("/projects/{project}/services"),
                Some(&json!({"name": service}).to_string()),
            )
            .await?;
            text(&made.body["id"])?
        }
    };
    let made = user(
        w,
        "PUT",
        &format!("/services/{service}/versions/{version}"),
        Some("{}"),
    )
    .await?;
    text(&made.body["id"])
}

#[tokio::test]
async fn a_train_is_created_then_unchanged_and_changed_with_its_etag() -> TestResult {
    let w = world();
    let (project, id) = train(&w).await?;
    let path = format!("/projects/{project}/trains/R1");
    let again = user(
        &w,
        "PUT",
        &path,
        Some(r#"{"startDate":"2027-01-01","endDate":"2027-03-31"}"#),
    )
    .await?;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.body["id"], json!(id));
    let one = user(&w, "GET", &format!("/trains/{id}"), None).await?;
    assert_eq!(one.status, StatusCode::OK);
    let etag = one.etag.ok_or("etag")?;
    let missing = user(
        &w,
        "PATCH",
        &format!("/trains/{id}"),
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(missing.status, StatusCode::PRECONDITION_REQUIRED);
    let stale = send(
        &w,
        Role::User,
        "PATCH",
        &format!("/trains/{id}"),
        &[("if-match", "\"1\"")],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    let done = send(
        &w,
        Role::User,
        "PATCH",
        &format!("/trains/{id}"),
        &[("if-match", &etag)],
        Some(r#"{"archived":true}"#),
    )
    .await?;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(done.body["archived"], json!(true));
    Ok(())
}

#[tokio::test]
async fn a_new_train_has_a_location_and_a_bad_range_is_422() -> TestResult {
    let w = world();
    let (project, id) = train(&w).await?;
    let list = user(&w, "GET", &format!("/projects/{project}/trains"), None).await?;
    assert_eq!(list.body["items"][0]["name"], "R1");
    let made = user(
        &w,
        "PUT",
        &format!("/projects/{project}/trains/R2"),
        Some(r#"{"startDate":"2027-01-01","endDate":"2027-01-31"}"#),
    )
    .await?;
    assert_eq!(made.status, StatusCode::CREATED);
    assert_eq!(
        made.location,
        Some(format!("/api/v1/trains/{}", text(&made.body["id"])?))
    );
    assert_ne!(made.body["id"], json!(id));
    let bad = user(
        &w,
        "PUT",
        &format!("/projects/{project}/trains/R3"),
        Some(r#"{"startDate":"2027-02-01","endDate":"2027-01-01"}"#),
    )
    .await?;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}

/// #265: a list reads its items together, not one by one.
#[tokio::test]
async fn lists_of_versions_and_members_do_not_read_item_by_item() -> TestResult {
    let w = world();
    let (project, id) = train(&w).await?;
    for service in ["orders", "cart", "billing"] {
        let v = version(&w, &project, service, "1.0.0").await?;
        user(&w, "PUT", &format!("/trains/{id}/members/{v}"), None).await?;
    }
    let found = user(&w, "GET", &format!("/projects/{project}/services"), None).await?;
    let service = text(&found.body["items"][0]["id"])?;

    for path in [
        format!("/trains/{id}/members"),
        format!("/services/{service}/versions"),
    ] {
        let before = w.store.single_reads();
        let listed = user(&w, "GET", &path, None).await?;
        assert_eq!(listed.status, StatusCode::OK, "{path}");
        assert!(listed.body["items"][0]["stages"].is_array(), "{path}");
        assert_eq!(w.store.single_reads() - before, 0, "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn a_train_has_one_version_per_service() -> TestResult {
    let w = world();
    let (project, id) = train(&w).await?;
    let v1 = version(&w, &project, "orders", "1.0.0").await?;
    let v2 = version(&w, &project, "orders", "2.0.0").await?;
    let added = user(&w, "PUT", &format!("/trains/{id}/members/{v1}"), None).await?;
    assert_eq!(added.status, StatusCode::CREATED);
    let again = user(&w, "PUT", &format!("/trains/{id}/members/{v1}"), None).await?;
    assert_eq!(again.status, StatusCode::OK);
    let clash = user(&w, "PUT", &format!("/trains/{id}/members/{v2}"), None).await?;
    assert_eq!(clash.status, StatusCode::CONFLICT);
    let members = user(&w, "GET", &format!("/trains/{id}/members"), None).await?;
    assert_eq!(members.body["items"].as_array().map(Vec::len), Some(1));
    let of = user(&w, "GET", &format!("/service-versions/{v1}/trains"), None).await?;
    assert_eq!(of.body["items"][0]["name"], "R1");
    let gone = user(&w, "DELETE", &format!("/trains/{id}/members/{v1}"), None).await?;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let gone = user(&w, "DELETE", &format!("/trains/{id}/members/{v1}"), None).await?;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn mcp_removes_train_members_with_rest_roles_and_errors() -> TestResult {
    let w = world();
    let (project, id) = train(&w).await?;
    let v1 = version(&w, &project, "orders", "1.0.0").await?;
    let added = user(&w, "PUT", &format!("/trains/{id}/members/{v1}"), None).await?;
    assert_eq!(added.status, StatusCode::CREATED);
    let call = json!({"jsonrpc":"2.0", "id":1, "method":"tools/call", "params":{
        "name":"remove_train_member", "arguments":{"trainId":id, "serviceVersionId":v1}
    }});
    let list = json!({"jsonrpc":"2.0", "id":1, "method":"tools/list"});
    let user_tools = mcp(&w, Role::User, list.clone()).await?;
    let tool = user_tools["result"]["tools"]
        .as_array()
        .and_then(|tools| tools.iter().find(|t| t["name"] == "remove_train_member"))
        .ok_or("remove_train_member not offered")?;
    assert_eq!(tool["annotations"]["destructiveHint"], true);
    assert_eq!(
        tool["inputSchema"]["required"],
        json!(["trainId", "serviceVersionId"])
    );
    let viewer_tools = mcp(&w, Role::Viewer, list).await?;
    assert!(
        !viewer_tools["result"]["tools"]
            .as_array()
            .ok_or("viewer tools")?
            .iter()
            .any(|t| t["name"] == "remove_train_member")
    );

    let denied = mcp(&w, Role::Viewer, call.clone()).await?;
    assert_eq!(denied["error"]["code"], -32003);
    assert_eq!(denied["error"]["data"]["status"], 403);
    let members = user(&w, "GET", &format!("/trains/{id}/members"), None).await?;
    assert_eq!(members.body["items"].as_array().map(Vec::len), Some(1));

    let removed = mcp(&w, Role::User, call.clone()).await?;
    assert_eq!(
        removed["result"]["structuredContent"],
        json!({"status":204,"data":null})
    );
    let members = user(&w, "GET", &format!("/trains/{id}/members"), None).await?;
    assert_eq!(members.body["items"].as_array().map(Vec::len), Some(0));
    let repeated = mcp(&w, Role::User, call).await?;
    assert_eq!(repeated["result"]["structuredContent"]["status"], 404);
    Ok(())
}

#[tokio::test]
async fn milestones_are_open_late_or_reached_and_a_change_needs_a_reason() -> TestResult {
    let w = world();
    let (_, id) = train(&w).await?;
    let base = format!("/trains/{id}/milestones");
    let late = user(
        &w,
        "PUT",
        &format!("{base}/Freeze"),
        Some(r#"{"kind":"freeze","plannedDate":"2027-01-10"}"#),
    )
    .await?;
    assert_eq!(late.status, StatusCode::CREATED);
    assert_eq!(late.body["state"], "open");
    assert_eq!(late.body["late"], json!(true));
    let future = user(
        &w,
        "PUT",
        &format!("{base}/Go-Live"),
        Some(r#"{"plannedDate":"2027-03-01"}"#),
    )
    .await?;
    assert_eq!(future.body["late"], json!(false));
    let reached = user(
        &w,
        "POST",
        &format!("{base}/Freeze/reached"),
        Some(r#"{"reachedAt":"2027-01-12T10:00:00Z"}"#),
    )
    .await?;
    assert_eq!(reached.status, StatusCode::OK);
    assert_eq!(reached.body["state"], "reached");
    // reached two days after the plan: still late (REQ-TRN-010)
    assert_eq!(reached.body["late"], json!(true));
    let change = user(
        &w,
        "POST",
        &format!("{base}/Freeze/reached"),
        Some(r#"{"reachedAt":"2027-01-13T10:00:00Z"}"#),
    )
    .await?;
    assert_eq!(change.status, StatusCode::UNPROCESSABLE_ENTITY);
    let with_reason = user(
        &w,
        "POST",
        &format!("{base}/Freeze/reached"),
        Some(r#"{"reachedAt":"2027-01-13T10:00:00Z","reason":"wrong clock"}"#),
    )
    .await?;
    assert_eq!(with_reason.status, StatusCode::OK);
    let listed = user(&w, "GET", &base, None).await?;
    assert_eq!(listed.body["items"].as_array().map(Vec::len), Some(2));
    let gone = user(&w, "DELETE", &format!("{base}/Go-Live"), None).await?;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    Ok(())
}

#[tokio::test]
async fn the_timeline_needs_a_range_within_the_limit() -> TestResult {
    let w = world();
    let (_, id) = train(&w).await?;
    user(
        &w,
        "PUT",
        &format!("/trains/{id}/milestones/Freeze"),
        Some(r#"{"plannedDate":"2027-02-01"}"#),
    )
    .await?;
    let ok = user(&w, "GET", "/timeline?from=2027-01-01&to=2027-06-30", None).await?;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.body["items"][0]["train"]["name"], "R1");
    assert_eq!(ok.body["items"][0]["milestones"][0]["name"], "Freeze");
    assert_eq!(ok.body["truncated"], json!(false));
    let none = user(&w, "GET", "/timeline?from=2028-01-01&to=2028-02-01", None).await?;
    assert_eq!(none.body["items"], json!([]));
    let missing = user(&w, "GET", "/timeline?from=2027-01-01", None).await?;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
    let wide = user(&w, "GET", "/timeline?from=2027-01-01&to=2029-01-01", None).await?;
    assert_eq!(wide.status, StatusCode::UNPROCESSABLE_ENTITY);
    // #262: the message names the limit that applies.
    assert_eq!(
        wide.body["errors"][0]["message"],
        "must not be before from, and the range is at most 400 days"
    );
    Ok(())
}

#[tokio::test]
async fn a_viewer_reads_but_does_not_write() -> TestResult {
    let w = world();
    let (project, id) = train(&w).await?;
    for path in [
        format!("/projects/{project}/trains"),
        format!("/trains/{id}"),
        format!("/trains/{id}/milestones"),
        "/timeline?from=2027-01-01&to=2027-06-30".to_owned(),
    ] {
        let read = send(&w, Role::Viewer, "GET", &path, &[], None).await?;
        assert_eq!(read.status, StatusCode::OK, "{path}");
    }
    let write = send(
        &w,
        Role::Viewer,
        "PUT",
        &format!("/projects/{project}/trains/R9"),
        &[],
        Some(r#"{"startDate":"2027-01-01","endDate":"2027-01-31"}"#),
    )
    .await?;
    assert_eq!(write.status, StatusCode::FORBIDDEN);
    let list = user(&w, "GET", &format!("/projects/{project}/trains"), None).await?;
    assert_eq!(list.body["items"].as_array().map(Vec::len), Some(1));
    Ok(())
}
