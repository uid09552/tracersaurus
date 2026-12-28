//! The MCP endpoint (task T8b.1): protocol messages, the tool list per role,
//! and a tool call answering exactly like REST, against in-memory stores.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use tracersaurus_application::read_only::{ArchivedProjects, Owner, Unreachable};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, dependency_routes, router_observed, staging_routes,
    v1_with_mcp,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependencies::{
        AddOutcome, Dependencies, DependencyError, DependencyItem, DependencyQuery,
        DependencyRepository, NewTarget, Source, Target,
    },
    packages::{PackageError, PackageRecord, PackageRepository, Packages},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::{Actor, NewProject, Projects},
    staging_board::StagingBoard,
    testing::InMemoryProjects,
};
use tracersaurus_domain::{PackageIdentity, Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const V1: &str = "11111111-1111-4111-8111-111111111111";
const V2: &str = "22222222-2222-4222-8222-222222222222";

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

#[derive(Default)]
struct Rows(Mutex<Vec<DependencyItem>>);

impl ArchivedProjects for Rows {
    fn in_archived_project<'a>(
        &'a self,
        _: &'a TenantId,
        _: Owner<'a>,
    ) -> Fut<'a, Result<bool, Unreachable>> {
        Box::pin(async { Ok(false) })
    }
}

impl DependencyRepository for Rows {
    fn version_exists<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<bool, DependencyError>> {
        Box::pin(async move { Ok([V1, V2].contains(&id)) })
    }

    fn add<'a>(
        &'a self,
        _: &'a TenantId,
        version: &'a str,
        target: NewTarget,
        actor: Actor,
        at: std::time::SystemTime,
    ) -> Fut<'a, Result<(DependencyItem, AddOutcome), DependencyError>> {
        Box::pin(async move {
            let target = match target {
                NewTarget::PackageId(id) => Target::Package {
                    id,
                    key: "k".to_owned(),
                    purl: None,
                    purl_missing: true,
                    resolved_service_version_id: None,
                    unresolved: false,
                    name: "n".to_owned(),
                    version: None,
                },
                NewTarget::ServiceVersionId(id) => {
                    if ![V1, V2].contains(&id.as_str()) {
                        return Err(DependencyError::NotFound);
                    }
                    Target::ServiceVersion {
                        id,
                        service_id: "s".to_owned(),
                        service_name: "shop".to_owned(),
                        project_id: "p".to_owned(),
                        version: "1.0.0".to_owned(),
                        archived: false,
                    }
                }
            };
            let mut rows = self.0.lock().map_err(|_| DependencyError::Unavailable)?;
            if let Some(found) = rows.iter().find(|r| {
                r.service_version_id == version && r.source == Source::Manual && r.target == target
            }) {
                return Ok((found.clone(), AddOutcome::Already));
            }
            let item = DependencyItem {
                id: format!("{:08}-0000-4000-8000-000000000000", rows.len() + 1),
                service_version_id: version.to_owned(),
                target,
                source: Source::Manual,
                sbom_id: None,
                has_children: false,
                created_at: at,
                created_by: actor,
            };
            rows.push(item.clone());
            Ok((item, AddOutcome::Added))
        })
    }

    fn list<'a>(
        &'a self,
        _: &'a TenantId,
        version: &'a str,
        _: &'a DependencyQuery,
    ) -> Fut<'a, Result<Vec<DependencyItem>, DependencyError>> {
        Box::pin(async move {
            let rows = self.0.lock().map_err(|_| DependencyError::Unavailable)?;
            Ok(rows
                .iter()
                .filter(|r| r.service_version_id == version)
                .cloned()
                .collect())
        })
    }

    fn remove<'a>(
        &'a self,
        _: &'a TenantId,
        version: &'a str,
        id: &'a str,
    ) -> Fut<'a, Result<(), DependencyError>> {
        Box::pin(async move {
            let mut rows = self.0.lock().map_err(|_| DependencyError::Unavailable)?;
            let at = rows
                .iter()
                .position(|r| r.id == id && r.service_version_id == version)
                .ok_or(DependencyError::NotFound)?;
            if rows[at].source == Source::Sbom {
                return Err(DependencyError::SbomLink);
            }
            rows.remove(at);
            Ok(())
        })
    }
}

struct PackageRows;

impl PackageRepository for PackageRows {
    fn find_or_create<'a>(
        &'a self,
        _: &'a TenantId,
        identity: &'a PackageIdentity,
    ) -> Fut<'a, Result<PackageRecord, PackageError>> {
        Box::pin(async move {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut hasher = DefaultHasher::new();
            identity.key.hash(&mut hasher);
            let id = format!("{:08x}-aaaa-4aaa-8aaa-aaaaaaaaaaaa", hasher.finish() as u32);
            Ok(PackageRecord {
                id,
                identity: identity.clone(),
            })
        })
    }
}

fn app(rows: Arc<Rows>, role: Role) -> Router {
    app_observed(rows, role, Arc::new(Metrics::new()))
}

fn app_observed(rows: Arc<Rows>, role: Role, metrics: Arc<Metrics>) -> Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    };
    let dependencies = Dependencies::new(
        rows,
        Packages::new(Arc::new(PackageRows)),
        Arc::new(FixedClock(
            SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        )),
        Arc::new(Quiet),
    );
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(
            Authentication::Dev(Box::new(context)),
            dependency_routes(Arc::new(dependencies)),
        ),
        metrics,
    )
}

async fn rpc(
    app: Router,
    message: Value,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(message.to_string()))?,
        )
        .await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

fn call(name: &str, arguments: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": arguments}})
}

fn names(list: &Value) -> Vec<String> {
    list["result"]["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|t| t["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn initialize_answers_with_the_server_and_a_supported_version() -> TestResult {
    let rows = Arc::new(Rows::default());
    let (status, answer) = rpc(
        app(rows, Role::Viewer),
        json!({"jsonrpc": "2.0", "id": 7, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["id"], 7);
    assert_eq!(answer["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(answer["result"]["serverInfo"]["name"], "tracersaurus");
    assert!(answer["result"]["capabilities"]["tools"].is_object());
    Ok(())
}

#[tokio::test]
async fn a_notification_is_accepted_without_an_answer() -> TestResult {
    let rows = Arc::new(Rows::default());
    let response = app(rows, Role::Viewer)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
                ))?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    Ok(())
}

#[tokio::test]
async fn a_viewer_sees_no_write_tools_and_cannot_call_one() -> TestResult {
    let rows = Arc::new(Rows::default());
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let (_, viewer) = rpc(app(rows.clone(), Role::Viewer), list.clone()).await?;
    let (_, user) = rpc(app(rows.clone(), Role::User), list).await?;
    let viewer_tools = names(&viewer);
    let user_tools = names(&user);
    assert!(viewer_tools.contains(&"list_dependencies".to_owned()));
    assert!(!viewer_tools.contains(&"add_dependency".to_owned()));
    assert!(user_tools.contains(&"add_dependency".to_owned()));
    assert!(user_tools.len() > viewer_tools.len());
    assert!(
        !user_tools
            .iter()
            .any(|n| n.starts_with("delete_") && n != "delete_milestone")
    );

    let (_, denied) = rpc(
        app(rows, Role::Viewer),
        call(
            "add_dependency",
            json!({"serviceVersionId": V1, "body": {"target": {"kind": "package", "purl": "pkg:cargo/serde@1.0.215"}}}),
        ),
    )
    .await?;
    assert_eq!(denied["error"]["data"]["status"], 403);
    Ok(())
}

/// REQ-BOARD-005: the MCP tool takes `asOf` and answers like REST.
#[tokio::test]
async fn the_staging_board_tool_takes_as_of() -> TestResult {
    let store = Arc::new(InMemoryProjects::default());
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME)?,
        tenant: TenantName::new("acme")?,
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    };
    let clock = Arc::new(FixedClock(SystemTime::UNIX_EPOCH));
    let project = Projects::new(store.clone(), clock, Arc::new(Quiet))
        .create(
            &AuthContext {
                role: Role::User,
                ..context.clone()
            },
            NewProject {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: None,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .project
        .id;
    let app = router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1_with_mcp(
            Authentication::Dev(Box::new(context)),
            staging_routes(Arc::new(StagingBoard::new(store.clone(), store))),
        ),
        Arc::new(Metrics::new()),
    );
    let as_of = "2027-01-03T00:00:00+01:00";
    let (_, answer) = rpc(
        app,
        call(
            "get_staging_board",
            json!({"projectId": project, "asOf": as_of}),
        ),
    )
    .await?;
    assert_eq!(
        answer["result"]["structuredContent"]["data"]["asOf"], "2027-01-02T23:00:00Z",
        "{answer}"
    );
    Ok(())
}

#[tokio::test]
async fn a_tool_answers_like_the_rest_operation() -> TestResult {
    let rows = Arc::new(Rows::default());
    let body = json!({"target": {"kind": "package", "purl": "pkg:cargo/serde@1.0.215"}});
    let (_, added) = rpc(
        app(rows.clone(), Role::User),
        call(
            "add_dependency",
            json!({"serviceVersionId": V1, "body": body}),
        ),
    )
    .await?;
    assert_eq!(added["result"]["structuredContent"]["status"], 201);

    let (_, listed) = rpc(
        app(rows.clone(), Role::Viewer),
        call("list_dependencies", json!({"serviceVersionId": V1})),
    )
    .await?;
    let (_, rest) = send(app(rows, Role::Viewer), "GET", &link(V1), None).await?;
    assert_eq!(listed["result"]["structuredContent"]["data"], rest);
    assert!(listed["result"].get("isError").is_none());
    Ok(())
}

#[tokio::test]
async fn rest_problems_come_back_as_tool_errors() -> TestResult {
    let rows = Arc::new(Rows::default());
    let (_, answer) = rpc(
        app(rows, Role::Viewer),
        call(
            "list_dependencies",
            json!({"serviceVersionId": V1, "limit": "many"}),
        ),
    )
    .await?;
    assert_eq!(answer["result"]["isError"], true);
    assert_eq!(answer["result"]["structuredContent"]["status"], 400);
    // #255: the assistant needs to know what was wrong, as a REST client does.
    let problem = &answer["result"]["structuredContent"]["problem"];
    assert_eq!(problem["status"], 400, "{answer}");
    for field in ["type", "title", "detail", "traceId"] {
        assert!(
            problem[field].as_str().is_some_and(|text| !text.is_empty()),
            "{field}: {answer}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn bad_arguments_and_unknown_things_are_json_rpc_errors() -> TestResult {
    let rows = Arc::new(Rows::default());
    let cases = [
        call("list_dependencies", json!({})),
        call(
            "list_dependencies",
            json!({"serviceVersionId": V1, "extra": 1}),
        ),
        call("no_such_tool", json!({})),
        json!({"jsonrpc": "2.0", "id": 1, "method": "nope"}),
    ];
    for message in cases {
        let (status, answer) = rpc(app(rows.clone(), Role::User), message.clone()).await?;
        assert_eq!(status, StatusCode::OK, "{message}");
        assert!(answer["error"]["code"].is_i64(), "{message}: {answer}");
    }
    Ok(())
}

#[tokio::test]
async fn a_path_value_cannot_reach_another_route() -> TestResult {
    let rows = Arc::new(Rows::default());
    let (_, answer) = rpc(
        app(rows, Role::User),
        call(
            "list_dependencies",
            json!({"serviceVersionId": format!("{V1}/../../me")}),
        ),
    )
    .await?;
    assert_eq!(answer["result"]["isError"], true);
    assert!(
        answer["result"]["structuredContent"]["status"]
            .as_u64()
            .is_some_and(|s| s >= 400)
    );
    Ok(())
}

#[tokio::test]
async fn a_foreign_origin_and_a_get_are_refused() -> TestResult {
    let rows = Arc::new(Rows::default());
    let response = app(rows.clone(), Role::User)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("host", "tracer.example")
                .header("origin", "https://evil.example")
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string(),
                ))?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = app(rows, Role::User)
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/mcp")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    Ok(())
}
async fn send(
    app: Router,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"));
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let response = app
        .oneshot(request.body(Body::from(body.unwrap_or_default().to_owned()))?)
        .await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

fn link(path_version: &str) -> String {
    format!("/service-versions/{path_version}/dependencies")
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

struct Sink(Captured);

impl std::io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut bytes) = (self.0).0.lock() {
            bytes.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
    type Writer = Sink;

    fn make_writer(&'a self) -> Sink {
        Sink(self.clone())
    }
}

fn captured() -> &'static Captured {
    static CAPTURED: std::sync::OnceLock<Captured> = std::sync::OnceLock::new();
    CAPTURED.get_or_init(|| {
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(captured.clone())
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
        captured
    })
}

#[tokio::test]
async fn every_tool_call_is_logged_without_secrets() -> TestResult {
    let log = captured();
    let rows = Arc::new(Rows::default());
    let (_, ok) = rpc(app(rows.clone(), Role::Viewer), call("get_me", json!({}))).await?;
    assert_eq!(ok["result"]["structuredContent"]["status"], 200);
    let (_, denied) = rpc(
        app(rows, Role::Viewer),
        call("create_project", json!({"body": {"name": "secret-name"}})),
    )
    .await?;
    assert_eq!(denied["error"]["data"]["status"], 403);

    let text =
        String::from_utf8_lossy(&log.0.lock().map(|b| b.clone()).unwrap_or_default()).into_owned();
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("mcp tool call"))
        .collect();
    let read = lines
        .iter()
        .find(|l| l.contains("\"tool\":\"get_me\""))
        .ok_or("no log line for get_me")?;
    assert!(read.contains(ACME) && read.contains("user-1") && read.contains("\"outcome\":\"ok\""));
    assert!(read.contains("result_bytes"));
    let refused = lines
        .iter()
        .find(|l| l.contains("\"tool\":\"create_project\""))
        .ok_or("no log line for create_project")?;
    assert!(refused.contains("\"outcome\":\"denied\""));
    assert!(
        !text.contains("secret-name"),
        "arguments must not be logged"
    );
    Ok(())
}

/// Calls are counted per tool and outcome (task T8b.7). The labels come from
/// the fixed tool table, so a client cannot create new ones, and no argument
/// or identity appears in them.
#[tokio::test]
async fn tool_calls_are_counted_per_tool_and_outcome() -> TestResult {
    let metrics = Arc::new(Metrics::new());
    let rows = Arc::new(Rows::default());
    for _ in 0..2 {
        rpc(
            app_observed(rows.clone(), Role::Viewer, metrics.clone()),
            call("get_me", json!({})),
        )
        .await?;
    }
    rpc(
        app_observed(rows.clone(), Role::Viewer, metrics.clone()),
        call("create_project", json!({"body": {"name": "secret-name"}})),
    )
    .await?;
    rpc(
        app_observed(rows, Role::Viewer, metrics.clone()),
        call("no_such_tool", json!({})),
    )
    .await?;
    let text = metrics.render();
    assert!(
        text.contains("mcp_tool_calls_total{tool=\"get_me\",outcome=\"ok\"} 2"),
        "{text}"
    );
    assert!(
        text.contains("mcp_tool_calls_total{tool=\"create_project\",outcome=\"denied\"} 1"),
        "{text}"
    );
    assert!(!text.contains("no_such_tool"), "unknown names are no label");
    assert!(!text.contains("secret-name"));
    Ok(())
}
