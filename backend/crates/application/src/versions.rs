//! Service versions (task T4.1, REQ-VER-001 to 005): the release unit, one built
//! version of a service.
//!
//! `put` is idempotent by `(service, version string)`: the first call creates
//! (201), later calls change only what the body names (200), and the same body
//! twice leaves everything, the ETag included, as it was. An archived version
//! is never changed by `put`. `update` follows the order the contract promises:
//! the resource (404), `If-Match` missing (428), malformed (400) or stale (412),
//! then the body (422).

use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    FieldProblem, SortKey, TenantId, VersionRule, VersionString, check_tags, sort_key,
    truncate_to_micros, unix_micros,
};

use crate::read_only::{ArchivedProjects, Owner};
use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, is_id, well_formed},
    services::{TAG_FILTERS_MAX, TagFilter},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Release notes are Markdown, at most this many characters.
pub const NOTES_MAX: usize = 65536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionItem {
    pub id: String,
    pub service_id: String,
    pub project_id: String,
    pub service_name: String,
    pub version: String,
    pub release_notes: Option<String>,
    pub tags: BTreeMap<String, String>,
    pub archived: bool,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub updated_at: Option<SystemTime>,
}

impl VersionItem {
    /// The strong validator: `updated_at` moves on every change. Quoted.
    pub fn etag(&self) -> String {
        format!(
            "\"{}\"",
            unix_micros(self.updated_at.unwrap_or(self.created_at))
        )
    }

    /// The value the list is sorted by: the stored version key, or microseconds since the epoch.
    pub fn sort_key(&self, sort: VersionSort) -> String {
        match sort {
            VersionSort::Version => sort_key(&self.version).key,
            VersionSort::CreatedAt => unix_micros(self.created_at).to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSort {
    CreatedAt,
    Version,
}

/// What a `put` names. Fields left `None` stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionPut {
    pub release_notes: Option<String>,
    pub tags: Option<BTreeMap<String, String>>,
}

/// What an update changes. Fields left `None` stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionPatch {
    pub release_notes: Option<String>,
    pub tags: Option<BTreeMap<String, String>>,
    pub archived: Option<bool>,
}

impl VersionPatch {
    /// Whether applying it would leave `current` different.
    pub fn changes(&self, current: &VersionItem) -> bool {
        self.release_notes
            .as_ref()
            .is_some_and(|notes| current.release_notes.as_ref() != Some(notes))
            || self.tags.as_ref().is_some_and(|tags| *tags != current.tags)
            || self
                .archived
                .is_some_and(|archived| archived != current.archived)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionError {
    /// A rule is broken; lists every field (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant: one answer (404).
    NotFound,
    /// The version is archived and `put` does not restore it (409, `version-archived`).
    Archived,
    /// The project is archived and takes no writes (409).
    ProjectArchived,
    /// Two writers created the same version at once. The use case retries as an update.
    Conflict,
    PreconditionRequired,
    BadIfMatch,
    PreconditionFailed,
    /// The cursor does not belong to this query (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

/// A search over the versions of one service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionQuery {
    pub include_archived: bool,
    /// `key` or `key:value`; all must match. Checked by the use case.
    pub tags: Vec<String>,
    pub sort: VersionSort,
    pub descending: bool,
    /// Page size; the repository returns up to `limit + 1` rows.
    pub limit: u32,
    /// Sort key and ID of the last row of the previous page.
    pub after: Option<(String, String)>,
}

impl VersionQuery {
    pub fn filters(&self) -> Vec<TagFilter> {
        self.tags
            .iter()
            .filter_map(|t| TagFilter::parse(t))
            .collect()
    }
}

/// A version to store, after the rules were checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRecord {
    pub service_id: String,
    pub version: String,
    pub sort: SortKey,
    pub release_notes: Option<String>,
    pub tags: BTreeMap<String, String>,
    pub actor: Actor,
    pub at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionChange {
    pub patch: VersionPatch,
    pub actor: Actor,
    pub at: SystemTime,
}

/// What the repository finds for a `(service, version)` pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    NoService,
    Missing,
    Found(Box<VersionItem>),
}

/// Where versions are kept. Every call is for one tenant; a row of another
/// tenant is never visible, even by ID.
pub trait VersionRepository: ArchivedProjects {
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        version: &'a str,
    ) -> Fut<'a, Result<Lookup, VersionError>>;

    /// `NotFound` if the service is not in the tenant; `Conflict` if the version exists.
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: VersionRecord,
    ) -> Fut<'a, Result<VersionItem, VersionError>>;

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<VersionItem>, VersionError>>;

    /// The versions among `ids` that are in the tenant, in any order.
    fn get_many<'a>(
        &'a self,
        tenant: &'a TenantId,
        ids: &'a [String],
    ) -> Fut<'a, Result<Vec<VersionItem>, VersionError>>;

    /// Versions of the service matching `query`, in its order, at most
    /// `limit + 1`. `NotFound` if the service is not in the tenant.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        query: &'a VersionQuery,
    ) -> Fut<'a, Result<Vec<VersionItem>, VersionError>>;

    /// The write of a caller who did not send `If-Match`: the last one wins.
    /// Holding the version locked, it refuses an archived one, leaves an
    /// unchanged one alone and otherwise applies `change`, at a time after the
    /// version's last one. `true` if it changed something.
    fn overwrite<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        change: VersionChange,
    ) -> Fut<'a, Result<(VersionItem, bool), VersionError>>;

    /// Applies `change` if the ETag is still `expected_etag`, in one step.
    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: VersionChange,
    ) -> Fut<'a, Result<VersionItem, VersionError>>;
}

pub(crate) fn check_body(
    notes: Option<&str>,
    tags: Option<&BTreeMap<String, String>>,
) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if notes.is_some_and(|n| n.chars().count() > NOTES_MAX) {
        problems.push(FieldProblem {
            pointer: "/releaseNotes".to_owned(),
            message: "at most 65536 characters".to_owned(),
        });
    }
    if let Some(tags) = tags {
        problems.extend(check_tags("/tags", tags));
    }
    problems
}

/// The ETag is the update time, so it must move on every change.
pub fn change_time(now: SystemTime, current: &VersionItem) -> SystemTime {
    let last = current.updated_at.unwrap_or(current.created_at);
    now.max(last + Duration::from_micros(1))
}

/// The version use cases.
pub struct Versions {
    repository: Arc<dyn VersionRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

impl Versions {
    pub fn new(
        repository: Arc<dyn VersionRepository>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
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
            resource: Some("service_version".to_owned()),
            resource_id: Some(id.to_owned()),
        });
    }

    fn actor(context: &AuthContext) -> Actor {
        Actor::of(context)
    }

    fn next_time(&self, current: &VersionItem) -> SystemTime {
        change_time(truncate_to_micros(self.clock.now()), current)
    }

    /// Creates or updates a version by its string. `true` if it was created.
    /// `if_match`, when sent, is checked first, then the archived rule.
    pub async fn put(
        &self,
        context: &AuthContext,
        service_id: &str,
        version: &str,
        if_match: Option<&str>,
        input: VersionPut,
    ) -> Result<(VersionItem, bool), VersionError> {
        if !is_id(service_id) {
            return Err(VersionError::NotFound);
        }
        let mut problems = check_body(input.release_notes.as_deref(), input.tags.as_ref());
        if let Err(e) = VersionString::new(version) {
            problems.push(FieldProblem {
                pointer: "#/path/version".to_owned(),
                message: e.to_string(),
            });
        }
        if !problems.is_empty() {
            return Err(VersionError::Invalid(problems));
        }
        if let Some(expected) = if_match
            && !well_formed(expected)
        {
            return Err(VersionError::BadIfMatch);
        }
        // A lost race on creation turns into an update of the winner's row.
        for _ in 0..2 {
            match self
                .repository
                .find(&context.tenant_id, service_id, version)
                .await?
            {
                Lookup::NoService => return Err(VersionError::NotFound),
                Lookup::Missing => {
                    if if_match.is_some() {
                        return Err(VersionError::PreconditionFailed);
                    }
                    if self
                        .repository
                        .in_archived_project(&context.tenant_id, Owner::Service(service_id))
                        .await
                        .map_err(|_| VersionError::Unavailable)?
                    {
                        return Err(VersionError::ProjectArchived);
                    }
                    let record = VersionRecord {
                        service_id: service_id.to_owned(),
                        version: version.to_owned(),
                        sort: sort_key(version),
                        release_notes: input.release_notes.clone(),
                        tags: input.tags.clone().unwrap_or_default(),
                        actor: Self::actor(context),
                        at: truncate_to_micros(self.clock.now()),
                    };
                    match self.repository.create(&context.tenant_id, record).await {
                        Ok(made) => {
                            self.audited(context, &made.id);
                            return Ok((made, true));
                        }
                        Err(VersionError::Conflict) => continue,
                        Err(other) => return Err(other),
                    }
                }
                Lookup::Found(current) => {
                    let current = *current;
                    if if_match.is_some_and(|e| e != current.etag()) {
                        return Err(VersionError::PreconditionFailed);
                    }
                    if self
                        .repository
                        .in_archived_project(&context.tenant_id, Owner::Service(service_id))
                        .await
                        .map_err(|_| VersionError::Unavailable)?
                    {
                        return Err(VersionError::ProjectArchived);
                    }
                    if current.archived {
                        return Err(VersionError::Archived);
                    }
                    let patch = VersionPatch {
                        release_notes: input.release_notes.clone(),
                        tags: input.tags.clone(),
                        archived: None,
                    };
                    if !patch.changes(&current) {
                        return Ok((current, false));
                    }
                    let change = VersionChange {
                        patch,
                        actor: Self::actor(context),
                        at: self.next_time(&current),
                    };
                    let (updated, changed) = if if_match.is_some() {
                        let updated = self
                            .repository
                            .update(&context.tenant_id, &current.id, &current.etag(), change)
                            .await?;
                        (updated, true)
                    } else {
                        // Not tied to what was read above: parallel pipeline
                        // jobs must not fail each other (#261).
                        self.repository
                            .overwrite(&context.tenant_id, &current.id, change)
                            .await?
                    };
                    if changed {
                        self.audited(context, &updated.id);
                    }
                    return Ok((updated, false));
                }
            }
        }
        Err(VersionError::Conflict)
    }

    pub async fn get(&self, context: &AuthContext, id: &str) -> Result<VersionItem, VersionError> {
        if !is_id(id) {
            return Err(VersionError::NotFound);
        }
        self.repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(VersionError::NotFound)
    }

    /// [`Self::get`] of many versions in one read, in the order of `ids`.
    /// `NotFound` if any of them is not in the tenant.
    pub async fn get_many(
        &self,
        context: &AuthContext,
        ids: &[String],
    ) -> Result<Vec<VersionItem>, VersionError> {
        if !ids.iter().all(|id| is_id(id)) {
            return Err(VersionError::NotFound);
        }
        let mut found: HashMap<String, VersionItem> = self
            .repository
            .get_many(&context.tenant_id, ids)
            .await?
            .into_iter()
            .map(|version| (version.id.clone(), version))
            .collect();
        ids.iter()
            .map(|id| found.remove(id).ok_or(VersionError::NotFound))
            .collect()
    }

    /// `if_match` is the raw header value, if the request had one.
    pub async fn update(
        &self,
        context: &AuthContext,
        id: &str,
        if_match: Option<&str>,
        patch: VersionPatch,
    ) -> Result<VersionItem, VersionError> {
        let current = self.get(context, id).await?;
        let expected = if_match.ok_or(VersionError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(VersionError::BadIfMatch);
        }
        if expected != current.etag() {
            return Err(VersionError::PreconditionFailed);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Version(id))
            .await
            .map_err(|_| VersionError::Unavailable)?
        {
            return Err(VersionError::ProjectArchived);
        }
        let mut problems = check_body(patch.release_notes.as_deref(), patch.tags.as_ref());
        if patch == VersionPatch::default() {
            problems.push(FieldProblem {
                pointer: String::new(),
                message: "at least one field".to_owned(),
            });
        }
        if !problems.is_empty() {
            return Err(VersionError::Invalid(problems));
        }
        let change = VersionChange {
            patch,
            actor: Self::actor(context),
            at: self.next_time(&current),
        };
        let updated = self
            .repository
            .update(&context.tenant_id, id, expected, change)
            .await?;
        self.audited(context, &updated.id);
        Ok(updated)
    }

    /// One page of versions (the repository returns up to `limit + 1` rows).
    pub async fn list(
        &self,
        context: &AuthContext,
        service_id: &str,
        query: VersionQuery,
    ) -> Result<Vec<VersionItem>, VersionError> {
        if !is_id(service_id) {
            return Err(VersionError::NotFound);
        }
        if query.tags.len() > TAG_FILTERS_MAX {
            return Err(VersionError::Invalid(vec![FieldProblem {
                pointer: "#/query/tag".to_owned(),
                message: "at most 10 tag filters".to_owned(),
            }]));
        }
        if query.tags.iter().any(|t| TagFilter::parse(t).is_none()) {
            return Err(VersionError::Invalid(vec![FieldProblem {
                pointer: "#/query/tag".to_owned(),
                message: "use key or key:value with a valid key and a value up to 256 characters"
                    .to_owned(),
            }]));
        }
        if let Some((key, id)) = &query.after {
            let key_ok = match query.sort {
                VersionSort::CreatedAt => key.parse::<i64>().is_ok(),
                VersionSort::Version => key.starts_with("A") || key.starts_with("B#"),
            };
            if !is_id(id) || !key_ok {
                return Err(VersionError::BadCursor);
            }
        }
        self.repository
            .list(&context.tenant_id, service_id, &query)
            .await
    }
}

/// Why a new version may not be created under the service's rule (REQ-VER-012).
/// Repositories call this in the transaction that would insert the version.
pub fn rule_problem(
    rule: Option<&VersionRule>,
    pointer: &str,
    version: &str,
) -> Option<FieldProblem> {
    rule.filter(|r| !r.allows(version)).map(|r| FieldProblem {
        pointer: pointer.to_owned(),
        message: r.requirement(),
    })
}
