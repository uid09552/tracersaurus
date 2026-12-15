//! `getDependencyGraph` (task T6.3, REQ-DEP-006). The handler only translates
//! HTTP; the traversal is behind the application's [`DependencyGraphs`] port.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::Path,
    http::{StatusCode, Uri},
    routing::MethodFilter,
};
use serde::Serialize;
use tracersaurus_application::{
    auth::AuthContext,
    dependency_graph::{
        DEPTH_DEFAULT, DEPTH_MAX, DependencyGraphs, Graph, GraphError, GraphNode, NODES_DEFAULT,
        NODES_MAX,
    },
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{ApiError, FieldError, QuerySpec, Secured};

const GRAPH_QUERY: QuerySpec = QuerySpec {
    sorts: &["id"],
    default_sort: "id",
    filters: &[("depth", false), ("maxNodes", false)],
};

const READ: &[Role] = &[Role::Viewer, Role::User];

/// The graph route, wired to `graphs`.
pub fn routes(graphs: Arc<DependencyGraphs>) -> Secured {
    Secured::new().route(
        MethodFilter::GET,
        "/service-versions/{serviceVersionId}/dependency-graph",
        READ,
        move |Extension(context): Extension<AuthContext>, Path(version): Path<String>, uri: Uri| {
            let graphs = graphs.clone();
            async move { get_dependency_graph(&graphs, &context, &version, &uri).await }
        },
    )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GraphNodeView {
    id: String,
    kind: &'static str,
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    purl: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    purl_missing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    service_version_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    package_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    unresolved: Option<bool>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct GraphEdgeView {
    from: String,
    to: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DependencyGraphView {
    root_id: String,
    depth: u32,
    truncated: bool,
    nodes: Vec<GraphNodeView>,
    edges: Vec<GraphEdgeView>,
}

fn node(node: &GraphNode) -> GraphNodeView {
    match node {
        GraphNode::ServiceVersion {
            id,
            service_name,
            version,
        } => GraphNodeView {
            id: node.node_id(),
            kind: "serviceVersion",
            label: service_name.clone(),
            version: Some(version.clone()),
            key: None,
            purl: None,
            purl_missing: None,
            service_version_id: Some(id.clone()),
            package_id: None,
            unresolved: None,
        },
        GraphNode::Package {
            id,
            key,
            purl,
            purl_missing,
            name,
            version,
            unresolved,
        } => GraphNodeView {
            id: node.node_id(),
            kind: "package",
            label: name.clone(),
            version: version.clone(),
            key: Some(key.clone()),
            purl: purl.clone(),
            purl_missing: Some(*purl_missing),
            service_version_id: None,
            package_id: Some(id.clone()),
            unresolved: Some(*unresolved),
        },
    }
}

fn view(graph: &Graph) -> DependencyGraphView {
    DependencyGraphView {
        root_id: graph.root_id.clone(),
        depth: graph.depth,
        truncated: graph.truncated,
        nodes: graph.nodes.iter().map(node).collect(),
        edges: graph
            .edges
            .iter()
            .map(|(from, to)| GraphEdgeView {
                from: from.clone(),
                to: to.clone(),
            })
            .collect(),
    }
}

/// A whole number in `1..=max`, or the default.
fn bounded(
    text: Option<&str>,
    name: &str,
    default: u32,
    max: u32,
    errors: &mut Vec<FieldError>,
) -> u32 {
    match text {
        None => default,
        Some(text) => match text.parse::<u32>() {
            Ok(n) if (1..=max).contains(&n) => n,
            _ => {
                errors.push(FieldError::new(
                    format!("#/query/{name}"),
                    format!("must be a whole number from 1 to {max}"),
                ));
                default
            }
        },
    }
}

/// `GET /service-versions/{serviceVersionId}/dependency-graph`.
#[utoipa::path(
    get,
    path = "/service-versions/{serviceVersionId}/dependency-graph",
    operation_id = "getDependencyGraph",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "Nodes and edges", body = DependencyGraphView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_dependency_graph(
    graphs: &DependencyGraphs,
    context: &AuthContext,
    version: &str,
    uri: &Uri,
) -> Result<Json<DependencyGraphView>, ApiError> {
    let parsed = GRAPH_QUERY.parse(uri)?;
    let mut errors = Vec::new();
    let depth = bounded(
        parsed.filter_value("depth"),
        "depth",
        DEPTH_DEFAULT,
        DEPTH_MAX,
        &mut errors,
    );
    let max_nodes = bounded(
        parsed.filter_value("maxNodes"),
        "maxNodes",
        NODES_DEFAULT,
        NODES_MAX,
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(ApiError::validation(errors));
    }
    let graph = graphs
        .get(context, version, depth, max_nodes)
        .await
        .map_err(|error| match error {
            GraphError::NotFound => ApiError::not_found(),
            GraphError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
        })?;
    Ok(Json(view(&graph)))
}
