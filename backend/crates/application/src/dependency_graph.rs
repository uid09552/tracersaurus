//! The dependency graph below a service version (task T6.3, REQ-DEP-006):
//! nodes and edges reachable from it, cut at a depth and a node count, with
//! `truncated` telling when a cap cut the result. Behind a port, so the storage
//! of the graph can change.

use std::{future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::TenantId;

use crate::{auth::AuthContext, projects::is_id};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The contract's bounds.
pub const DEPTH_DEFAULT: u32 = 3;
pub const DEPTH_MAX: u32 = 10;
pub const NODES_DEFAULT: u32 = 1000;
pub const NODES_MAX: u32 = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphNode {
    ServiceVersion {
        id: String,
        service_name: String,
        version: String,
    },
    Package {
        id: String,
        key: String,
        purl: Option<String>,
        purl_missing: bool,
        name: String,
        version: Option<String>,
        /// The purl matches a registered service, but no single service version.
        unresolved: bool,
    },
}

impl GraphNode {
    /// The node ID in a response: unique across both kinds.
    pub fn node_id(&self) -> String {
        match self {
            Self::ServiceVersion { id, .. } => node_id_of_version(id),
            Self::Package { id, .. } => node_id_of_package(id),
        }
    }
}

pub fn node_id_of_version(id: &str) -> String {
    format!("sv:{id}")
}

pub fn node_id_of_package(id: &str) -> String {
    format!("pkg:{id}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    pub root_id: String,
    pub depth: u32,
    pub truncated: bool,
    /// Breadth first, the root first.
    pub nodes: Vec<GraphNode>,
    /// Each pair once, both ends among the nodes.
    pub edges: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphError {
    /// Unknown, or in another tenant (404).
    NotFound,
    /// The store could not be reached, or the query timed out (503).
    Unavailable,
}

pub trait GraphRepository: Send + Sync {
    /// `NotFound` if the root is not a service version of the tenant.
    fn below<'a>(
        &'a self,
        tenant: &'a TenantId,
        root: &'a str,
        depth: u32,
        max_nodes: u32,
    ) -> Fut<'a, Result<Graph, GraphError>>;
}

#[derive(Clone)]
pub struct DependencyGraphs {
    repository: Arc<dyn GraphRepository>,
}

impl DependencyGraphs {
    pub fn new(repository: Arc<dyn GraphRepository>) -> Self {
        Self { repository }
    }

    /// `depth` and `max_nodes` are already inside the contract's bounds (the
    /// REST adapter answers 400 otherwise); they are clamped again here.
    pub async fn get(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        depth: u32,
        max_nodes: u32,
    ) -> Result<Graph, GraphError> {
        if !is_id(service_version_id) {
            return Err(GraphError::NotFound);
        }
        self.repository
            .below(
                &context.tenant_id,
                service_version_id,
                depth.clamp(1, DEPTH_MAX),
                max_nodes.clamp(1, NODES_MAX),
            )
            .await
    }
}
