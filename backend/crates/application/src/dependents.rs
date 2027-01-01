//! Which service versions depend on a package or on a service version (task
//! T8.2, REQ-PKG-003 and REQ-DEP-007): the reverse of the dependency graph,
//! with each dependent's stage status. The traversal is behind a port; the
//! status of each dependent is derived by the stage event use case.

use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, time::SystemTime};

use tracersaurus_domain::StageState;
use tracersaurus_domain::TenantId;

use crate::{
    auth::AuthContext,
    projects::is_id,
    stage_events::{StageEventError, StageEvents, StageStatusItem},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The traversal caps of the contract.
pub const DEPTH_MAX: u32 = 10;
pub const NODES_MAX: u32 = 10_000;
/// Versions whose status is read at once while filtering by stage.
const FILTER_STEP: usize = 500;

/// What is asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DependentTarget {
    Package(String),
    ServiceVersion(String),
}

/// One service version that contains the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentRow {
    pub service_version_id: String,
    pub service_id: String,
    pub service_name: String,
    pub project_id: String,
    pub project_name: String,
    pub version: String,
    pub archived: bool,
    /// One link from the target.
    pub direct: bool,
    /// For a transitive dependent: node labels from the dependent to the target.
    pub path: Vec<String>,
}

/// Every dependent found, in the contract's order (project name, service name,
/// version newest first, ID).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentSet {
    pub rows: Vec<DependentRow>,
    /// A cap (depth 10, 10000 nodes) stopped the traversal.
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependentError {
    /// Unknown, or in another tenant (404).
    NotFound,
    BadCursor,
    /// `asOf` without a stage: "published" only means something for a stage.
    StageRequired,
    Unavailable,
}

/// Per service version: the stages it was published to at a time, and its
/// release time by then.
pub type Published = HashMap<String, (Vec<StageStatusItem>, Option<SystemTime>)>;

pub trait DependentRepository: Send + Sync {
    /// `None` if the target does not exist in the tenant. Without `transitive`
    /// only the dependents one link away are found.
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        target: &'a DependentTarget,
        transitive: bool,
    ) -> Fut<'a, Result<Option<DependentSet>, DependentError>>;

    /// What of `versions` was published at `at`, by the events as corrected
    /// today. A version published to no stage then is left out.
    fn published_at<'a>(
        &'a self,
        tenant: &'a TenantId,
        versions: &'a [String],
        at: SystemTime,
    ) -> Fut<'a, Result<Published, DependentError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentQuery {
    pub transitive: bool,
    pub project_id: Option<String>,
    /// Only service versions published to this stage: released and not rolled back.
    pub stage_id: Option<String>,
    pub include_archived: bool,
    pub limit: u32,
    /// The ID of the last dependent of the previous page.
    pub after: Option<String>,
    /// The state at this time instead of now (REQ-PKG-011). Needs `stage_id`;
    /// archived versions then count whatever `include_archived` says.
    pub as_of: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentItem {
    pub row: DependentRow,
    pub released_at: Option<SystemTime>,
    pub stages: Vec<StageStatusItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentPage {
    pub items: Vec<DependentItem>,
    /// The ID to pass as `after` for the next page.
    pub next_after: Option<String>,
    pub truncated: bool,
    /// Archived dependents left out; `Some` when archived ones are not included.
    pub archived_hidden: Option<u32>,
}

pub struct Dependents {
    repository: Arc<dyn DependentRepository>,
    events: Arc<StageEvents>,
}

fn status(error: StageEventError) -> DependentError {
    match error {
        StageEventError::NotFound => DependentError::NotFound,
        _ => DependentError::Unavailable,
    }
}

impl Dependents {
    pub fn new(repository: Arc<dyn DependentRepository>, events: Arc<StageEvents>) -> Self {
        Self { repository, events }
    }

    pub async fn of_package(
        &self,
        context: &AuthContext,
        package_id: &str,
        query: DependentQuery,
    ) -> Result<DependentPage, DependentError> {
        self.page(
            context,
            package_id,
            DependentTarget::Package(package_id.to_owned()),
            query,
        )
        .await
    }

    pub async fn of_service_version(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        query: DependentQuery,
    ) -> Result<DependentPage, DependentError> {
        self.page(
            context,
            service_version_id,
            DependentTarget::ServiceVersion(service_version_id.to_owned()),
            query,
        )
        .await
    }

    async fn page(
        &self,
        context: &AuthContext,
        id: &str,
        target: DependentTarget,
        query: DependentQuery,
    ) -> Result<DependentPage, DependentError> {
        if !is_id(id) {
            return Err(DependentError::NotFound);
        }
        if query.as_of.is_some() && query.stage_id.is_none() {
            return Err(DependentError::StageRequired);
        }
        let set = self
            .repository
            .find(&context.tenant_id, &target, query.transitive)
            .await?
            .ok_or(DependentError::NotFound)?;
        let mut rows = set.rows;
        if let Some(project) = &query.project_id {
            rows.retain(|r| &r.project_id == project);
        }
        let archived_hidden = (!query.include_archived && query.as_of.is_none()).then(|| {
            let hidden = rows.iter().filter(|r| r.archived).count();
            rows.retain(|r| !r.archived);
            u32::try_from(hidden).unwrap_or(u32::MAX)
        });
        // The cursor names the last row of the previous page; rows are in a fixed order.
        if let Some(after) = &query.after {
            let at = rows
                .iter()
                .position(|r| &r.service_version_id == after)
                .ok_or(DependentError::BadCursor)?;
            rows.drain(..=at);
        }
        let limit = usize::try_from(query.limit).unwrap_or(usize::MAX).max(1);
        // Statuses are read for many rows at once. A stage filter may pass over
        // many rows, so it reads larger steps.
        let step = if query.stage_id.is_some() {
            FILTER_STEP
        } else {
            limit.saturating_add(1)
        };
        let mut items = Vec::new();
        let mut next_after = None;
        let mut rows = rows.into_iter();
        'pages: loop {
            let chunk: Vec<DependentRow> = rows.by_ref().take(step).collect();
            if chunk.is_empty() {
                break;
            }
            let ids: Vec<String> = chunk.iter().map(|r| r.service_version_id.clone()).collect();
            let mut found = match query.as_of {
                Some(at) => {
                    self.repository
                        .published_at(&context.tenant_id, &ids, at)
                        .await?
                }
                None => self
                    .events
                    .statuses_of(context, &ids)
                    .await
                    .map_err(status)?,
            };
            for row in chunk {
                let (stages, released_at) = match found.remove(&row.service_version_id) {
                    Some(status) => status,
                    // Published nowhere at that time.
                    None if query.as_of.is_some() => continue,
                    None => return Err(DependentError::Unavailable),
                };
                if let Some(stage) = &query.stage_id {
                    let published = stages.iter().any(|s| {
                        &s.stage_id == stage
                            && s.state == StageState::Released
                            && s.rolled_back_at.is_none()
                    });
                    if !published {
                        continue;
                    }
                }
                if items.len() == limit {
                    // One more than the page: there is a next page.
                    next_after = items
                        .last()
                        .map(|i: &DependentItem| i.row.service_version_id.clone());
                    break 'pages;
                }
                items.push(DependentItem {
                    row,
                    released_at,
                    stages,
                });
            }
        }
        Ok(DependentPage {
            items,
            next_after,
            truncated: set.truncated,
            archived_hidden,
        })
    }
}
