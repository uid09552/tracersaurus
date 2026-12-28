//! Services (task T3.2, REQ-SVC-001 to 004): register, read, update, archive and
//! search the deployable units of a project.
//!
//! Checks run in the order the contract promises for updates: the resource (404),
//! `If-Match` missing (428), malformed (400) or stale (412), then the body (422).

use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    FieldProblem, TenantId, VersionRule, check_description, check_name, check_purl, check_tags,
    truncate_to_micros, unix_micros,
};

use crate::read_only::{ArchivedProjects, Owner};
use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, SortField, is_id, well_formed},
    quotas::{QuotaError, QuotaExceeded, Quotas, Resource},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// At most this many tag filters in one search.
pub const TAG_FILTERS_MAX: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceItem {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub description: Option<String>,
    pub purl: Option<String>,
    pub tags: BTreeMap<String, String>,
    /// What new version strings must look like (REQ-SVC-008).
    pub version_rule: Option<VersionRule>,
    pub archived: bool,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub updated_at: Option<SystemTime>,
    /// The newest version that is not archived (REQ-VER-003); `None` without versions.
    pub latest_version: Option<String>,
}

impl ServiceItem {
    /// The strong validator: `updated_at` moves on every update. Quoted.
    pub fn etag(&self) -> String {
        format!(
            "\"{}\"",
            unix_micros(self.updated_at.unwrap_or(self.created_at))
        )
    }

    /// The value the list is sorted by: the name, or microseconds since the epoch.
    pub fn sort_key(&self, field: SortField) -> String {
        match field {
            SortField::Name => self.name.clone(),
            SortField::CreatedAt => unix_micros(self.created_at).to_string(),
        }
    }
}

/// A version rule as a caller writes it: `semver`, `regex` with a pattern, or
/// `none` to remove the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRuleInput {
    pub format: String,
    pub pattern: Option<String>,
}

impl VersionRuleInput {
    fn checked(&self) -> Result<Option<VersionRule>, FieldProblem> {
        VersionRule::parse(&self.format, self.pattern.as_deref()).map_err(|p| FieldProblem {
            pointer: format!("/versionRule{}", p.pointer),
            message: p.message,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewService {
    pub name: String,
    pub description: Option<String>,
    pub purl: Option<String>,
    pub tags: BTreeMap<String, String>,
    pub version_rule: Option<VersionRuleInput>,
}

/// What a caller changes. Fields left `None` stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServicePatch {
    pub description: Option<String>,
    pub purl: Option<String>,
    pub tags: Option<BTreeMap<String, String>>,
    pub archived: Option<bool>,
    pub version_rule: Option<VersionRuleInput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    /// A per-tenant limit is reached (429).
    QuotaExceeded(QuotaExceeded),
    /// A rule is broken; lists every field (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant: one answer (404).
    NotFound,
    /// The name is taken in this project (409).
    Conflict,
    /// The project is archived and takes no writes (409).
    ProjectArchived,
    PreconditionRequired,
    BadIfMatch,
    PreconditionFailed,
    /// The cursor does not belong to this query (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

impl From<QuotaError> for ServiceError {
    fn from(error: QuotaError) -> Self {
        match error {
            QuotaError::Exceeded(exceeded) => Self::QuotaExceeded(exceeded),
            QuotaError::Unavailable => Self::Unavailable,
        }
    }
}

/// One tag filter: `key` (any value) or `key:value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagFilter {
    pub key: String,
    pub value: Option<String>,
}

impl TagFilter {
    /// `None` if the text is not a valid filter. Keys cannot hold `:`, so the
    /// first one splits key and value.
    pub fn parse(text: &str) -> Option<Self> {
        let (key, value) = match text.split_once(':') {
            Some((key, value)) => (key, Some(value)),
            None => (text, None),
        };
        let probe = BTreeMap::from([(key.to_owned(), value.unwrap_or_default().to_owned())]);
        check_tags("", &probe).is_empty().then(|| Self {
            key: key.to_owned(),
            value: value.map(str::to_owned),
        })
    }

    pub fn matches(&self, tags: &BTreeMap<String, String>) -> bool {
        tags.get(&self.key)
            .is_some_and(|v| self.value.as_ref().is_none_or(|want| want == v))
    }
}

/// A search over the active services of one project (REQ-SVC-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceQuery {
    /// Case-insensitive substring of the name.
    pub q: Option<String>,
    /// Exact name.
    pub name: Option<String>,
    /// `key` or `key:value`; all must match. Checked by the use case.
    pub tags: Vec<String>,
    pub sort: SortField,
    pub descending: bool,
    /// Page size; the repository returns up to `limit + 1` rows.
    pub limit: u32,
    /// Sort key and ID of the last row of the previous page.
    pub after: Option<(String, String)>,
}

impl ServiceQuery {
    /// The filters, once the use case has checked them.
    pub fn filters(&self) -> Vec<TagFilter> {
        self.tags
            .iter()
            .filter_map(|t| TagFilter::parse(t))
            .collect()
    }
}

/// A service to store, after the rules were checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRecord {
    pub project_id: String,
    pub name: String,
    pub description: Option<String>,
    pub purl: Option<String>,
    pub tags: BTreeMap<String, String>,
    pub version_rule: Option<VersionRule>,
    pub actor: Actor,
    pub at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceChange {
    pub patch: ServicePatch,
    /// The checked `patch.version_rule`: `Some(None)` removes the rule.
    pub version_rule: Option<Option<VersionRule>>,
    pub at: SystemTime,
}

/// Where services are kept. Every call is for one tenant; a row of another
/// tenant is never visible, even by ID.
pub trait ServiceRepository: ArchivedProjects {
    /// `NotFound` if the project is not in the tenant; `Conflict` if the name is taken.
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ServiceRecord,
    ) -> Fut<'a, Result<ServiceItem, ServiceError>>;

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<ServiceItem>, ServiceError>>;

    /// Active services of the project matching `query`, in its order, at most
    /// `limit + 1`. `NotFound` if the project is not in the tenant.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a ServiceQuery,
    ) -> Fut<'a, Result<Vec<ServiceItem>, ServiceError>>;

    /// Applies `change` if the ETag is still `expected_etag`, in one step.
    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: ServiceChange,
    ) -> Fut<'a, Result<ServiceItem, ServiceError>>;
}

fn check_patch(patch: &ServicePatch) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if *patch == ServicePatch::default() {
        problems.push(FieldProblem {
            pointer: String::new(),
            message: "at least one field".to_owned(),
        });
    }
    problems.extend(
        patch
            .description
            .as_deref()
            .and_then(|d| check_description("/description", d)),
    );
    problems.extend(patch.purl.as_deref().and_then(|p| check_purl("/purl", p)));
    if let Some(tags) = &patch.tags {
        problems.extend(check_tags("/tags", tags));
    }
    problems
}

/// The service use cases.
pub struct Services {
    quotas: Option<Arc<Quotas>>,
    repository: Arc<dyn ServiceRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

impl Services {
    /// Enforces the per-tenant limits of task T1.15.
    #[must_use]
    pub fn with_quotas(mut self, quotas: Arc<Quotas>) -> Self {
        self.quotas = Some(quotas);
        self
    }

    pub fn new(
        repository: Arc<dyn ServiceRepository>,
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

    fn audited(&self, context: &AuthContext, id: &str) {
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some("service".to_owned()),
            resource_id: Some(id.to_owned()),
        });
    }

    pub async fn create(
        &self,
        context: &AuthContext,
        project_id: &str,
        input: NewService,
    ) -> Result<ServiceItem, ServiceError> {
        if !is_id(project_id) {
            return Err(ServiceError::NotFound);
        }
        let mut problems = Vec::new();
        problems.extend(check_name("/name", &input.name));
        problems.extend(
            input
                .description
                .as_deref()
                .and_then(|d| check_description("/description", d)),
        );
        problems.extend(input.purl.as_deref().and_then(|p| check_purl("/purl", p)));
        problems.extend(check_tags("/tags", &input.tags));
        let version_rule = match input.version_rule.as_ref().map(VersionRuleInput::checked) {
            None => None,
            // `none` only removes a rule.
            Some(Ok(None)) => {
                problems.push(FieldProblem {
                    pointer: "/versionRule/format".to_owned(),
                    message: "must be semver or regex".to_owned(),
                });
                None
            }
            Some(Ok(rule)) => rule,
            Some(Err(problem)) => {
                problems.push(problem);
                None
            }
        };
        if !problems.is_empty() {
            return Err(ServiceError::Invalid(problems));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Project(project_id))
            .await
            .map_err(|_| ServiceError::Unavailable)?
        {
            return Err(ServiceError::ProjectArchived);
        }
        if let Some(quotas) = &self.quotas {
            quotas
                .check(context, Resource::Services, 1)
                .await
                .map_err(ServiceError::from)?;
        }
        let record = ServiceRecord {
            project_id: project_id.to_owned(),
            name: input.name,
            description: input.description,
            purl: input.purl,
            tags: input.tags,
            version_rule,
            actor: Actor::of(context),
            at: truncate_to_micros(self.clock.now()),
        };
        let made = self.repository.create(&context.tenant_id, record).await?;
        self.audited(context, &made.id);
        Ok(made)
    }

    pub async fn get(&self, context: &AuthContext, id: &str) -> Result<ServiceItem, ServiceError> {
        if !is_id(id) {
            return Err(ServiceError::NotFound);
        }
        self.repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(ServiceError::NotFound)
    }

    /// `if_match` is the raw header value, if the request had one.
    pub async fn update(
        &self,
        context: &AuthContext,
        id: &str,
        if_match: Option<&str>,
        patch: ServicePatch,
    ) -> Result<ServiceItem, ServiceError> {
        let current = self.get(context, id).await?;
        let expected = if_match.ok_or(ServiceError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(ServiceError::BadIfMatch);
        }
        if expected != current.etag() {
            return Err(ServiceError::PreconditionFailed);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Service(id))
            .await
            .map_err(|_| ServiceError::Unavailable)?
        {
            return Err(ServiceError::ProjectArchived);
        }
        let mut problems = check_patch(&patch);
        let version_rule = match patch.version_rule.as_ref().map(VersionRuleInput::checked) {
            None => None,
            Some(Ok(rule)) => Some(rule),
            Some(Err(problem)) => {
                problems.push(problem);
                None
            }
        };
        if !problems.is_empty() {
            return Err(ServiceError::Invalid(problems));
        }
        // The ETag is the update time, so it must move on every update.
        let last = current.updated_at.unwrap_or(current.created_at);
        let at = truncate_to_micros(self.clock.now()).max(last + Duration::from_micros(1));
        let updated = self
            .repository
            .update(
                &context.tenant_id,
                id,
                expected,
                ServiceChange {
                    patch,
                    version_rule,
                    at,
                },
            )
            .await?;
        self.audited(context, &updated.id);
        Ok(updated)
    }

    /// One page of a search (the repository returns up to `limit + 1` rows).
    pub async fn list(
        &self,
        context: &AuthContext,
        project_id: &str,
        query: ServiceQuery,
    ) -> Result<Vec<ServiceItem>, ServiceError> {
        if !is_id(project_id) {
            return Err(ServiceError::NotFound);
        }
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
        if query.tags.len() > TAG_FILTERS_MAX {
            problems.push(FieldProblem {
                pointer: "#/query/tag".to_owned(),
                message: "at most 10 tag filters".to_owned(),
            });
        } else if query.tags.iter().any(|t| TagFilter::parse(t).is_none()) {
            problems.push(FieldProblem {
                pointer: "#/query/tag".to_owned(),
                message: "use key or key:value with a valid key and a value up to 256 characters"
                    .to_owned(),
            });
        }
        if !problems.is_empty() {
            return Err(ServiceError::Invalid(problems));
        }
        if let Some((key, id)) = &query.after {
            let key_ok = query.sort == SortField::Name || key.parse::<i64>().is_ok();
            if !is_id(id) || !key_ok {
                return Err(ServiceError::BadCursor);
            }
        }
        self.repository
            .list(&context.tenant_id, project_id, &query)
            .await
    }
}
