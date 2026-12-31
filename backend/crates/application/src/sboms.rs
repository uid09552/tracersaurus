//! SBOM upload and history (task T7.1, REQ-SBOM-001 to REQ-SBOM-006). The
//! bytes are stored unchanged and keyed by their SHA-256; every upload that
//! changes something is a revision of the service version. Parsing is the
//! worker's job (T7.2); until then a new revision is `pending`.
//!
//! Order of checks for an upload: the version (404), the media type (415),
//! the document header (422), an archived version (409). The size limit (413)
//! is applied before any of these, at the edge.

use std::{future::Future, pin::Pin, sync::Arc, time::SystemTime};

use tracersaurus_domain::{FieldProblem, TenantId};

use crate::read_only::{ArchivedProjects, Owner};
use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog},
    projects::{Actor, is_id},
    quotas::{QuotaError, QuotaExceeded, Quotas, Resource},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const CYCLONEDX: &str = "application/vnd.cyclonedx+json";
pub const SPDX: &str = "application/spdx+json";
/// The size limit, in bytes (REQ-SBOM-005).
pub const MAX_BYTES: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SbomFormat {
    Cyclonedx,
    Spdx,
}

impl SbomFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cyclonedx => "cyclonedx",
            Self::Spdx => "spdx",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "cyclonedx" => Some(Self::Cyclonedx),
            "spdx" => Some(Self::Spdx),
            _ => None,
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Cyclonedx => CYCLONEDX,
            Self::Spdx => SPDX,
        }
    }

    fn of_media_type(value: &str) -> Option<Self> {
        let base = value.split(';').next().unwrap_or("").trim();
        if base.eq_ignore_ascii_case(CYCLONEDX) {
            Some(Self::Cyclonedx)
        } else if base.eq_ignore_ascii_case(SPDX) {
            Some(Self::Spdx)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SbomStatus {
    Pending,
    Parsed,
    Failed,
}

impl SbomStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Parsed => "parsed",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "parsed" => Some(Self::Parsed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// What the document says about itself, read from its top-level fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SbomHeader {
    pub format: SbomFormat,
    pub spec_version: String,
}

/// Why a revision failed: a problem title and detail, never a stack trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SbomFailure {
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SbomItem {
    pub id: String,
    pub service_version_id: String,
    pub format: SbomFormat,
    pub spec_version: Option<String>,
    /// Lower-case hex.
    pub sha256: String,
    pub size_bytes: i64,
    pub status: SbomStatus,
    pub component_count: Option<i32>,
    pub licenses: Vec<String>,
    pub error: Option<SbomFailure>,
    pub current: bool,
    pub uploaded_at: SystemTime,
    pub uploaded_by: Actor,
}

/// The stored bytes of a revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SbomContent {
    pub bytes: Vec<u8>,
    pub media_type: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOutcome {
    /// Identical bytes were already there; nothing changed (200).
    Existing,
    /// A new revision (202).
    Created,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSbom {
    pub bytes: Vec<u8>,
    pub header: SbomHeader,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SbomError {
    /// A per-tenant limit is reached (429, 413 for stored bytes).
    QuotaExceeded(QuotaExceeded),
    /// Unknown, or in another tenant (404).
    NotFound,
    /// The version is archived (409).
    Archived,
    /// The project is archived and takes no writes (409).
    ProjectArchived,
    /// Not one of the two SBOM media types (415).
    UnsupportedMediaType,
    /// The document does not match its media type or version range (422).
    Invalid(Vec<FieldProblem>),
    /// The cursor is not one this service made (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

impl From<QuotaError> for SbomError {
    fn from(error: QuotaError) -> Self {
        match error {
            QuotaError::Exceeded(exceeded) => Self::QuotaExceeded(exceeded),
            QuotaError::Unavailable => Self::Unavailable,
        }
    }
}

/// Position in the list: the upload time in microseconds and the ID.
pub type SbomAfter = (i64, String);

pub trait SbomRepository: ArchivedProjects {
    /// `Some(archived)` for a version of the tenant, `None` otherwise.
    fn version_state<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Option<bool>, SbomError>>;

    /// Stores the file if it is new and records a revision, or finds the
    /// existing one, in one step:
    ///
    /// * the current revision's bytes, or those of a pending or failed
    ///   revision: that revision, `Existing`;
    /// * bytes parsed before and not current: a new current revision that
    ///   copies the parse result;
    /// * anything else: a new `pending` revision.
    fn store<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        sbom: NewSbom,
        actor: Actor,
    ) -> Fut<'a, Result<(SbomItem, StoreOutcome), SbomError>>;

    /// Newest first, `limit` rows after `after`.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        limit: u32,
        after: Option<&'a SbomAfter>,
    ) -> Fut<'a, Result<Vec<SbomItem>, SbomError>>;

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<SbomItem>, SbomError>>;

    fn content<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<SbomContent>, SbomError>>;
}

#[derive(Clone)]
pub struct Sboms {
    quotas: Option<Arc<Quotas>>,
    repository: Arc<dyn SbomRepository>,
    audit: Arc<dyn AuditLog>,
}

fn problem(message: &str) -> SbomError {
    SbomError::Invalid(vec![FieldProblem {
        pointer: String::new(),
        message: message.to_owned(),
    }])
}

/// The spec versions the parsers support (REQ-SBOM-002).
fn supported(format: SbomFormat, version: &str) -> bool {
    match format {
        SbomFormat::Cyclonedx => ["1.4", "1.5", "1.6", "1.7"].contains(&version),
        SbomFormat::Spdx => ["SPDX-2.2", "SPDX-2.3"].contains(&version),
    }
}

impl Sboms {
    /// Enforces the per-tenant limits of task T1.15.
    #[must_use]
    pub fn with_quotas(mut self, quotas: Arc<Quotas>) -> Self {
        self.quotas = Some(quotas);
        self
    }

    pub fn new(repository: Arc<dyn SbomRepository>, audit: Arc<dyn AuditLog>) -> Self {
        Self {
            quotas: None,
            repository,
            audit,
        }
    }

    /// `read_header` looks at the document without building it; it returns
    /// the format and spec version it declares, or what is wrong with it.
    pub async fn upload(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        media_type: &str,
        bytes: Vec<u8>,
        read_header: impl FnOnce(&[u8]) -> Result<SbomHeader, String>,
    ) -> Result<(SbomItem, StoreOutcome), SbomError> {
        if !is_id(service_version_id) {
            return Err(SbomError::NotFound);
        }
        let archived = self
            .repository
            .version_state(&context.tenant_id, service_version_id)
            .await?
            .ok_or(SbomError::NotFound)?;
        let declared =
            SbomFormat::of_media_type(media_type).ok_or(SbomError::UnsupportedMediaType)?;
        if bytes.is_empty() {
            return Err(problem("the file is empty"));
        }
        if bytes.len() > MAX_BYTES {
            return Err(problem("the file is larger than 10 MiB"));
        }
        let header = read_header(&bytes).map_err(|message| problem(&message))?;
        if header.format != declared {
            return Err(problem(&format!(
                "the document is {}, but the content type says {}",
                header.format.as_str(),
                declared.as_str()
            )));
        }
        if !supported(header.format, &header.spec_version) {
            return Err(problem(&format!(
                "unsupported spec version {}; supported: CycloneDX 1.4 to 1.7, SPDX 2.2 and 2.3",
                header.spec_version
            )));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Version(service_version_id))
            .await
            .map_err(|_| SbomError::Unavailable)?
        {
            return Err(SbomError::ProjectArchived);
        }
        if archived {
            return Err(SbomError::Archived);
        }
        if let Some(quotas) = &self.quotas {
            quotas
                .check(context, Resource::Sboms, 1)
                .await
                .map_err(SbomError::from)?;
            quotas
                .check(context, Resource::SbomBytes, bytes.len() as u64)
                .await
                .map_err(SbomError::from)?;
        }
        let (item, outcome) = self
            .repository
            .store(
                &context.tenant_id,
                service_version_id,
                NewSbom { bytes, header },
                Actor::of(context),
            )
            .await?;
        if outcome == StoreOutcome::Created {
            self.audit.record(&AuditEvent {
                action: AuditAction::Write,
                success: true,
                tenant_id: Some(context.tenant_id.to_string()),
                user: Some(context.user_id.clone()),
                trace_id: None,
                resource: Some("sbom".to_owned()),
                resource_id: Some(item.id.clone()),
            });
        }
        Ok((item, outcome))
    }

    pub async fn list(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        limit: u32,
        after: Option<SbomAfter>,
    ) -> Result<Vec<SbomItem>, SbomError> {
        if !is_id(service_version_id) {
            return Err(SbomError::NotFound);
        }
        if after.as_ref().is_some_and(|(_, id)| !is_id(id)) {
            return Err(SbomError::BadCursor);
        }
        if self
            .repository
            .version_state(&context.tenant_id, service_version_id)
            .await?
            .is_none()
        {
            return Err(SbomError::NotFound);
        }
        self.repository
            .list(
                &context.tenant_id,
                service_version_id,
                limit,
                after.as_ref(),
            )
            .await
    }

    pub async fn get(&self, context: &AuthContext, id: &str) -> Result<SbomItem, SbomError> {
        if !is_id(id) {
            return Err(SbomError::NotFound);
        }
        self.repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(SbomError::NotFound)
    }

    pub async fn content(&self, context: &AuthContext, id: &str) -> Result<SbomContent, SbomError> {
        if !is_id(id) {
            return Err(SbomError::NotFound);
        }
        self.repository
            .content(&context.tenant_id, id)
            .await?
            .ok_or(SbomError::NotFound)
    }
}
