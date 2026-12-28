//! Dependencies of a service version (task T6.2): links to a package or to
//! another service version, made by hand or from a pipeline. Links that came
//! from an SBOM (`sbom`, written by the SBOM worker, T7.3) are never removed
//! one by one.
//!
//! Manual links are idempotent among manual links: the same target twice is the
//! same link. A manual and an SBOM link to one target are two rows.

use std::{future::Future, pin::Pin, sync::Arc, time::SystemTime};

use tracersaurus_domain::{FieldProblem, Purl, TenantId};

use crate::read_only::{ArchivedProjects, Owner};
use crate::{
    auth::AuthContext,
    packages::{PackageError, Packages},
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, is_id},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Manual,
    Sbom,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Sbom => "sbom",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "manual" => Some(Self::Manual),
            "sbom" => Some(Self::Sbom),
            _ => None,
        }
    }
}

/// What a dependency points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Package {
        id: String,
        key: String,
        purl: Option<String>,
        purl_missing: bool,
        name: String,
        version: Option<String>,
        /// The service version this package is (REQ-DEP-007).
        resolved_service_version_id: Option<String>,
        /// The purl matches a registered service but no single service version.
        unresolved: bool,
    },
    ServiceVersion {
        id: String,
        service_id: String,
        service_name: String,
        project_id: String,
        version: String,
        archived: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyItem {
    pub id: String,
    pub service_version_id: String,
    pub target: Target,
    pub source: Source,
    pub sbom_id: Option<String>,
    /// Package targets report whether the version's SBOM has packages below them.
    pub has_children: bool,
    pub created_at: SystemTime,
    pub created_by: Actor,
}

/// The target of a new link, as the repository stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewTarget {
    PackageId(String),
    ServiceVersionId(String),
}

/// The target as the client sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetInput {
    Package { purl: String },
    ServiceVersion { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyQuery {
    pub source: Option<Source>,
    pub q: Option<String>,
    pub parent_package_id: Option<String>,
    pub limit: u32,
    /// The ID of the last row of the previous page.
    pub after: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    Added,
    Already,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DependencyError {
    /// A rule is broken (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant: one answer (404).
    NotFound,
    /// An SBOM link cannot be removed one by one (409).
    SbomLink,
    /// The project is archived and takes no writes (409).
    ProjectArchived,
    /// The cursor is not one this service made (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

impl From<PackageError> for DependencyError {
    fn from(_: PackageError) -> Self {
        Self::Unavailable
    }
}

pub trait DependencyRepository: ArchivedProjects {
    /// Whether the tenant has this service version.
    fn version_exists<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<bool, DependencyError>>;

    /// Links the target, or returns the existing manual link. `NotFound` if
    /// the version or the target does not exist in the tenant.
    fn add<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        target: NewTarget,
        actor: Actor,
        at: SystemTime,
    ) -> Fut<'a, Result<(DependencyItem, AddOutcome), DependencyError>>;

    /// By ID order. `NotFound` for an unknown version, and for a
    /// `parent_package_id` that is not part of the version's tree.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        query: &'a DependencyQuery,
    ) -> Fut<'a, Result<Vec<DependencyItem>, DependencyError>>;

    /// `NotFound` if the link is not of this version, `SbomLink` for an SBOM link.
    fn remove<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        dependency_id: &'a str,
    ) -> Fut<'a, Result<(), DependencyError>>;
}

#[derive(Clone)]
pub struct Dependencies {
    repository: Arc<dyn DependencyRepository>,
    packages: Packages,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

fn problem(pointer: &str, message: &str) -> DependencyError {
    DependencyError::Invalid(vec![FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }])
}

impl Dependencies {
    pub fn new(
        repository: Arc<dyn DependencyRepository>,
        packages: Packages,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            packages,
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
            resource: Some("dependency".to_owned()),
            resource_id: Some(id.to_owned()),
        });
    }

    pub async fn list(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        query: DependencyQuery,
    ) -> Result<Vec<DependencyItem>, DependencyError> {
        if !is_id(service_version_id) {
            return Err(DependencyError::NotFound);
        }
        if query
            .parent_package_id
            .as_deref()
            .is_some_and(|id| !is_id(id))
        {
            return Err(DependencyError::NotFound);
        }
        if query.after.as_deref().is_some_and(|id| !is_id(id)) {
            return Err(DependencyError::BadCursor);
        }
        self.repository
            .list(&context.tenant_id, service_version_id, &query)
            .await
    }

    pub async fn add(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        target: TargetInput,
    ) -> Result<(DependencyItem, AddOutcome), DependencyError> {
        if !is_id(service_version_id)
            || !self
                .repository
                .version_exists(&context.tenant_id, service_version_id)
                .await?
        {
            return Err(DependencyError::NotFound);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Version(service_version_id))
            .await
            .map_err(|_| DependencyError::Unavailable)?
        {
            return Err(DependencyError::ProjectArchived);
        }
        let target = match target {
            TargetInput::ServiceVersion { id } => {
                if !is_id(&id) {
                    return Err(problem(
                        "/target/serviceVersionId",
                        "must be a service version ID",
                    ));
                }
                if id == service_version_id {
                    return Err(problem(
                        "/target/serviceVersionId",
                        "a version cannot depend on itself",
                    ));
                }
                NewTarget::ServiceVersionId(id)
            }
            TargetInput::Package { purl } => {
                let parsed =
                    Purl::normalize(&purl).map_err(|e| problem("/target/purl", &e.to_string()))?;
                let Some(version) = parsed.version() else {
                    return Err(problem("/target/purl", "must include a version"));
                };
                let package = self
                    .packages
                    .register(
                        &context.tenant_id,
                        Some(&purl),
                        parsed.kind(),
                        parsed.name(),
                        version,
                    )
                    .await?;
                NewTarget::PackageId(package.id)
            }
        };
        let (item, outcome) = self
            .repository
            .add(
                &context.tenant_id,
                service_version_id,
                target,
                Actor::of(context),
                self.clock.now(),
            )
            .await?;
        if outcome == AddOutcome::Added {
            self.audited(context, &item.id);
        }
        Ok((item, outcome))
    }

    pub async fn remove(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        dependency_id: &str,
    ) -> Result<(), DependencyError> {
        if !is_id(service_version_id) || !is_id(dependency_id) {
            return Err(DependencyError::NotFound);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Version(service_version_id))
            .await
            .map_err(|_| DependencyError::Unavailable)?
        {
            return Err(DependencyError::ProjectArchived);
        }
        self.repository
            .remove(&context.tenant_id, service_version_id, dependency_id)
            .await?;
        self.audited(context, dependency_id);
        Ok(())
    }
}
