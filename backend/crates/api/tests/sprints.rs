//! Sprint schedule REST role, tenant, and concurrency checks (REQ-SPR-004).

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, router_observed, sprint_routes, v1_with_mcp,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Actor,
    sprints::{SprintError, SprintRepository, SprintState, Sprints},
};
use tracersaurus_domain::{Role, SprintSchedule, TenantId, TenantName};

const TENANT: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const PROJECT: &str = "11111111-1111-4111-8111-111111111111";
type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Store(Mutex<SprintState>);
struct Quiet;
struct Ready;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}
impl Readiness for Ready {
    fn is_ready(&self) -> Fut<'_, bool> {
        Box::pin(async { true })
    }
}
impl SprintRepository for Store {
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
    ) -> Fut<'a, Result<Option<SprintState>, SprintError>> {
        Box::pin(async move {
            Ok((tenant.as_str() == TENANT && project == PROJECT)
                .then(|| self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()))
        })
    }
    fn replace<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
        revision: Option<i64>,
        schedule: SprintSchedule,
        _: Actor,
    ) -> Fut<'a, Result<SprintState, SprintError>> {
        Box::pin(async move {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if revision != state.revision {
                return Err(SprintError::PreconditionFailed);
            }
            state.revision = Some(state.revision.unwrap_or(0) + 1);
            state.schedule = Some(schedule);
            Ok(state.clone())
        })
    }
}

fn app(service: Arc<Sprints>, tenant: &str, role: Role) -> axum::Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(tenant).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user".into(),
        subject: "subject".into(),
        display_name: "User".into(),
        role,
        api_key_id: None,
    };
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(
            Authentication::Dev(Box::new(context)),
            sprint_routes(service),
        ),
        Arc::new(Metrics::new()),
    )
}

async fn rpc(app: axum::Router, message: Value) -> Result<Value, Box<dyn std::error::Error>> {
    let response = app
        .oneshot(
            Request::post("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(message.to_string()))?,
        )
        .await?;
    Ok(serde_json::from_slice(
        &response.into_body().collect().await?.to_bytes(),
    )?)
}

fn tool(name: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":1, "method":"tools/call", "params":{"name":name, "arguments":arguments}})
}

#[tokio::test]
async fn sprint_mcp_tools_enforce_roles_and_preserve_etag_semantics() -> TestResult {
    let service = Arc::new(Sprints::new(
        Arc::new(Store(Mutex::new(SprintState {
            archived: false,
            schedule: None,
            revision: None,
        }))),
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_799_539_200))),
        Arc::new(Quiet),
    ));
    let viewer = app(service.clone(), TENANT, Role::Viewer);
    let list = rpc(
        viewer.clone(),
        json!({"jsonrpc":"2.0", "id":1, "method":"tools/list"}),
    )
    .await?;
    let names = list["result"]["tools"].as_array().ok_or("tools")?;
    assert!(
        names
            .iter()
            .any(|entry| entry["name"] == "get_sprint_schedule")
    );
    assert!(
        !names
            .iter()
            .any(|entry| entry["name"] == "change_sprint_schedule")
    );
    let read = rpc(
        viewer.clone(),
        tool("get_sprint_schedule", json!({"projectId":PROJECT})),
    )
    .await?;
    let etag = read["result"]["structuredContent"]["etag"]
        .as_str()
        .ok_or("etag")?;
    let create = json!({"action":"create","startDate":"2027-01-06","startNumber":4,"cycleWeeks":3,"months":1});
    let arguments = json!({"projectId":PROJECT,"etag":etag,"body":create});
    let denied = rpc(viewer, tool("change_sprint_schedule", arguments.clone())).await?;
    assert_eq!(denied["error"]["data"]["status"], 403);
    let user = app(service, TENANT, Role::User);
    let created = rpc(
        user.clone(),
        tool("change_sprint_schedule", arguments.clone()),
    )
    .await?;
    assert_eq!(created["result"]["structuredContent"]["status"], 200);
    assert_eq!(
        created["result"]["structuredContent"]["data"]["endExclusive"],
        "2027-02-06"
    );
    let next = created["result"]["structuredContent"]["etag"]
        .as_str()
        .ok_or("new etag")?;
    assert_ne!(next, etag);
    let stale = rpc(user.clone(), tool("change_sprint_schedule", arguments)).await?;
    assert_eq!(stale["result"]["structuredContent"]["status"], 412);
    let adjusted = rpc(
        user.clone(),
        tool(
            "change_sprint_schedule",
            json!({
                "projectId":PROJECT, "etag":next,
                "body":{"action":"adjust","startDate":"2027-01-27","cycleWeeks":2,"months":1}
            }),
        ),
    )
    .await?;
    assert_eq!(adjusted["result"]["structuredContent"]["status"], 200);
    assert_eq!(
        adjusted["result"]["structuredContent"]["data"]["segments"][1]["startNumber"],
        5
    );
    let adjusted_etag = adjusted["result"]["structuredContent"]["etag"]
        .as_str()
        .ok_or("adjusted etag")?;
    let extended = rpc(
        user,
        tool(
            "change_sprint_schedule",
            json!({
                "projectId":PROJECT, "etag":adjusted_etag,
                "body":{"action":"extend","endExclusive":"2027-03-27"}
            }),
        ),
    )
    .await?;
    assert_eq!(extended["result"]["structuredContent"]["status"], 200);
    assert_eq!(
        extended["result"]["structuredContent"]["data"]["endExclusive"],
        "2027-03-27"
    );
    Ok(())
}

#[tokio::test]
async fn sprint_schedule_obeys_roles_etags_and_tenant_isolation() -> TestResult {
    let service = Arc::new(Sprints::new(
        Arc::new(Store(Mutex::new(SprintState {
            archived: false,
            schedule: None,
            revision: None,
        }))),
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_799_539_200))),
        Arc::new(Quiet),
    ));
    let path = format!("/api/v1/projects/{PROJECT}/sprint-schedule");
    let request = Request::get(&path).body(Body::empty())?;
    let read = app(service.clone(), TENANT, Role::Viewer)
        .oneshot(request)
        .await?;
    assert_eq!(read.status(), StatusCode::OK);
    let etag = read
        .headers()
        .get("etag")
        .ok_or("missing ETag")?
        .to_str()?
        .to_owned();
    let body: Value = serde_json::from_slice(&read.into_body().collect().await?.to_bytes())?;
    assert_eq!(body["segments"], serde_json::json!([]));

    let input =
        r#"{"action":"create","startDate":"2027-01-06","startNumber":4,"cycleWeeks":3,"months":1}"#;
    let put = |tag: &str| {
        Request::put(&path)
            .header("content-type", "application/json")
            .header("if-match", tag)
            .body(Body::from(input))
    };
    let denied = app(service.clone(), TENANT, Role::Viewer)
        .oneshot(put(&etag)?)
        .await?;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let created = app(service.clone(), TENANT, Role::User)
        .oneshot(put(&etag)?)
        .await?;
    assert_eq!(created.status(), StatusCode::OK);
    let updated = created
        .headers()
        .get("etag")
        .ok_or("missing updated ETag")?;
    assert_ne!(updated.to_str()?, etag);
    let stale = app(service.clone(), TENANT, Role::User)
        .oneshot(put(&etag)?)
        .await?;
    assert_eq!(stale.status(), StatusCode::PRECONDITION_FAILED);
    let foreign = app(service, OTHER, Role::User).oneshot(put(&etag)?).await?;
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn invalid_sprint_fields_are_reported_together() -> TestResult {
    let service = Arc::new(Sprints::new(
        Arc::new(Store(Mutex::new(SprintState {
            archived: false,
            schedule: None,
            revision: None,
        }))),
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_799_539_200))),
        Arc::new(Quiet),
    ));
    let path = format!("/api/v1/projects/{PROJECT}/sprint-schedule");
    let read = app(service.clone(), TENANT, Role::User)
        .oneshot(Request::get(&path).body(Body::empty())?)
        .await?;
    let etag = read.headers().get("etag").ok_or("missing ETag")?.to_str()?;
    let invalid =
        r#"{"action":"create","startDate":"2027-02-30","startNumber":0,"cycleWeeks":0,"months":0}"#;
    let result = app(service, TENANT, Role::User)
        .oneshot(
            Request::put(path)
                .header("content-type", "application/json")
                .header("if-match", etag)
                .body(Body::from(invalid))?,
        )
        .await?;
    assert_eq!(result.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = serde_json::from_slice(&result.into_body().collect().await?.to_bytes())?;
    let pointers: Vec<_> = body["errors"]
        .as_array()
        .ok_or("no errors")?
        .iter()
        .filter_map(|error| error["pointer"].as_str())
        .collect();
    assert_eq!(
        pointers,
        ["#/startDate", "#/startNumber", "#/cycleWeeks", "#/months"]
    );
    Ok(())
}
