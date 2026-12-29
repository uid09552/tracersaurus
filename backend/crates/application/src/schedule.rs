//! The schedule (task T5.1, REQ-SCH-001 to 004): planned and actual stage dates
//! in a date range, one entry per (service version, stage).
//!
//! The repository returns the candidate (version, stage) pairs with their
//! events; this module derives state, planned date and lateness with the same
//! rules as the version status ([`derive_status`]), then filters, sorts and
//! pages, so the calendar, the table and the version page never disagree.

use std::{cmp::Ordering, future::Future, pin::Pin, sync::Arc, time::SystemTime};

use tracersaurus_domain::{
    EventFacts, FieldProblem, StageState, TenantId, days_between, derive_status, is_date, is_late,
    planned_date, rfc3339, sort_key, utc_date,
};

use crate::{auth::AuthContext, ports::Clock};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A range spans at most this many days, both ends counted.
pub const RANGE_DAYS_MAX: i64 = 400;
/// The most (version, stage) pairs one request examines; more is a 422 that asks for a narrower query.
pub const SCAN_MAX: usize = 20_000;
pub const LIMIT_MAX: u32 = 200;
pub const LIMIT_DEFAULT: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleError {
    /// The range or the query is not acceptable (422).
    Invalid(Vec<FieldProblem>),
    /// The cursor is not one this schedule made (400).
    BadCursor,
    /// The store cannot answer (503).
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleSort {
    Date,
    ServiceName,
    ProjectName,
    Stage,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleQuery {
    /// `YYYY-MM-DD`, inclusive.
    pub from: String,
    pub to: String,
    pub project_id: Option<String>,
    pub service_id: Option<String>,
    pub stage_id: Option<String>,
    pub state: Option<StageState>,
    /// Exact version string.
    pub version: Option<String>,
    pub late: Option<bool>,
    /// A literal, case-insensitive substring of service, project, version or stage name.
    pub q: Option<String>,
    pub include_archived: bool,
    pub sort: ScheduleSort,
    pub descending: bool,
    pub limit: u32,
    /// The cursor values of the last entry of the page before.
    pub after: Option<Vec<String>>,
}

impl ScheduleQuery {
    /// A range with no filters, sorted by date.
    pub fn range(from: &str, to: &str) -> Self {
        Self {
            from: from.to_owned(),
            to: to.to_owned(),
            project_id: None,
            service_id: None,
            stage_id: None,
            state: None,
            version: None,
            late: None,
            q: None,
            include_archived: false,
            sort: ScheduleSort::Date,
            descending: false,
            limit: LIMIT_DEFAULT,
            after: None,
        }
    }
}

/// What the repository narrows by: the filters the database can apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleScan {
    pub from: String,
    pub to: String,
    pub project_id: Option<String>,
    pub service_id: Option<String>,
    pub stage_id: Option<String>,
    pub version: Option<String>,
    pub include_archived: bool,
    /// The most pairs to return; one more than this means "too many".
    pub max_pairs: usize,
}

/// A (service version, stage) pair that has a live event in or near the range,
/// with all of its events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulePair {
    pub service_version_id: String,
    pub service_id: String,
    pub service_name: String,
    pub project_id: String,
    pub project_name: String,
    pub version: String,
    pub archived: bool,
    pub stage_id: String,
    pub stage_name: String,
    pub release_of_record: bool,
    pub events: Vec<EventFacts>,
}

pub trait ScheduleRepository: Send + Sync {
    /// The pairs of active projects, services and stages that have a live
    /// `planned` date in the range or a live `released` time on a day in it
    /// (UTC), with every event of each pair. A superset of the answer is fine:
    /// the use case re-checks. At most `max_pairs + 1` pairs.
    fn scan<'a>(
        &'a self,
        tenant: &'a TenantId,
        scan: &'a ScheduleScan,
    ) -> Fut<'a, Result<Vec<SchedulePair>, ScheduleError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleItem {
    pub service_version_id: String,
    pub service_id: String,
    pub service_name: String,
    pub project_id: String,
    pub project_name: String,
    pub version: String,
    pub stage_id: String,
    pub stage_name: String,
    pub release_of_record: bool,
    pub state: StageState,
    /// `YYYY-MM-DD`.
    pub planned_date: Option<String>,
    pub actual_at: Option<SystemTime>,
    /// Set while the released version is rolled back from the stage.
    pub rolled_back_at: Option<SystemTime>,
    pub late: bool,
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulePage {
    pub items: Vec<ScheduleItem>,
    /// Cursor values of the last item, when more follow.
    pub next: Option<Vec<String>>,
}

pub struct Schedule {
    repository: Arc<dyn ScheduleRepository>,
    clock: Arc<dyn Clock>,
}

fn invalid(pointer: &str, message: &str) -> ScheduleError {
    ScheduleError::Invalid(vec![FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }])
}

impl Schedule {
    pub fn new(repository: Arc<dyn ScheduleRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    pub async fn get(
        &self,
        context: &AuthContext,
        query: ScheduleQuery,
    ) -> Result<SchedulePage, ScheduleError> {
        check_range(&query.from, &query.to)
            .map_err(|problem| ScheduleError::Invalid(vec![problem]))?;
        let limit = query.limit.clamp(1, LIMIT_MAX) as usize;
        let scan = ScheduleScan {
            from: query.from.clone(),
            to: query.to.clone(),
            project_id: query.project_id.clone(),
            service_id: query.service_id.clone(),
            stage_id: query.stage_id.clone(),
            version: query.version.clone(),
            include_archived: query.include_archived,
            max_pairs: SCAN_MAX,
        };
        let pairs = self.repository.scan(&context.tenant_id, &scan).await?;
        if pairs.len() > SCAN_MAX {
            return Err(invalid(
                "/",
                "too many entries to examine: narrow the range or add a filter",
            ));
        }
        let today = utc_date(self.clock.now());
        let needle = query.q.as_deref().map(str::to_lowercase);
        let mut keyed: Vec<(Vec<String>, ScheduleItem)> = pairs
            .iter()
            .filter_map(|pair| entry(pair, &today))
            .filter(|item| in_range(item, &query.from, &query.to))
            .filter(|item| query.state.is_none_or(|s| item.state == s))
            .filter(|item| query.late.is_none_or(|l| item.late == l))
            .filter(|item| {
                needle.as_deref().is_none_or(|n| {
                    [
                        &item.service_name,
                        &item.project_name,
                        &item.version,
                        &item.stage_name,
                    ]
                    .iter()
                    .any(|text| text.to_lowercase().contains(n))
                })
            })
            .map(|item| (cursor_values(&item, query.sort), item))
            .collect();
        let descending = query.descending;
        let order = move |a: &[String], b: &[String]| {
            let found = a.cmp(b);
            if descending { found.reverse() } else { found }
        };
        if let Some(after) = &query.after {
            if after.len() != 3 {
                return Err(ScheduleError::BadCursor);
            }
            keyed.retain(|(key, _)| order(key, after) == Ordering::Greater);
        }
        keyed.sort_by(|(a, _), (b, _)| order(a, b));
        let more = keyed.len() > limit;
        keyed.truncate(limit);
        let next = if more {
            keyed.last().map(|(key, _)| key.clone())
        } else {
            None
        };
        Ok(SchedulePage {
            items: keyed.into_iter().map(|(_, item)| item).collect(),
            next,
        })
    }
}

/// Whether `from` to `to` (both inclusive) is a range a schedule read takes.
pub(crate) fn check_range(from: &str, to: &str) -> Result<(), FieldProblem> {
    let problem = |pointer: &str, message: &str| {
        Err(FieldProblem {
            pointer: pointer.to_owned(),
            message: message.to_owned(),
        })
    };
    if !is_date(from) {
        return problem("/from", "must be a date, YYYY-MM-DD");
    }
    if !is_date(to) {
        return problem("/to", "must be a date, YYYY-MM-DD");
    }
    match days_between(from, to) {
        Some(days) if days < 0 => problem("/to", "must not be before from"),
        Some(days) if days + 1 > RANGE_DAYS_MAX => problem("/to", "the range is at most 400 days"),
        _ => Ok(()),
    }
}

/// Whether the schedule has an entry for the pair in the range.
pub(crate) fn has_entry(pair: &SchedulePair, from: &str, to: &str, today: &str) -> bool {
    entry(pair, today).is_some_and(|item| in_range(&item, from, to))
}

/// The entry of one pair, or `None` if the stage has neither a date nor a release.
fn entry(pair: &SchedulePair, today: &str) -> Option<ScheduleItem> {
    let status = derive_status(&pair.events);
    let planned = planned_date(&pair.events);
    if planned.is_none() && status.actual_at.is_none() {
        return None;
    }
    let late = is_late(status.state, planned.as_deref(), status.actual_at, today);
    Some(ScheduleItem {
        service_version_id: pair.service_version_id.clone(),
        service_id: pair.service_id.clone(),
        service_name: pair.service_name.clone(),
        project_id: pair.project_id.clone(),
        project_name: pair.project_name.clone(),
        version: pair.version.clone(),
        stage_id: pair.stage_id.clone(),
        stage_name: pair.stage_name.clone(),
        release_of_record: pair.release_of_record,
        state: status.state,
        planned_date: planned,
        actual_at: status.actual_at,
        rolled_back_at: status.rolled_back_at,
        late,
        archived: pair.archived,
    })
}

fn in_range(item: &ScheduleItem, from: &str, to: &str) -> bool {
    let within = |date: &str| date >= from && date <= to;
    item.planned_date.as_deref().is_some_and(within)
        || item.actual_at.is_some_and(|at| within(&utc_date(at)))
}

/// The sort field, then the version and stage IDs as the tie-break, in the
/// order a cursor repeats them.
fn cursor_values(item: &ScheduleItem, sort: ScheduleSort) -> Vec<String> {
    let primary = match sort {
        ScheduleSort::Date => item
            .actual_at
            .map(rfc3339)
            .or_else(|| item.planned_date.clone())
            .unwrap_or_default(),
        ScheduleSort::ServiceName => item.service_name.clone(),
        ScheduleSort::ProjectName => item.project_name.clone(),
        ScheduleSort::Stage => item.stage_name.clone(),
        ScheduleSort::Version => {
            let key = sort_key(&item.version);
            format!("{}{}", u8::from(key.parseable), key.key)
        }
    };
    vec![
        primary,
        item.service_version_id.clone(),
        item.stage_id.clone(),
    ]
}
