//! Projects (task T2.1, REQ-PROJ-001 to 005): create, read, update and archive.
//!
//! The use case checks the rules first, so a client gets every field problem at
//! once, and keeps the order of checks the contract promises for updates:
//! the resource (404), then `If-Match` missing (428) or malformed (400) or stale
//! (412), then the body (422). The repository does the writes and decides
//! atomically that the ETag it was given is still current.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    FieldProblem, TenantId, check_description, check_labels, check_name, stage_names,
    truncate_to_micros, unix_micros,
};

use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    quotas::{QuotaError, QuotaExceeded, Quotas, Resource},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Who did something: a user, or later an API key. A snapshot, so history stays
/// readable after a rename or a revoked key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub kind: ActorKind,
    pub id: String,
    pub display_name: String,
}

impl Actor {
    /// Who a write is recorded for: the person, or the API key they used
    /// (the key's ID, with the owner's name so the record stays readable).
    pub fn of(context: &AuthContext) -> Self {
        match &context.api_key_id {
            Some(key) => Self {
                kind: ActorKind::ApiKey,
                id: key.clone(),
                display_name: format!("{} (API key {key})", context.display_name),
            },
            None => Self {
                kind: ActorKind::User,
                id: context.user_id.clone(),
                display_name: context.display_name.clone(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorKind {
    User,
    ApiKey,
}

impl ActorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::ApiKey => "apiKey",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub labels: Vec<String>,
    pub archived: bool,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub updated_at: Option<SystemTime>,
}

impl Project {
    /// The strong validator: it changes whenever a caller-changeable field does
    /// (`updated_at` moves on every update). Quoted, as `ETag` headers are.
    pub fn etag(&self) -> String {
        format!(
            "\"{}\"",
            unix_micros(self.updated_at.unwrap_or(self.created_at))
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    pub id: String,
    pub name: String,
    pub position: i32,
    pub release_of_record: bool,
}

/// A created project with the stages it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProject {
    pub project: Project,
    pub stages: Vec<Stage>,
}

/// What a caller asks for when creating a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    pub name: String,
    pub description: Option<String>,
    pub labels: Vec<String>,
    /// `None`: the default stages.
    pub stages: Option<Vec<String>>,
}

/// What a caller changes. Fields left `None` stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub labels: Option<Vec<String>>,
    pub archived: Option<bool>,
}

impl ProjectPatch {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectError {
    /// A per-tenant limit is reached (429, 413 for stored bytes).
    QuotaExceeded(QuotaExceeded),
    /// A rule is broken; lists every field (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant: one answer (404).
    NotFound,
    /// The name is taken (409).
    Conflict,
    /// Only an archived project can be deleted (409).
    NotArchived,
    /// Another project depends on one of its versions (409).
    DependedOn,
    /// `If-Match` is missing (428).
    PreconditionRequired,
    /// `If-Match` is not a strong, quoted validator (400).
    BadIfMatch,
    /// `If-Match` is not the current ETag (412).
    PreconditionFailed,
    /// The cursor does not belong to this query (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

impl From<QuotaError> for ProjectError {
    fn from(error: QuotaError) -> Self {
        match error {
            QuotaError::Exceeded(exceeded) => Self::QuotaExceeded(exceeded),
            QuotaError::Unavailable => Self::Unavailable,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortField {
    Name,
    CreatedAt,
}

/// A search over the projects of one tenant (REQ-PROJ-006, 010).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectQuery {
    /// Case-insensitive substring of the name.
    pub q: Option<String>,
    /// Exact name.
    pub name: Option<String>,
    /// All of these labels.
    pub labels: Vec<String>,
    /// Only archived projects instead of only active ones.
    pub archived: bool,
    pub sort: SortField,
    pub descending: bool,
    /// Page size; the repository returns up to `limit + 1` rows.
    pub limit: u32,
    /// Sort key and ID of the last row of the previous page.
    pub after: Option<(String, String)>,
}

impl Project {
    /// The value the list is sorted by: the name, or microseconds since the epoch.
    pub fn sort_key(&self, field: SortField) -> String {
        match field {
            SortField::Name => self.name.clone(),
            SortField::CreatedAt => unix_micros(self.created_at).to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelUsage {
    pub label: String,
    pub count: u64,
}

/// A project to store, after the rules were checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub name: String,
    pub description: Option<String>,
    pub labels: Vec<String>,
    pub stages: Vec<String>,
    pub actor: Actor,
    pub at: SystemTime,
}

/// A change to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectChange {
    pub patch: ProjectPatch,
    pub at: SystemTime,
}

/// Where projects are kept. Every call is for one tenant; a row of another
/// tenant is never visible, even by ID.
pub trait ProjectRepository: Send + Sync {
    /// Stores the project and its stages in one step. `Conflict` if the name is taken.
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ProjectRecord,
    ) -> Fut<'a, Result<CreatedProject, ProjectError>>;

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<Project>, ProjectError>>;

    /// Projects matching `query`, in its order, at most `limit + 1`.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a ProjectQuery,
    ) -> Fut<'a, Result<Vec<Project>, ProjectError>>;

    /// Labels on active projects, case-insensitively sorted, after `after`,
    /// at most `limit + 1`.
    fn labels<'a>(
        &'a self,
        tenant: &'a TenantId,
        prefix: Option<&'a str>,
        limit: u32,
        after: Option<&'a str>,
    ) -> Fut<'a, Result<Vec<LabelUsage>, ProjectError>>;

    /// Applies `change` if the project's ETag is still `expected_etag`, in one step:
    /// `NotFound`, `PreconditionFailed` or `Conflict` (the new name is taken) otherwise.
    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: ProjectChange,
    ) -> Fut<'a, Result<Project, ProjectError>>;

    /// Removes an archived project with everything it holds, if its ETag is
    /// still `expected_etag`, in one step (ADR 0022).
    fn delete<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
    ) -> Fut<'a, Result<(), ProjectError>>;
}

/// The project use cases.
pub struct Projects {
    quotas: Option<Arc<Quotas>>,
    repository: Arc<dyn ProjectRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

pub(crate) fn is_id(text: &str) -> bool {
    TenantId::new(text).is_ok()
}

/// A strong validator: one quoted string of printable ASCII, no `W/`, not `*`.
pub(crate) fn well_formed(etag: &str) -> bool {
    let inner = etag
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    inner.is_some_and(|inner| {
        (1..=126).contains(&inner.len())
            && inner
                .bytes()
                .all(|b| (b'!'..=b'~').contains(&b) && b != b'"')
    })
}

fn check_patch(patch: &ProjectPatch) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if patch.is_empty() {
        problems.push(FieldProblem {
            pointer: String::new(),
            message: "at least one field".to_owned(),
        });
    }
    problems.extend(patch.name.as_deref().and_then(|n| check_name("/name", n)));
    problems.extend(
        patch
            .description
            .as_deref()
            .and_then(|d| check_description("/description", d)),
    );
    if let Some(labels) = &patch.labels {
        problems.extend(check_labels("/labels", labels));
    }
    problems
}

impl Projects {
    /// Enforces the per-tenant limits of task T1.15.
    #[must_use]
    pub fn with_quotas(mut self, quotas: Arc<Quotas>) -> Self {
        self.quotas = Some(quotas);
        self
    }

    pub fn new(
        repository: Arc<dyn ProjectRepository>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            quotas: None,
            repository,
            clock,
            audit,
        }
    }

    fn actor(context: &AuthContext) -> Actor {
        Actor::of(context)
    }

    fn audited(&self, context: &AuthContext, project_id: &str) {
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some("project".to_owned()),
            resource_id: Some(project_id.to_owned()),
        });
    }

    pub async fn create(
        &self,
        context: &AuthContext,
        input: NewProject,
    ) -> Result<CreatedProject, ProjectError> {
        let mut problems = Vec::new();
        problems.extend(check_name("/name", &input.name));
        problems.extend(
            input
                .description
                .as_deref()
                .and_then(|d| check_description("/description", d)),
        );
        problems.extend(check_labels("/labels", &input.labels));
        let stages = match stage_names(input.stages.as_deref()) {
            Ok(stages) => stages,
            Err(found) => {
                problems.extend(found);
                Vec::new()
            }
        };
        if !problems.is_empty() {
            return Err(ProjectError::Invalid(problems));
        }
        if let Some(quotas) = &self.quotas {
            quotas
                .check(context, Resource::Projects, 1)
                .await
                .map_err(ProjectError::from)?;
        }
        let record = ProjectRecord {
            name: input.name,
            description: input.description,
            labels: input.labels,
            stages,
            actor: Self::actor(context),
            at: truncate_to_micros(self.clock.now()),
        };
        let created = self.repository.create(&context.tenant_id, record).await?;
        self.audited(context, &created.project.id);
        Ok(created)
    }

    pub async fn get(&self, context: &AuthContext, id: &str) -> Result<Project, ProjectError> {
        if !is_id(id) {
            return Err(ProjectError::NotFound);
        }
        self.repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(ProjectError::NotFound)
    }

    /// `if_match` is the raw header value, if the request had one.
    pub async fn update(
        &self,
        context: &AuthContext,
        id: &str,
        if_match: Option<&str>,
        patch: ProjectPatch,
    ) -> Result<Project, ProjectError> {
        let current = self.get(context, id).await?;
        let expected = if_match.ok_or(ProjectError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(ProjectError::BadIfMatch);
        }
        if expected != current.etag() {
            return Err(ProjectError::PreconditionFailed);
        }
        let problems = check_patch(&patch);
        if !problems.is_empty() {
            return Err(ProjectError::Invalid(problems));
        }
        // The ETag is the update time, so it must move on every update even if
        // the clock does not (a coarse or stepped clock).
        let last = current.updated_at.unwrap_or(current.created_at);
        let at = truncate_to_micros(self.clock.now()).max(last + Duration::from_micros(1));
        let change = ProjectChange { patch, at };
        let updated = self
            .repository
            .update(&context.tenant_id, id, expected, change)
            .await?;
        self.audited(context, &updated.id);
        Ok(updated)
    }

    /// Deletes an archived project and its history for good (REQ-PROJ-009).
    pub async fn delete(
        &self,
        context: &AuthContext,
        id: &str,
        if_match: Option<&str>,
    ) -> Result<(), ProjectError> {
        let current = self.get(context, id).await?;
        let expected = if_match.ok_or(ProjectError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(ProjectError::BadIfMatch);
        }
        if expected != current.etag() {
            return Err(ProjectError::PreconditionFailed);
        }
        if !current.archived {
            return Err(ProjectError::NotArchived);
        }
        self.repository
            .delete(&context.tenant_id, id, expected)
            .await?;
        self.audited(context, &current.id);
        Ok(())
    }

    /// One page of a project search (the caller passes `limit + 1` rows' worth).
    pub async fn list(
        &self,
        context: &AuthContext,
        query: ProjectQuery,
    ) -> Result<Vec<Project>, ProjectError> {
        let mut problems = Vec::new();
        if query.q.as_deref().is_some_and(|q| q.chars().count() > 100) {
            problems.push(FieldProblem {
                pointer: "#/query/q".to_owned(),
                message: "at most 100 characters".to_owned(),
            });
        }
        if let Some(name) = &query.name {
            problems.extend(check_name("#/query/name", name));
        }
        if query.labels.len() > 10 {
            problems.push(FieldProblem {
                pointer: "#/query/label".to_owned(),
                message: "at most 10 labels".to_owned(),
            });
        }
        problems.extend(check_labels("#/query/label", &query.labels));
        if !problems.is_empty() {
            return Err(ProjectError::Invalid(problems));
        }
        if let Some((key, id)) = &query.after {
            let key_ok = query.sort == SortField::Name || key.parse::<i64>().is_ok();
            if !is_id(id) || !key_ok {
                return Err(ProjectError::BadCursor);
            }
        }
        self.repository.list(&context.tenant_id, &query).await
    }

    /// Labels in use, for autocomplete; `limit + 1` rows at most.
    pub async fn labels(
        &self,
        context: &AuthContext,
        prefix: Option<&str>,
        limit: u32,
        after: Option<&str>,
    ) -> Result<Vec<LabelUsage>, ProjectError> {
        self.repository
            .labels(&context.tenant_id, prefix, limit, after)
            .await
    }
}
