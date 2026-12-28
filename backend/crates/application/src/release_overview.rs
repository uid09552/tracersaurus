//! The releases overview (`listReleases` and `getRelease`, REQ-REL-001 to 004):
//! one entry per service version with its status and the releases directly
//! before and after it.
//!
//! Which versions are in a range is decided as in the schedule, stage states as
//! in the version status ([`statuses`]), so the tabs of the page never
//! disagree. The status and link rules are pure functions of the domain.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, HashMap},
    future::Future,
    pin::Pin,
    sync::Arc,
};

use tracersaurus_domain::{
    Comparison, FieldProblem, LinkState, ReleaseStage, ReleaseStatus, TenantId, is_due_soon,
    link_state, next_stage, release_status, sort_key, utc_date,
};

use crate::{
    auth::AuthContext,
    ports::Clock,
    projects::is_id,
    schedule::{SCAN_MAX, SchedulePair, ScheduleScan, check_range, has_entry},
    stage_events::{Overview, StageStatusItem, statuses},
    stage_rules::Requirement,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The most releases one list request works on; more is a 422.
pub const RELEASES_MAX: usize = 5_000;
/// The most links read and returned per release and side.
pub const LINKS_MAX: usize = 100;
/// A service name is compared and kept in a cursor to this many characters, so
/// that a cursor stays within its 512.
const SORT_NAME_MAX: usize = 60;
pub const LIMIT_MAX: u32 = 50;
pub const LIMIT_DEFAULT: u32 = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseOverviewError {
    /// The range is not acceptable, or too much would be examined (422).
    Invalid(Vec<FieldProblem>),
    /// The cursor was not made for this query today (400).
    BadCursor,
    /// Unknown, or in another tenant (404).
    NotFound,
    /// The store cannot answer, or took too long (503).
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseSort {
    Date,
    ServiceName,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseQuery {
    /// `YYYY-MM-DD`, inclusive.
    pub from: String,
    pub to: String,
    pub project_id: Option<String>,
    pub stage_id: Option<String>,
    pub status: Option<ReleaseStatus>,
    /// A literal, case-insensitive substring of service name, project name or version.
    pub q: Option<String>,
    pub sort: ReleaseSort,
    pub descending: bool,
    pub limit: u32,
    /// The cursor values of the last entry of the page before.
    pub after: Option<Vec<String>>,
}

impl ReleaseQuery {
    /// A range with no filters, sorted by date.
    pub fn range(from: &str, to: &str) -> Self {
        Self {
            from: from.to_owned(),
            to: to.to_owned(),
            project_id: None,
            stage_id: None,
            status: None,
            q: None,
            sort: ReleaseSort::Date,
            descending: false,
            limit: LIMIT_DEFAULT,
            after: None,
        }
    }
}

/// Who a service version is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseHead {
    pub service_version_id: String,
    pub service_id: String,
    pub service_name: String,
    pub project_id: String,
    pub project_name: String,
    pub version: String,
    pub tags: BTreeMap<String, String>,
    /// The version, its service or its project is archived.
    pub withdrawn: bool,
}

/// A service version directly linked with another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRow {
    /// The release whose link this is.
    pub of_id: String,
    pub service_version_id: String,
    pub service_id: String,
    pub service_name: String,
    pub project_id: String,
    pub project_name: String,
    pub version: String,
    /// The version itself is archived.
    pub archived: bool,
    /// The version, its service or its project is archived.
    pub withdrawn: bool,
    pub manual: bool,
    pub sbom: bool,
}

/// The direct links of several releases. Per release and side at most
/// [`LINKS_MAX`] + 1 rows; one more than the most says that there are more.
/// Upstream they are the first by name, downstream any of them, so that very
/// many dependents are not all read. Downstream holds no withdrawn version.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkSet {
    pub upstream: Vec<LinkRow>,
    pub downstream: Vec<LinkRow>,
}

/// What the overview reads. Every read is bounded and tenant-scoped.
pub trait ReleaseOverviewRepository: Send + Sync {
    /// As [`crate::schedule::ScheduleRepository::scan`].
    fn scan<'a>(
        &'a self,
        tenant: &'a TenantId,
        scan: &'a ScheduleScan,
    ) -> Fut<'a, Result<Vec<SchedulePair>, ReleaseOverviewError>>;

    /// As [`crate::stage_events::StageEventRepository::overviews`].
    fn overviews<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<HashMap<String, Overview>, ReleaseOverviewError>>;

    /// The versions of the tenant among these.
    fn heads<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<Vec<ReleaseHead>, ReleaseOverviewError>>;

    fn links<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<LinkSet, ReleaseOverviewError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextStage {
    pub stage_id: String,
    pub stage_name: String,
    pub planned_date: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseLink {
    pub row: LinkRow,
    /// `None` when there is nothing to compare, or the release is withdrawn.
    pub comparison: Option<Comparison>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseSummary {
    pub head: ReleaseHead,
    pub stages: Vec<StageStatusItem>,
    pub status: ReleaseStatus,
    pub next_stage: Option<NextStage>,
    pub first_risk: Option<ReleaseLink>,
    pub upstream_count: usize,
    pub downstream_count: usize,
    pub links_truncated: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReleaseCounts {
    pub open: u32,
    pub overdue: u32,
    pub due_soon: u32,
    pub released: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasePage {
    pub items: Vec<ReleaseSummary>,
    /// Cursor values of the last item, when more follow.
    pub next: Option<Vec<String>>,
    pub counts: ReleaseCounts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseDetail {
    pub release: ReleaseSummary,
    pub upstream: Vec<ReleaseLink>,
    pub downstream: Vec<ReleaseLink>,
}

pub struct ReleaseOverview {
    repository: Arc<dyn ReleaseOverviewRepository>,
    clock: Arc<dyn Clock>,
}

impl ReleaseOverview {
    pub fn new(repository: Arc<dyn ReleaseOverviewRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    /// One page of the releases with a stage date in the range, and the counts
    /// of all of them before the status filter.
    pub async fn list(
        &self,
        context: &AuthContext,
        query: ReleaseQuery,
    ) -> Result<ReleasePage, ReleaseOverviewError> {
        check_range(&query.from, &query.to)
            .map_err(|problem| ReleaseOverviewError::Invalid(vec![problem]))?;
        let tenant = &context.tenant_id;
        let today = utc_date(self.clock.now());
        let binding = binding(&query, &today);
        // A cursor that cannot fit is refused before anything is read.
        let after = match &query.after {
            None => None,
            Some(values) => match values.as_slice() {
                [bound, key, id] if *bound == binding => Some((key.clone(), id.clone())),
                _ => return Err(ReleaseOverviewError::BadCursor),
            },
        };
        let matching = self.matching(tenant, &query, &today).await?;
        let ids: Vec<String> = matching.keys().cloned().collect();
        let mut counts = ReleaseCounts::default();
        let mut entries = Vec::new();
        let mut overviews = self.repository.overviews(tenant, &ids).await?;
        for (id, service_name) in &matching {
            // Removed since the scan.
            let Some(overview) = overviews.remove(id) else {
                continue;
            };
            let entry = Entry::of(&overview, &today);
            match entry.status {
                ReleaseStatus::Open => counts.open += 1,
                ReleaseStatus::Overdue => counts.overdue += 1,
                ReleaseStatus::Released => counts.released += 1,
            }
            let next = entry.next.as_ref().map(|n| n.planned_date.as_str());
            if is_due_soon(next, &today) {
                counts.due_soon += 1;
            }
            if query.status.is_some_and(|wanted| wanted != entry.status) {
                continue;
            }
            let key = match query.sort {
                ReleaseSort::Date => entry.day(),
                ReleaseSort::ServiceName => service_name.chars().take(SORT_NAME_MAX).collect(),
            };
            entries.push(((key, id.clone()), entry));
        }
        let descending = query.descending;
        let order = move |a: &(String, String), b: &(String, String)| {
            let found = a.cmp(b);
            if descending { found.reverse() } else { found }
        };
        if let Some(after) = &after {
            entries.retain(|(key, _)| order(key, after) == Ordering::Greater);
        }
        entries.sort_by(|(a, _), (b, _)| order(a, b));
        let limit = query.limit.clamp(1, LIMIT_MAX) as usize;
        let more = entries.len() > limit;
        entries.truncate(limit);
        let next = entries
            .last()
            .filter(|_| more)
            .map(|((key, id), _)| vec![binding, key.clone(), id.clone()]);
        let page: Vec<(String, Entry)> = entries
            .into_iter()
            .map(|((_, id), entry)| (id, entry))
            .collect();
        let items = self
            .summaries(tenant, page, &today)
            .await?
            .into_iter()
            .map(|(summary, _, _)| summary)
            .collect();
        Ok(ReleasePage {
            items,
            next,
            counts,
        })
    }

    /// One release with the releases directly before and after it. A withdrawn
    /// release is shown.
    pub async fn get(
        &self,
        context: &AuthContext,
        service_version_id: &str,
    ) -> Result<ReleaseDetail, ReleaseOverviewError> {
        if !is_id(service_version_id) {
            return Err(ReleaseOverviewError::NotFound);
        }
        let tenant = &context.tenant_id;
        let today = utc_date(self.clock.now());
        let ids = [service_version_id.to_owned()];
        let overview = self
            .repository
            .overviews(tenant, &ids)
            .await?
            .remove(service_version_id)
            .ok_or(ReleaseOverviewError::NotFound)?;
        let entry = Entry::of(&overview, &today);
        let page = vec![(service_version_id.to_owned(), entry)];
        let (release, upstream, mut downstream) = self
            .summaries(tenant, page, &today)
            .await?
            .pop()
            .ok_or(ReleaseOverviewError::NotFound)?;
        // Each downstream release is compared with this one.
        let consumers: Vec<String> = downstream
            .iter()
            .map(|link| link.row.service_version_id.clone())
            .collect();
        let consumers = self.repository.overviews(tenant, &consumers).await?;
        let own = release_stages(&overview);
        for link in &mut downstream {
            link.comparison = consumers.get(&link.row.service_version_id).and_then(|c| {
                link_state(
                    &release_stages(c),
                    &own,
                    link.row.project_id == release.head.project_id,
                    &today,
                )
            });
        }
        sort_links(&mut downstream);
        Ok(ReleaseDetail {
            release,
            upstream,
            downstream,
        })
    }

    /// The versions that have a schedule entry in the range and match the
    /// text, with their service names.
    async fn matching(
        &self,
        tenant: &TenantId,
        query: &ReleaseQuery,
        today: &str,
    ) -> Result<BTreeMap<String, String>, ReleaseOverviewError> {
        let too_many = || {
            ReleaseOverviewError::Invalid(vec![FieldProblem {
                pointer: "/".to_owned(),
                message: "too many releases to examine: narrow the range or add a filter"
                    .to_owned(),
            }])
        };
        let scan = ScheduleScan {
            from: query.from.clone(),
            to: query.to.clone(),
            project_id: query.project_id.clone(),
            service_id: None,
            stage_id: query.stage_id.clone(),
            version: None,
            include_archived: false,
            max_pairs: SCAN_MAX,
        };
        let pairs = self.repository.scan(tenant, &scan).await?;
        if pairs.len() > SCAN_MAX {
            return Err(too_many());
        }
        let needle = query.q.as_deref().map(str::to_lowercase);
        let matching: BTreeMap<String, String> = pairs
            .into_iter()
            .filter(|pair| has_entry(pair, &query.from, &query.to, today))
            .filter(|pair| {
                needle.as_deref().is_none_or(|n| {
                    [&pair.service_name, &pair.project_name, &pair.version]
                        .iter()
                        .any(|text| text.to_lowercase().contains(n))
                })
            })
            .map(|pair| (pair.service_version_id, pair.service_name))
            .collect();
        if matching.len() > RELEASES_MAX {
            return Err(too_many());
        }
        Ok(matching)
    }

    /// The releases of a page with their tags and links. Reads the links once
    /// for all of them, and the stages of every upstream release that is
    /// compared once. The downstream links come back without a state.
    async fn summaries(
        &self,
        tenant: &TenantId,
        page: Vec<(String, Entry)>,
        today: &str,
    ) -> Result<Vec<(ReleaseSummary, Vec<ReleaseLink>, Vec<ReleaseLink>)>, ReleaseOverviewError>
    {
        let ids: Vec<String> = page.iter().map(|(id, _)| id.clone()).collect();
        let mut heads: HashMap<String, ReleaseHead> = self
            .repository
            .heads(tenant, &ids)
            .await?
            .into_iter()
            .map(|head| (head.service_version_id.clone(), head))
            .collect();
        let links = self.repository.links(tenant, &ids).await?;
        let mut upstream = by_release(links.upstream);
        let mut downstream = by_release(links.downstream);
        // Only a release with something planned has something to compare.
        let providers: BTreeSet<String> = page
            .iter()
            .filter(|(_, entry)| entry.next.is_some())
            .filter_map(|(id, _)| upstream.get(id))
            .flat_map(|(rows, _)| rows)
            .filter(|row| !row.withdrawn)
            .map(|row| row.service_version_id.clone())
            .collect();
        let providers: Vec<String> = providers.into_iter().collect();
        let providers: HashMap<String, Vec<ReleaseStage>> = self
            .repository
            .overviews(tenant, &providers)
            .await?
            .iter()
            .map(|(id, overview)| (id.clone(), release_stages(overview)))
            .collect();
        let mut found = Vec::with_capacity(page.len());
        for (id, entry) in page {
            let Some(head) = heads.remove(&id) else {
                continue;
            };
            let (up, up_cut) = upstream.remove(&id).unwrap_or_default();
            let (down, down_cut) = downstream.remove(&id).unwrap_or_default();
            let mut up: Vec<ReleaseLink> = up
                .into_iter()
                .map(|row| {
                    let comparison = providers
                        .get(&row.service_version_id)
                        .filter(|_| !row.withdrawn)
                        .and_then(|provider| {
                            link_state(
                                &entry.rules,
                                provider,
                                row.project_id == head.project_id,
                                today,
                            )
                        });
                    ReleaseLink { row, comparison }
                })
                .collect();
            sort_links(&mut up);
            let summary = ReleaseSummary {
                first_risk: up.first().filter(|link| at_risk(link)).cloned(),
                upstream_count: up.len(),
                downstream_count: down.len(),
                links_truncated: up_cut || down_cut,
                head,
                stages: entry.stages,
                status: entry.status,
                next_stage: entry.next,
            };
            let down = down
                .into_iter()
                .map(|row| ReleaseLink {
                    row,
                    comparison: None,
                })
                .collect();
            found.push((summary, up, down));
        }
        Ok(found)
    }
}

/// A release as read from its stage events.
struct Entry {
    stages: Vec<StageStatusItem>,
    rules: Vec<ReleaseStage>,
    status: ReleaseStatus,
    next: Option<NextStage>,
}

impl Entry {
    fn of(overview: &Overview, today: &str) -> Self {
        let rules = release_stages(overview);
        Self {
            stages: statuses(overview).0,
            status: release_status(&rules, today),
            next: next_stage(&rules).and_then(|stage| {
                Some(NextStage {
                    stage_id: stage.stage_id.clone(),
                    stage_name: stage.stage_name.clone(),
                    planned_date: stage.planned_date.clone()?,
                })
            }),
            rules,
        }
    }

    /// The day the release is sorted by: its next stage, else its latest
    /// release (UTC). Empty with neither.
    fn day(&self) -> String {
        match &self.next {
            Some(next) => next.planned_date.clone(),
            None => self
                .stages
                .iter()
                .filter_map(|stage| stage.actual_at)
                .max()
                .map(utc_date)
                .unwrap_or_default(),
        }
    }
}

fn release_stages(overview: &Overview) -> Vec<ReleaseStage> {
    // `statuses` answers in the order of `overview.stages`.
    overview
        .stages
        .iter()
        .zip(statuses(overview).0)
        .map(|(stage, status)| ReleaseStage {
            stage_id: status.stage_id,
            stage_name: status.stage_name,
            release_of_record: stage.release_of_record,
            mandatory: status.requirement == Requirement::Mandatory,
            state: status.state,
            planned_date: status.planned_date,
            rolled_back: status.rolled_back_at.is_some(),
        })
        .collect()
}

/// The rows of each release, at most [`LINKS_MAX`], and whether there were more.
fn by_release(rows: Vec<LinkRow>) -> HashMap<String, (Vec<LinkRow>, bool)> {
    let mut found: HashMap<String, (Vec<LinkRow>, bool)> = HashMap::new();
    for row in rows {
        let (kept, cut) = found.entry(row.of_id.clone()).or_default();
        if kept.len() < LINKS_MAX {
            kept.push(row);
        } else {
            *cut = true;
        }
    }
    found
}

fn at_risk(link: &ReleaseLink) -> bool {
    link.comparison
        .as_ref()
        .is_some_and(|c| c.state == LinkState::AtRisk)
}

/// Risks first, then by name.
fn sort_links(links: &mut [ReleaseLink]) {
    links.sort_by_cached_key(|link| {
        let row = &link.row;
        let version = sort_key(&row.version);
        (
            !at_risk(link),
            row.service_name.clone(),
            row.project_name.clone(),
            (version.parseable, version.key),
            row.service_version_id.clone(),
        )
    });
}

/// What a cursor is bound to: every filter, the order and the day. A cursor is
/// no credential, so a short digest (FNV-1a) is enough.
fn binding(query: &ReleaseQuery, today: &str) -> String {
    let parts = [
        today,
        &query.from,
        &query.to,
        query.project_id.as_deref().unwrap_or_default(),
        query.stage_id.as_deref().unwrap_or_default(),
        query.status.map_or("", ReleaseStatus::as_str),
        query.q.as_deref().unwrap_or_default(),
        match query.sort {
            ReleaseSort::Date => "date",
            ReleaseSort::ServiceName => "serviceName",
        },
        if query.descending { "-" } else { "+" },
    ];
    let digest = parts
        .iter()
        .flat_map(|part| part.bytes().chain([0]))
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    format!("{digest:016x}")
}
