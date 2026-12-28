//! Stage events (task T4.2, REQ-EVT-001 to 010): the append-only history of what
//! happened to a service version at a stage, and the status derived from it.
//!
//! The rules live here, in [`decide`]. The repository only makes them atomic:
//! it locks the version, reads a [`Snapshot`], calls the decision once and
//! stores the result in the same transaction, so two conflicting writers are
//! serialized and exactly one succeeds.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    EventFacts, EventKind, FieldProblem, StageState, TenantId, alternates, derive_status, is_date,
    parse_rfc3339, publications, truncate_to_micros, unix_micros,
};

use crate::read_only::{ARCHIVED_PROJECT, ArchivedProjects, Owner};
use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, is_id},
    stage_rules::Requirement,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const REASON_MAX: usize = 1000;

/// Where an event came from: a pipeline with an API key, or a person in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventSource {
    Ci,
    Manual,
}

impl EventSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ci => "ci",
            Self::Manual => "manual",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageEventItem {
    pub id: String,
    pub service_version_id: String,
    pub project_id: String,
    pub stage_id: String,
    pub kind: EventKind,
    /// `YYYY-MM-DD`.
    pub planned_date: Option<String>,
    pub actual_at: Option<SystemTime>,
    pub reason: Option<String>,
    pub requirement_at_event: Option<Requirement>,
    pub supersedes: Option<String>,
    /// Derived: the event whose `supersedes` names this one.
    pub superseded_by: Option<String>,
    pub source: EventSource,
    pub recorded_at: SystemTime,
    pub recorded_by: Actor,
}

impl StageEventItem {
    pub(crate) fn facts(&self) -> EventFacts {
        EventFacts {
            kind: self.kind,
            planned_date: self.planned_date.clone(),
            actual_at: self.actual_at,
            recorded_at: self.recorded_at,
            superseded: self.superseded_by.is_some(),
        }
    }

    /// The value the history is ordered by: microseconds since the epoch.
    pub fn sort_key(&self) -> String {
        unix_micros(self.recorded_at).to_string()
    }
}

/// What a caller sends. Times stay as text: a replay compares them as sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStageEvent {
    pub stage_id: String,
    pub kind: EventKind,
    pub planned_date: Option<String>,
    pub actual_at: Option<String>,
    pub reason: Option<String>,
    pub supersedes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageEventError {
    /// A rule is broken; lists every field (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant: one answer (404).
    NotFound,
    /// The `Idempotency-Key` header is missing or not 8 to 128 characters (400).
    BadKey,
    /// The request conflicts with the history or with a replayed key (409).
    Conflict(String),
    /// The cursor does not belong to this query (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

/// A stage of the version's project with the rule for the version's service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageInfo {
    pub id: String,
    pub name: String,
    pub requirement: Requirement,
    pub release_of_record: bool,
}

/// Everything the decision needs, read under the lock.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub version_archived: bool,
    pub project_id: String,
    pub stage_active: bool,
    /// The rule for the stage and the version's service; optional without a stored rule.
    pub requirement: Requirement,
    /// Names of the active stages that are optional for the service.
    pub skippable: Vec<String>,
    /// Events of this version at this stage, oldest first.
    pub events: Vec<StageEventItem>,
    /// The newest `recorded_at` of any event of the version, to keep the history strictly ordered.
    pub last_recorded_at: Option<SystemTime>,
    /// The request and the event of an earlier call with the same key.
    pub replay: Option<(String, StageEventItem)>,
}

/// The event to append, after the rules were checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRow {
    pub project_id: String,
    pub kind: EventKind,
    pub planned_date: Option<String>,
    pub actual_at: Option<SystemTime>,
    pub reason: Option<String>,
    pub requirement_at_event: Option<Requirement>,
    pub supersedes: Option<String>,
    pub source: EventSource,
    pub recorded_at: SystemTime,
    pub recorded_by: Actor,
    /// The normalized request, kept with the key to recognize a replay.
    pub request: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Same key, same request: return the original event, record nothing.
    Replay,
    Insert(Box<NewRow>),
}

pub type Decider = Box<dyn FnOnce(&Snapshot) -> Result<Decision, StageEventError> + Send>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub event: StageEventItem,
    pub replayed: bool,
}

/// The stages of a version's project and all events of the version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    pub stages: Vec<StageInfo>,
    pub events: Vec<StageEventItem>,
}

/// Where events are kept. Every call is for one tenant; a row of another
/// tenant is never visible, even by ID. Nothing is ever updated or deleted.
pub trait StageEventRepository: ArchivedProjects {
    /// Locks the version, reads the snapshot for `stage_id` and `key`, calls
    /// `decide` once and applies its decision, all in one step. `NotFound` if
    /// the version is not in the tenant.
    fn record<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        stage_id: &'a str,
        key: &'a str,
        decide: Decider,
    ) -> Fut<'a, Result<Recorded, StageEventError>>;

    /// The history, oldest first, at most `limit + 1` events after `after`
    /// (recorded micros and ID). `NotFound` if the version is not in the tenant.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        stage_id: Option<&'a str>,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<StageEventItem>, StageEventError>>;

    /// `None` if the version is not in the tenant.
    fn overview<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Option<Overview>, StageEventError>>;

    /// [`Self::overview`] of many versions in one read, by version ID.
    /// Versions that are not in the tenant are left out.
    fn overviews<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<HashMap<String, Overview>, StageEventError>>;
}

/// The derived status of a version at one stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageStatusItem {
    pub stage_id: String,
    pub stage_name: String,
    pub requirement: Requirement,
    pub state: StageState,
    pub planned_date: Option<String>,
    pub actual_at: Option<SystemTime>,
    /// Set while the released version is rolled back from the stage.
    pub rolled_back_at: Option<SystemTime>,
}

/// The status per stage in the order of `overview.stages`, and the release time:
/// the actual time of the newest live `released` event at the release-of-record stage.
pub fn statuses(overview: &Overview) -> (Vec<StageStatusItem>, Option<SystemTime>) {
    let mut released_at = None;
    let items = overview
        .stages
        .iter()
        .map(|stage| {
            let facts: Vec<EventFacts> = overview
                .events
                .iter()
                .filter(|e| e.stage_id == stage.id)
                .map(StageEventItem::facts)
                .collect();
            let status = derive_status(&facts);
            if stage.release_of_record && status.state == StageState::Released {
                released_at = status.actual_at;
            }
            StageStatusItem {
                stage_id: stage.id.clone(),
                stage_name: stage.name.clone(),
                requirement: stage.requirement,
                state: status.state,
                planned_date: status.planned_date,
                actual_at: status.actual_at,
                rolled_back_at: status.rolled_back_at,
            }
        })
        .collect();
    (items, released_at)
}

fn problem(pointer: &str, message: &str) -> FieldProblem {
    FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }
}

/// The shape of the request, before anything is read (422).
fn check_shape(input: &NewStageEvent) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if !is_id(&input.stage_id) {
        problems.push(problem("/stageId", "must be the ID of a stage"));
    }
    if let Some(date) = &input.planned_date
        && !is_date(date)
    {
        problems.push(problem("/plannedDate", "must be a date, YYYY-MM-DD"));
    }
    if let Some(at) = &input.actual_at
        && parse_rfc3339(at).is_none()
    {
        problems.push(problem("/actualAt", tracersaurus_domain::NOT_A_TIME));
    }
    if let Some(reason) = &input.reason
        && (reason.trim().is_empty() || reason.chars().count() > REASON_MAX)
    {
        problems.push(problem("/reason", "1 to 1000 characters"));
    }
    if let Some(id) = &input.supersedes {
        if !is_id(id) {
            problems.push(problem("/supersedes", "must be the ID of an event"));
        }
        if input.reason.is_none() {
            problems.push(problem("/reason", "a correction needs a reason"));
        }
    }
    match input.kind {
        EventKind::Planned => {
            if input.planned_date.is_none() {
                problems.push(problem("/plannedDate", "a planned event needs a date"));
            }
            if input.actual_at.is_some() {
                problems.push(problem(
                    "/actualAt",
                    "only released and rolledBack events have an actual time",
                ));
            }
        }
        EventKind::Released => {
            if input.planned_date.is_some() {
                problems.push(problem("/plannedDate", "only a planned event has a date"));
            }
        }
        EventKind::Skipped => {
            if input.reason.is_none() {
                problems.push(problem("/reason", "a skipped event needs a reason"));
            }
            if input.planned_date.is_some() {
                problems.push(problem("/plannedDate", "only a planned event has a date"));
            }
            if input.actual_at.is_some() {
                problems.push(problem(
                    "/actualAt",
                    "only released and rolledBack events have an actual time",
                ));
            }
        }
        EventKind::RolledBack => {
            if input.reason.is_none() {
                problems.push(problem("/reason", "a rolledBack event needs a reason"));
            }
            if input.planned_date.is_some() {
                problems.push(problem("/plannedDate", "only a planned event has a date"));
            }
        }
    }
    problems
}

/// The request as the idempotency key remembers it. Times as sent.
fn normalized(input: &NewStageEvent) -> String {
    format!(
        "{:?}",
        (
            &input.stage_id,
            input.kind.as_str(),
            &input.planned_date,
            &input.actual_at,
            &input.reason,
            &input.supersedes,
        )
    )
}

/// REQ-EVT-006 and 012: with the new event, releases and rollbacks still
/// alternate. `target` is the event it supersedes.
fn check_order(
    events: &[StageEventItem],
    target: Option<&StageEventItem>,
    new: EventFacts,
) -> Result<(), StageEventError> {
    let superseded = |e: &StageEventItem| target.is_some_and(|t| t.id == e.id);
    // Two releases with the same time count as one. Such a pair is only made by
    // the release that takes a rollback back, or that replaces one of the two.
    let doubles = new.kind == EventKind::Released
        && events.iter().any(|e| {
            e.kind == EventKind::Released
                && e.superseded_by.is_none()
                && e.actual_at == new.actual_at
                && !superseded(e)
        });
    let allowed = || {
        target.is_some_and(|t| match t.kind {
            EventKind::Released => t.actual_at == new.actual_at,
            EventKind::RolledBack => {
                let before: Vec<_> = events.iter().map(StageEventItem::facts).collect();
                publications(&before).iter().any(|p| {
                    Some(p.released_at) == new.actual_at && p.rolled_back_at == t.actual_at
                })
            }
            EventKind::Planned | EventKind::Skipped => false,
        })
    };
    let mut after: Vec<_> = events
        .iter()
        .map(|e| {
            let mut facts = e.facts();
            facts.superseded |= superseded(e);
            facts
        })
        .collect();
    after.push(new.clone());
    if (doubles && !allowed()) || !alternates(&after) {
        return Err(StageEventError::Conflict(
            "releases and rollbacks of a version at a stage alternate by actual time: roll it \
             back before releasing it again, or supersede the event to change"
                .to_owned(),
        ));
    }
    Ok(())
}

/// The rules of the history (REQ-EVT-003, 005, 006, 007, 011, 012), against what is stored now.
fn decide(
    snapshot: &Snapshot,
    input: &NewStageEvent,
    request: &str,
    actor: &Actor,
    source: EventSource,
    now: SystemTime,
) -> Result<Decision, StageEventError> {
    if let Some((earlier, _)) = &snapshot.replay {
        return if earlier == request {
            Ok(Decision::Replay)
        } else {
            Err(StageEventError::Conflict(
                "the Idempotency-Key was used with a different request".to_owned(),
            ))
        };
    }
    if snapshot.version_archived {
        return Err(StageEventError::Conflict(
            "the version is archived and accepts no stage events".to_owned(),
        ));
    }
    if !snapshot.stage_active {
        return Err(StageEventError::Invalid(vec![problem(
            "/stageId",
            "not an active stage of the project",
        )]));
    }
    let target = match &input.supersedes {
        None => None,
        Some(id) => Some(
            snapshot
                .events
                .iter()
                .find(|e| &e.id == id)
                .ok_or_else(|| {
                    StageEventError::Invalid(vec![problem(
                        "/supersedes",
                        "must name an event of this version at this stage",
                    )])
                })?,
        ),
    };
    if target.is_some_and(|t| t.superseded_by.is_some()) {
        return Err(StageEventError::Conflict(
            "the event is superseded already".to_owned(),
        ));
    }
    if input.kind == EventKind::Skipped && snapshot.requirement == Requirement::Mandatory {
        let listed = if snapshot.skippable.is_empty() {
            "none".to_owned()
        } else {
            snapshot.skippable.join(", ")
        };
        return Err(StageEventError::Invalid(vec![problem(
            "/kind",
            &format!("a mandatory stage cannot be skipped; stages that can be skipped: {listed}"),
        )]));
    }
    if input.kind == EventKind::Skipped
        && snapshot.events.iter().any(|e| {
            e.kind == EventKind::Released
                && e.superseded_by.is_none()
                && target.is_none_or(|t| t.id != e.id)
        })
    {
        return Err(StageEventError::Conflict(
            "a live released event exists; supersede it to change it".to_owned(),
        ));
    }
    // The newest event decides a plan, so a time must move on within the history.
    let recorded_at = snapshot
        .last_recorded_at
        .map_or(now, |l| now.max(l + Duration::from_micros(1)));
    let actual_at = match input.kind {
        EventKind::Released | EventKind::RolledBack => Some(match &input.actual_at {
            Some(text) => parse_rfc3339(text).ok_or_else(|| {
                StageEventError::Invalid(vec![problem(
                    "/actualAt",
                    tracersaurus_domain::NOT_A_TIME,
                )])
            })?,
            None => recorded_at,
        }),
        EventKind::Planned | EventKind::Skipped => None,
    };
    if input.kind == EventKind::RolledBack
        && input.actual_at.is_some()
        && actual_at.is_some_and(|at| at > now)
    {
        return Err(StageEventError::Invalid(vec![problem(
            "/actualAt",
            "must not be later than the server time",
        )]));
    }
    check_order(
        &snapshot.events,
        target,
        EventFacts {
            kind: input.kind,
            planned_date: input.planned_date.clone(),
            actual_at,
            recorded_at,
            superseded: false,
        },
    )?;
    Ok(Decision::Insert(Box::new(NewRow {
        project_id: snapshot.project_id.clone(),
        kind: input.kind,
        planned_date: input.planned_date.clone(),
        actual_at,
        reason: input.reason.clone(),
        requirement_at_event: (input.kind == EventKind::Skipped).then_some(snapshot.requirement),
        supersedes: input.supersedes.clone(),
        source,
        recorded_at,
        recorded_by: actor.clone(),
        request: request.to_owned(),
    })))
}

/// A session records `manual`; an API key records `ci` (REQ-EVT-008).
pub(crate) fn source_of(context: &AuthContext) -> EventSource {
    match context.method {
        AuthMethod::Jwt | AuthMethod::Dev => EventSource::Manual,
        AuthMethod::ApiKey => EventSource::Ci,
    }
}

/// The stage event use cases.
pub struct StageEvents {
    repository: Arc<dyn StageEventRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

impl StageEvents {
    pub fn new(
        repository: Arc<dyn StageEventRepository>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            clock,
            audit,
        }
    }

    /// Records an event. `key` is the raw `Idempotency-Key` header, if sent.
    pub async fn record(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        key: Option<&str>,
        input: NewStageEvent,
    ) -> Result<Recorded, StageEventError> {
        if !is_id(service_version_id) {
            return Err(StageEventError::NotFound);
        }
        let key = key
            .filter(|k| (8..=128).contains(&k.chars().count()) && k.is_ascii())
            .ok_or(StageEventError::BadKey)?;
        let problems = check_shape(&input);
        if !problems.is_empty() {
            return Err(StageEventError::Invalid(problems));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Version(service_version_id))
            .await
            .map_err(|_| StageEventError::Unavailable)?
        {
            return Err(StageEventError::Conflict(ARCHIVED_PROJECT.to_owned()));
        }
        let request = normalized(&input);
        let actor = Actor::of(context);
        let source = source_of(context);
        let now = truncate_to_micros(self.clock.now());
        let stage_id = input.stage_id.clone();
        let decider: Decider =
            Box::new(move |snapshot| decide(snapshot, &input, &request, &actor, source, now));
        let recorded = self
            .repository
            .record(
                &context.tenant_id,
                service_version_id,
                &stage_id,
                key,
                decider,
            )
            .await?;
        if !recorded.replayed {
            self.audit.record(&AuditEvent {
                action: AuditAction::Write,
                success: true,
                tenant_id: Some(context.tenant_id.to_string()),
                user: Some(context.user_id.clone()),
                trace_id: None,
                resource: Some("stage_event".to_owned()),
                resource_id: Some(recorded.event.id.clone()),
            });
        }
        Ok(recorded)
    }

    /// One page of the history (the repository returns up to `limit + 1` events).
    pub async fn list(
        &self,
        context: &AuthContext,
        service_version_id: &str,
        stage_id: Option<&str>,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Result<Vec<StageEventItem>, StageEventError> {
        if !is_id(service_version_id) {
            return Err(StageEventError::NotFound);
        }
        if let Some(stage) = stage_id
            && !is_id(stage)
        {
            return Err(StageEventError::Invalid(vec![problem(
                "#/query/stageId",
                "must be the ID of a stage",
            )]));
        }
        if let Some((key, id)) = &after
            && (!is_id(id) || key.parse::<u64>().is_err())
        {
            return Err(StageEventError::BadCursor);
        }
        self.repository
            .list(
                &context.tenant_id,
                service_version_id,
                stage_id,
                after,
                limit,
            )
            .await
    }

    /// The derived status of a version at each active stage of its project, and
    /// its release time. `NotFound` if the version is not in the tenant.
    pub async fn status(
        &self,
        context: &AuthContext,
        service_version_id: &str,
    ) -> Result<(Vec<StageStatusItem>, Option<SystemTime>), StageEventError> {
        if !is_id(service_version_id) {
            return Err(StageEventError::NotFound);
        }
        let overview = self
            .repository
            .overview(&context.tenant_id, service_version_id)
            .await?
            .ok_or(StageEventError::NotFound)?;
        Ok(statuses(&overview))
    }

    /// [`Self::status`] of many versions in one read, by version ID. `NotFound`
    /// if any of them is not in the tenant.
    pub async fn statuses_of(
        &self,
        context: &AuthContext,
        service_version_ids: &[String],
    ) -> Result<HashMap<String, (Vec<StageStatusItem>, Option<SystemTime>)>, StageEventError> {
        let overviews = self
            .repository
            .overviews(&context.tenant_id, service_version_ids)
            .await?;
        if service_version_ids
            .iter()
            .any(|id| !overviews.contains_key(id))
        {
            return Err(StageEventError::NotFound);
        }
        Ok(overviews
            .into_iter()
            .map(|(id, overview)| (id, statuses(&overview)))
            .collect())
    }
}
