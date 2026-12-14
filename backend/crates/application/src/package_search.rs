//! Package search, package detail and tag keys (task T8.1; REQ-PKG-001,
//! REQ-PKG-002). Read-only use cases over the tenant's packages.

use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::{FieldProblem, Purl, TenantId};

use crate::{
    auth::AuthContext,
    projects::is_id,
    services::{TAG_FILTERS_MAX, TagFilter},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const TEXT_MAX: usize = 200;
const KIND_MAX: usize = 32;
const VERSION_MAX: usize = 128;
const KEY_PREFIX_MAX: usize = 63;

/// A stored package, as the detail and the search show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageView {
    pub id: String,
    pub key: String,
    pub purl: Option<String>,
    pub purl_missing: bool,
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub tags: BTreeMap<String, String>,
    /// Service versions that contain it directly, archived ones not counted.
    pub dependent_count: i64,
    /// Bumped by every change of the package; the ETag.
    pub rev: i64,
}

impl PackageView {
    pub fn etag(&self) -> String {
        format!("\"{}\"", self.rev)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageSort {
    Name,
    Version,
}

/// What a `purl` filter asks for, after normalization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PurlMatch {
    /// The one package with this key.
    Exact(String),
    /// Every version of the package without a version in the key.
    AllVersions(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageQuery {
    /// The raw `purl` parameter; the use case turns it into `purl_match`.
    pub purl: Option<String>,
    pub q: Option<String>,
    pub kind: Option<String>,
    pub version: Option<String>,
    /// `key` or `key:value`; all must match.
    pub tags: Vec<String>,
    pub sort: PackageSort,
    pub descending: bool,
    pub limit: u32,
    /// The two sort values and the ID of the last row of the previous page.
    pub after: Option<(String, String, String)>,
    /// Set by the use case from `purl`.
    pub purl_match: Option<PurlMatch>,
}

impl PackageQuery {
    pub fn filters(&self) -> Vec<TagFilter> {
        self.tags
            .iter()
            .filter_map(|t| TagFilter::parse(t))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagScope {
    Services,
    ServiceVersions,
    Packages,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagKeyQuery {
    /// Without it, all three scopes.
    pub scope: Option<TagScope>,
    /// Lowercase key prefix.
    pub q: Option<String>,
    pub limit: u32,
    /// The last key of the previous page.
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagKeyUsage {
    pub key: String,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// A parameter is broken (400, naming the parameter).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant (404).
    NotFound,
    /// The cursor does not fit this query (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

pub trait PackageSearchRepository: Send + Sync {
    /// Up to `limit + 1` rows in the query's order.
    fn search<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a PackageQuery,
    ) -> Fut<'a, Result<Vec<PackageView>, SearchError>>;

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<PackageView>, SearchError>>;

    /// Up to `limit + 1` keys, in key order.
    fn tag_keys<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a TagKeyQuery,
    ) -> Fut<'a, Result<Vec<TagKeyUsage>, SearchError>>;
}

#[derive(Clone)]
pub struct PackageSearch {
    repository: Arc<dyn PackageSearchRepository>,
}

fn problem(pointer: &str, message: &str) -> FieldProblem {
    FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }
}

fn too_long(problems: &mut Vec<FieldProblem>, pointer: &str, value: Option<&str>, max: usize) {
    if value.is_some_and(|v| v.chars().count() > max) {
        problems.push(problem(pointer, &format!("at most {max} characters")));
    }
}

impl PackageSearch {
    pub fn new(repository: Arc<dyn PackageSearchRepository>) -> Self {
        Self { repository }
    }

    pub async fn search(
        &self,
        context: &AuthContext,
        mut query: PackageQuery,
    ) -> Result<Vec<PackageView>, SearchError> {
        let mut problems = Vec::new();
        too_long(&mut problems, "#/query/q", query.q.as_deref(), TEXT_MAX);
        too_long(
            &mut problems,
            "#/query/type",
            query.kind.as_deref(),
            KIND_MAX,
        );
        too_long(
            &mut problems,
            "#/query/version",
            query.version.as_deref(),
            VERSION_MAX,
        );
        if query.tags.len() > TAG_FILTERS_MAX {
            problems.push(problem("#/query/tag", "at most 10 tag filters"));
        } else if query.tags.iter().any(|t| TagFilter::parse(t).is_none()) {
            problems.push(problem(
                "#/query/tag",
                "use key or key:value with a valid key and a value up to 256 characters",
            ));
        }
        if let Some(text) = &query.purl {
            match Purl::normalize(text) {
                Ok(purl) if purl.version().is_some() => {
                    query.purl_match = Some(PurlMatch::Exact(purl.key().to_owned()));
                }
                Ok(purl) => {
                    query.purl_match = Some(PurlMatch::AllVersions(purl.key().to_owned()));
                }
                Err(error) => problems.push(problem("#/query/purl", &error.to_string())),
            }
        }
        if !problems.is_empty() {
            return Err(SearchError::Invalid(problems));
        }
        if query.after.as_ref().is_some_and(|(_, _, id)| !is_id(id)) {
            return Err(SearchError::BadCursor);
        }
        self.repository.search(&context.tenant_id, &query).await
    }

    pub async fn get(&self, context: &AuthContext, id: &str) -> Result<PackageView, SearchError> {
        if !is_id(id) {
            return Err(SearchError::NotFound);
        }
        self.repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(SearchError::NotFound)
    }

    pub async fn tag_keys(
        &self,
        context: &AuthContext,
        query: TagKeyQuery,
    ) -> Result<Vec<TagKeyUsage>, SearchError> {
        if query
            .q
            .as_deref()
            .is_some_and(|q| q.chars().count() > KEY_PREFIX_MAX)
        {
            return Err(SearchError::Invalid(vec![problem(
                "#/query/q",
                "at most 63 characters",
            )]));
        }
        self.repository.tag_keys(&context.tenant_id, &query).await
    }
}
