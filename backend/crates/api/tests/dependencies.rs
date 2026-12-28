//! HTTP behavior of the dependency operations (task T6.2): statuses, bodies,
//! roles and paging, against in-memory stores.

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
use tracersaurus_api::{Authentication, Limits, Metrics, dependency_routes, router_observed, v1};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependencies::{
        AddOutcome, Dependencies, DependencyError, DependencyItem, DependencyQuery,
        DependencyRepository, NewTarget, Source, Target,
    },
    packages::{PackageError, PackageRecord, PackageRepository, Packages},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Actor,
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
        v1(
            Authentication::Dev(Box::new(context)),
            dependency_routes(Arc::new(dependencies)),
        ),
        Arc::new(Metrics::new()),
    )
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

#[tokio::test]
async fn linking_returns_201_then_200_and_the_view_matches_the_contract() -> TestResult {
    let rows = Arc::new(Rows::default());
    let body =
        json!({"target": {"kind": "package", "purl": "pkg:cargo/serde@1.0.215"}}).to_string();
    let (status, first) = send(
        app(rows.clone(), Role::User),
        "POST",
        &link(V1),
        Some(&body),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(first["source"], "manual");
    assert_eq!(first["serviceVersionId"], V1);
    assert_eq!(first["target"]["kind"], "package");
    assert_eq!(first["audit"]["createdBy"]["id"], "user-1");
    let (status, second) = send(app(rows, Role::User), "POST", &link(V1), Some(&body)).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["id"], second["id"]);
    Ok(())
}

#[tokio::test]
async fn bad_requests_get_the_documented_statuses() -> TestResult {
    let rows = Arc::new(Rows::default());
    let cases = [
        (
            V1,
            json!({"target": {"kind": "package", "purl": "pkg:cargo/serde"}}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            V1,
            json!({"target": {"kind": "serviceVersion", "serviceVersionId": V1}}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            V1,
            json!({"target": {"kind": "serviceVersion", "serviceVersionId": "99999999-9999-4999-8999-999999999999"}}),
            StatusCode::NOT_FOUND,
        ),
        (
            "99999999-9999-4999-8999-999999999999",
            json!({"target": {"kind": "package", "purl": "pkg:cargo/serde@1.0.215"}}),
            StatusCode::NOT_FOUND,
        ),
        (
            V1,
            json!({"target": {"kind": "other"}}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            V1,
            json!({"target": {"kind": "package", "purl": "pkg:cargo/serde@1.0.215"}, "x": 1}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ];
    for (version, body, expected) in cases {
        let (status, _) = send(
            app(rows.clone(), Role::User),
            "POST",
            &link(version),
            Some(&body.to_string()),
        )
        .await?;
        assert_eq!(status, expected, "{body}");
    }
    Ok(())
}

#[tokio::test]
async fn a_viewer_reads_but_cannot_change() -> TestResult {
    let rows = Arc::new(Rows::default());
    let body =
        json!({"target": {"kind": "package", "purl": "pkg:cargo/serde@1.0.215"}}).to_string();
    let (status, _) = send(
        app(rows.clone(), Role::Viewer),
        "POST",
        &link(V1),
        Some(&body),
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, page) = send(app(rows.clone(), Role::Viewer), "GET", &link(V1), None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["items"], json!([]));
    let (status, _) = send(
        app(rows, Role::Viewer),
        "DELETE",
        &format!("{}/{V2}", link(V1)),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn removing_returns_204_then_404_and_an_sbom_link_is_409() -> TestResult {
    let rows = Arc::new(Rows::default());
    let body =
        json!({"target": {"kind": "package", "purl": "pkg:cargo/serde@1.0.215"}}).to_string();
    let (_, made) = send(
        app(rows.clone(), Role::User),
        "POST",
        &link(V1),
        Some(&body),
    )
    .await?;
    let path = format!("{}/{}", link(V1), made["id"].as_str().unwrap_or_default());
    let (status, _) = send(app(rows.clone(), Role::User), "DELETE", &path, None).await?;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(app(rows.clone(), Role::User), "DELETE", &path, None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, again) = send(
        app(rows.clone(), Role::User),
        "POST",
        &link(V1),
        Some(&body),
    )
    .await?;
    rows.0.lock().map_err(|_| "lock")?[0].source = Source::Sbom;
    rows.0.lock().map_err(|_| "lock")?[0].sbom_id = Some(V2.to_owned());
    let path = format!("{}/{}", link(V1), again["id"].as_str().unwrap_or_default());
    let (status, _) = send(app(rows, Role::User), "DELETE", &path, None).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    Ok(())
}

#[tokio::test]
async fn list_validates_its_query_and_pages_with_a_cursor() -> TestResult {
    let rows = Arc::new(Rows::default());
    for purl in [
        "pkg:cargo/a@1.0.0",
        "pkg:cargo/b@1.0.0",
        "pkg:cargo/c@1.0.0",
    ] {
        let body = json!({"target": {"kind": "package", "purl": purl}}).to_string();
        send(
            app(rows.clone(), Role::User),
            "POST",
            &link(V1),
            Some(&body),
        )
        .await?;
    }
    for bad in ["?source=other", "?nope=1", "?cursor=!!", "?limit=0"] {
        let (status, _) = send(
            app(rows.clone(), Role::User),
            "GET",
            &format!("{}{bad}", link(V1)),
            None,
        )
        .await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (status, page) = send(
        app(rows.clone(), Role::User),
        "GET",
        &format!("{}?limit=2", link(V1)),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["items"].as_array().map(Vec::len), Some(2));
    assert!(page["nextCursor"].is_string());
    let (_, unknown) = send(app(rows, Role::User), "GET", &link("nope"), None).await?;
    assert_eq!(unknown["status"], 404);
    Ok(())
}

mod graph {
    //! HTTP behavior of `getDependencyGraph` (task T6.3).
    use std::sync::Arc;

    use axum::http::StatusCode;
    use serde_json::json;
    use tracersaurus_api::dependency_graph_routes;
    use tracersaurus_application::dependency_graph::{
        DependencyGraphs, Graph, GraphError, GraphNode, GraphRepository, node_id_of_version,
    };

    use super::*;

    struct One;

    impl GraphRepository for One {
        fn below<'a>(
            &'a self,
            _: &'a TenantId,
            root: &'a str,
            depth: u32,
            max_nodes: u32,
        ) -> Fut<'a, Result<Graph, GraphError>> {
            Box::pin(async move {
                if root != V1 {
                    return Err(GraphError::NotFound);
                }
                Ok(Graph {
                    root_id: node_id_of_version(V1),
                    depth,
                    truncated: max_nodes == 1,
                    nodes: vec![GraphNode::ServiceVersion {
                        id: V1.to_owned(),
                        service_name: "shop".to_owned(),
                        version: "1.0.0".to_owned(),
                    }],
                    edges: vec![],
                })
            })
        }
    }

    fn graph_app(role: Role) -> Router {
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
        router_observed(
            Limits::default(),
            Arc::new(Ready),
            v1(
                Authentication::Dev(Box::new(context)),
                dependency_graph_routes(Arc::new(DependencyGraphs::new(Arc::new(One)))),
            ),
            Arc::new(Metrics::new()),
        )
    }

    fn path(query: &str) -> String {
        format!("/service-versions/{V1}/dependency-graph{query}")
    }

    #[tokio::test]
    async fn the_graph_has_the_contract_shape_and_defaults() -> TestResult {
        let (status, body) = send(graph_app(Role::Viewer), "GET", &path(""), None).await?;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["rootId"], format!("sv:{V1}"));
        assert_eq!(body["depth"], 3);
        assert_eq!(body["truncated"], false);
        assert_eq!(body["nodes"][0]["kind"], "serviceVersion");
        assert_eq!(body["nodes"][0]["serviceVersionId"], V1);
        assert_eq!(body["edges"], json!([]));
        let (_, capped) = send(
            graph_app(Role::User),
            "GET",
            &path("?maxNodes=1&depth=10"),
            None,
        )
        .await?;
        assert_eq!(
            (capped["truncated"].clone(), capped["depth"].clone()),
            (json!(true), json!(10))
        );
        Ok(())
    }

    #[tokio::test]
    async fn out_of_range_parameters_are_400_and_unknown_versions_404() -> TestResult {
        for bad in [
            "?depth=0",
            "?depth=11",
            "?depth=x",
            "?maxNodes=0",
            "?maxNodes=5001",
            "?other=1",
        ] {
            let (status, _) = send(graph_app(Role::User), "GET", &path(bad), None).await?;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        }
        let (status, _) = send(
            graph_app(Role::User),
            "GET",
            "/service-versions/99999999-9999-4999-8999-999999999999/dependency-graph",
            None,
        )
        .await?;
        assert_eq!(status, StatusCode::NOT_FOUND);
        Ok(())
    }
}
