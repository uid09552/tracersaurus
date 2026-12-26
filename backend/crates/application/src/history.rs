//! The change history (ADR 0023): who changed what, when, from which value to
//! which. Storage records it; here it can only be read.

use std::{future::Future, pin::Pin, sync::Arc, time::SystemTime};

use serde_json::Value;
use tracersaurus_domain::{FieldProblem, TenantId};

use crate::{auth::AuthContext, projects::is_id};

/// The kinds of records the history holds.
pub const ENTITIES: [&str; 13] = [
    "project",
    "stage",
    "service",
    "stageRule",
    "serviceVersion",
    "stageEvent",
    "releaseTrain",
    "trainMember",
    "milestone",
    "dependency",
    "sbom",
    "sprint",
    "webhook",
];

pub const SEARCH_MAX: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeQuery {
    /// Part of the record's name, the person's name or a changed value.
    pub q: Option<String>,
    pub entity: Option<String>,
    pub project_id: Option<String>,
    pub service_id: Option<String>,
    pub service_version_id: Option<String>,
    /// Changes at or after this time.
    pub from: Option<SystemTime>,
    /// Changes before this time.
    pub to: Option<SystemTime>,
    /// Only entries older than this one (the cursor).
    pub before: Option<i64>,
    pub limit: u32,
}

/// One change. Newer entries have larger IDs.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeItem {
    pub id: i64,
    pub at: SystemTime,
    /// `user`, `apiKey` or `system`.
    pub actor_kind: String,
    pub actor_id: String,
    pub actor_name: String,
    pub entity: String,
    /// `create`, `update` or `delete`.
    pub operation: String,
    pub project_id: Option<String>,
    pub service_id: Option<String>,
    pub service_version_id: Option<String>,
    pub subject: String,
    /// Field name (as stored) to `[old, new]`.
    pub changes: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryError {
    Invalid(Vec<FieldProblem>),
    Unavailable,
}

pub trait HistoryRepository: Send + Sync {
    /// Newest first; up to `limit + 1` rows.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a ChangeQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<ChangeItem>, HistoryError>> + Send + 'a>>;
}

pub struct History {
    repository: Arc<dyn HistoryRepository>,
}

impl History {
    pub fn new(repository: Arc<dyn HistoryRepository>) -> Self {
        Self { repository }
    }

    pub async fn list(
        &self,
        context: &AuthContext,
        query: ChangeQuery,
    ) -> Result<Vec<ChangeItem>, HistoryError> {
        let mut problems = Vec::new();
        let mut problem = |name: &str, message: &str| {
            problems.push(FieldProblem {
                pointer: format!("#/query/{name}"),
                message: message.to_owned(),
            });
        };
        if query
            .q
            .as_ref()
            .is_some_and(|q| q.chars().count() > SEARCH_MAX)
        {
            problem("q", "at most 200 characters");
        }
        if query
            .entity
            .as_deref()
            .is_some_and(|e| !ENTITIES.contains(&e))
        {
            problem("entity", "unknown kind of record");
        }
        for (name, id) in [
            ("projectId", &query.project_id),
            ("serviceId", &query.service_id),
            ("serviceVersionId", &query.service_version_id),
        ] {
            if id.as_deref().is_some_and(|id| !is_id(id)) {
                problem(name, "not an ID");
            }
        }
        if !problems.is_empty() {
            return Err(HistoryError::Invalid(problems));
        }
        self.repository.list(&context.tenant_id, &query).await
    }
}
