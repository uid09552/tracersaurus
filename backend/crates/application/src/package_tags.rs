//! Package tags (task T8.3, REQ-PKG-004): a `user` replaces the tags of a
//! package, for example with a link to its license or source files. The ETag
//! is the package's `rev`, which every change bumps.
//!
//! Order of checks: the package (404), `If-Match` missing (428), malformed
//! (400) or stale (412), then the tags (422).

use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::{FieldProblem, TenantId, check_tags};

use crate::{
    auth::AuthContext,
    package_search::{PackageSearchRepository, PackageView, SearchError},
    ports::{AuditAction, AuditEvent, AuditLog},
    projects::{is_id, well_formed},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageTagError {
    /// A tag breaks a rule (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant (404).
    NotFound,
    PreconditionRequired,
    BadIfMatch,
    PreconditionFailed,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

impl From<SearchError> for PackageTagError {
    fn from(error: SearchError) -> Self {
        match error {
            SearchError::NotFound => Self::NotFound,
            _ => Self::Unavailable,
        }
    }
}

pub trait PackageTagRepository: PackageSearchRepository {
    /// Replaces the tags and bumps `rev` if it is still `expected_rev`, in one
    /// step: `NotFound` for an unknown package, `PreconditionFailed` if the
    /// counter moved.
    fn set_tags<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_rev: i64,
        tags: &'a BTreeMap<String, String>,
    ) -> Fut<'a, Result<PackageView, PackageTagError>>;
}

#[derive(Clone)]
pub struct PackageTags {
    repository: Arc<dyn PackageTagRepository>,
    audit: Arc<dyn AuditLog>,
}

fn rev_of(etag: &str) -> Option<i64> {
    etag.strip_prefix('"')?.strip_suffix('"')?.parse().ok()
}

impl PackageTags {
    pub fn new(repository: Arc<dyn PackageTagRepository>, audit: Arc<dyn AuditLog>) -> Self {
        Self { repository, audit }
    }

    /// `if_match` is the raw header value, if the request had one.
    pub async fn set(
        &self,
        context: &AuthContext,
        id: &str,
        if_match: Option<&str>,
        tags: BTreeMap<String, String>,
    ) -> Result<PackageView, PackageTagError> {
        if !is_id(id) {
            return Err(PackageTagError::NotFound);
        }
        let current = self
            .repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(PackageTagError::NotFound)?;
        let expected = if_match.ok_or(PackageTagError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(PackageTagError::BadIfMatch);
        }
        // A well-formed ETag that is not a counter can never be current.
        if rev_of(expected) != Some(current.rev) {
            return Err(PackageTagError::PreconditionFailed);
        }
        let problems = check_tags("/tags", &tags);
        if !problems.is_empty() {
            return Err(PackageTagError::Invalid(problems));
        }
        let updated = self
            .repository
            .set_tags(&context.tenant_id, id, current.rev, &tags)
            .await?;
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some("package".to_owned()),
            resource_id: Some(id.to_owned()),
        });
        Ok(updated)
    }
}
