//! Release trains, members, milestones and the timeline (tasks T4.9, T4.10, T5.4;
//! REQ-TRN-001 to 012, ADR 0018). A train is a named, dated group of service
//! versions of one project. Reaching a milestone is a recorded fact and blocks
//! nothing. The timeline is derived on every read.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    FieldProblem, StageState, TenantId, check_description, check_name, days_between, is_date,
    parse_rfc3339, rfc3339, truncate_to_micros, unix_micros,
};

use crate::read_only::{ARCHIVED_PROJECT, ArchivedProjects, Owner};
use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, is_id, well_formed},
    stage_events::{Overview, StageEventRepository, statuses},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const KIND_MAX: usize = 40;
const REASON_MAX: usize = 1000;
/// The longest timeline range, in days (as for the schedule).
pub const RANGE_MAX_DAYS: i64 = 400;
/// The most trains one timeline answer holds.
pub const TIMELINE_MAX_TRAINS: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainItem {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub description: Option<String>,
    pub start_date: String,
    pub end_date: String,
    pub archived: bool,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub updated_at: Option<SystemTime>,
}

impl TrainItem {
    /// The strong validator: `updated_at` moves on every change. Quoted.
    pub fn etag(&self) -> String {
        format!(
            "\"{}\"",
            unix_micros(self.updated_at.unwrap_or(self.created_at))
        )
    }

    /// The value the list is sorted by.
    pub fn sort_key(&self, sort: TrainSort) -> String {
        match sort {
            TrainSort::StartDate => self.start_date.clone(),
            TrainSort::EndDate => self.end_date.clone(),
            TrainSort::Name => self.name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneItem {
    pub id: String,
    pub train_id: String,
    pub name: String,
    pub kind: String,
    pub planned_date: String,
    pub reached_at: Option<SystemTime>,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub updated_at: Option<SystemTime>,
}

impl MilestoneItem {
    pub fn reached(&self) -> bool {
        self.reached_at.is_some()
    }

    /// REQ-TRN-010: open and past its date, or reached on a later UTC date than planned.
    pub fn late(&self, today: &str) -> bool {
        match self.reached_at {
            None => self.planned_date.as_str() < today,
            Some(at) => rfc3339(at)[..10] > *self.planned_date.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainSort {
    StartDate,
    EndDate,
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainQuery {
    pub q: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub include_archived: bool,
    pub sort: TrainSort,
    pub descending: bool,
    /// The repository returns up to `limit + 1` rows.
    pub limit: u32,
    /// Sort key and ID of the last row of the previous page.
    pub after: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainPut {
    pub description: Option<String>,
    pub start_date: String,
    pub end_date: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrainPatch {
    pub description: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub archived: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainRecord {
    pub project_id: String,
    pub name: String,
    pub input: TrainPut,
    pub actor: Actor,
    pub at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainChange {
    pub patch: TrainPatch,
    pub at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrainLookup {
    NoProject,
    Missing,
    Found(Box<TrainItem>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneRecord {
    pub train_id: String,
    pub name: String,
    pub kind: String,
    pub planned_date: String,
    pub actor: Actor,
    pub at: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberOutcome {
    Added,
    Already,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrainError {
    /// A rule is broken; lists every field (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant: one answer (404).
    NotFound,
    /// The train is archived and takes no changes (409).
    Archived,
    /// Name taken, second version of a service, or a concurrent change (409).
    Conflict(String),
    PreconditionRequired,
    BadIfMatch,
    PreconditionFailed,
    /// The cursor does not belong to this query (400).
    BadCursor,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineQuery {
    pub from: String,
    pub to: String,
    pub project_id: Option<String>,
    pub train_id: Option<String>,
    pub service_id: Option<String>,
    pub include_archived: bool,
    /// The repository returns up to `limit + 1` trains, by start date.
    pub limit: u32,
}

/// One train with its milestones and the IDs of its member service versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineRow {
    pub train: TrainItem,
    pub milestones: Vec<MilestoneItem>,
    pub member_ids: Vec<String>,
}

/// Where trains are kept. Every call is for one tenant; a row of another
/// tenant is never visible, even by ID.
pub trait TrainRepository: ArchivedProjects {
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        name: &'a str,
    ) -> Fut<'a, Result<TrainLookup, TrainError>>;

    /// `NotFound` if the project is not in the tenant; `Conflict` if the name is taken.
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: TrainRecord,
    ) -> Fut<'a, Result<TrainItem, TrainError>>;

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<TrainItem>, TrainError>>;

    /// Applies `change` if the ETag is still `expected_etag`, in one step.
    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: TrainChange,
    ) -> Fut<'a, Result<TrainItem, TrainError>>;

    /// Trains of the project matching `query`, at most `limit + 1`. `NotFound` if the project is not in the tenant.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a TrainQuery,
    ) -> Fut<'a, Result<Vec<TrainItem>, TrainError>>;

    /// Adds the version in one step. `NotFound` for an unknown train or version,
    /// `Invalid` for a version of another project, `Conflict` if the train holds
    /// another version of the service, `Archived` for an archived train.
    fn add_member<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        service_version_id: &'a str,
        actor: Actor,
        at: SystemTime,
    ) -> Fut<'a, Result<MemberOutcome, TrainError>>;

    /// `NotFound` if the train or the membership does not exist. `Archived` for an archived train.
    fn remove_member<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<(), TrainError>>;

    /// Member service version IDs, ordered by service name. `NotFound` if the train is not in the tenant.
    fn member_ids<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
    ) -> Fut<'a, Result<Vec<String>, TrainError>>;

    /// The trains a version is in, by start date. `NotFound` if the version is not in the tenant.
    fn version_trains<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Vec<TrainItem>, TrainError>>;

    /// Earliest planned date first. `NotFound` if the train is not in the tenant.
    fn milestones<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
    ) -> Fut<'a, Result<Vec<MilestoneItem>, TrainError>>;

    /// Creates or updates by name; `true` if created. `NotFound`, `Archived`.
    fn put_milestone<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: MilestoneRecord,
    ) -> Fut<'a, Result<(MilestoneItem, bool), TrainError>>;

    /// `NotFound` for an unknown train or milestone, `Archived` for an archived train.
    fn delete_milestone<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        name: &'a str,
    ) -> Fut<'a, Result<(), TrainError>>;

    /// Sets `reached_at` if it still is `expected`; otherwise `PreconditionFailed`.
    fn set_reached<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        name: &'a str,
        expected: Option<SystemTime>,
        reached_at: SystemTime,
        at: SystemTime,
    ) -> Fut<'a, Result<MilestoneItem, TrainError>>;

    /// Trains overlapping the range, by start date, at most `limit + 1`, with milestones and member IDs.
    fn timeline<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a TimelineQuery,
    ) -> Fut<'a, Result<Vec<TimelineRow>, TrainError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageWindowItem {
    pub stage_id: String,
    pub stage_name: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineTrainItem {
    pub train: TrainItem,
    pub milestones: Vec<MilestoneItem>,
    pub windows: Vec<StageWindowItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeline {
    pub items: Vec<TimelineTrainItem>,
    pub truncated: bool,
}

fn problem(pointer: &str, message: &str) -> FieldProblem {
    FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }
}

fn check_dates(start: Option<&str>, end: Option<&str>) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    for (pointer, value) in [("/startDate", start), ("/endDate", end)] {
        if value.is_some_and(|d| !is_date(d)) {
            problems.push(problem(pointer, "must be a date, YYYY-MM-DD"));
        }
    }
    problems
}

fn check_train(name: &str, description: Option<&str>, start: &str, end: &str) -> Vec<FieldProblem> {
    let mut problems: Vec<FieldProblem> = check_name("#/path/name", name).into_iter().collect();
    if let Some(p) = description.and_then(|d| check_description("/description", d)) {
        problems.push(p);
    }
    problems.extend(check_dates(Some(start), Some(end)));
    if problems.is_empty() && end < start {
        problems.push(problem("/endDate", "must not be before startDate"));
    }
    problems
}

fn date_of(at: SystemTime) -> String {
    rfc3339(at)[..10].to_owned()
}

/// The train use cases.
pub struct Trains {
    repository: Arc<dyn TrainRepository>,
    events: Arc<dyn StageEventRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

impl Trains {
    pub fn new(
        repository: Arc<dyn TrainRepository>,
        events: Arc<dyn StageEventRepository>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            events,
            clock,
            audit,
        }
    }

    fn audited(&self, context: &AuthContext, resource: &str, id: &str) {
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some(resource.to_owned()),
            resource_id: Some(id.to_owned()),
        });
    }

    fn actor(context: &AuthContext) -> Actor {
        Actor::of(context)
    }

    fn now(&self) -> SystemTime {
        truncate_to_micros(self.clock.now())
    }

    /// The ETag is the update time, so it must move on every change.
    fn next_time(&self, current: &TrainItem) -> SystemTime {
        let last = current.updated_at.unwrap_or(current.created_at);
        self.now().max(last + Duration::from_micros(1))
    }

    /// Today as a UTC date.
    pub fn today(&self) -> String {
        date_of(self.clock.now())
    }

    /// Creates or updates a train by name; `true` if created. `if_match`, when sent, is checked first.
    pub async fn put(
        &self,
        context: &AuthContext,
        project_id: &str,
        name: &str,
        if_match: Option<&str>,
        input: TrainPut,
    ) -> Result<(TrainItem, bool), TrainError> {
        if !is_id(project_id) {
            return Err(TrainError::NotFound);
        }
        let problems = check_train(
            name,
            input.description.as_deref(),
            &input.start_date,
            &input.end_date,
        );
        if !problems.is_empty() {
            return Err(TrainError::Invalid(problems));
        }
        if let Some(expected) = if_match
            && !well_formed(expected)
        {
            return Err(TrainError::BadIfMatch);
        }
        for _ in 0..2 {
            match self
                .repository
                .find(&context.tenant_id, project_id, name)
                .await?
            {
                TrainLookup::NoProject => return Err(TrainError::NotFound),
                TrainLookup::Missing => {
                    if if_match.is_some() {
                        return Err(TrainError::PreconditionFailed);
                    }
                    if self
                        .repository
                        .in_archived_project(&context.tenant_id, Owner::Project(project_id))
                        .await
                        .map_err(|_| TrainError::Unavailable)?
                    {
                        return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
                    }
                    let record = TrainRecord {
                        project_id: project_id.to_owned(),
                        name: name.to_owned(),
                        input: input.clone(),
                        actor: Self::actor(context),
                        at: self.now(),
                    };
                    match self.repository.create(&context.tenant_id, record).await {
                        Ok(made) => {
                            self.audited(context, "release_train", &made.id);
                            return Ok((made, true));
                        }
                        Err(TrainError::Conflict(_)) => continue,
                        Err(other) => return Err(other),
                    }
                }
                TrainLookup::Found(current) => {
                    let current = *current;
                    if if_match.is_some_and(|e| e != current.etag()) {
                        return Err(TrainError::PreconditionFailed);
                    }
                    if self
                        .repository
                        .in_archived_project(&context.tenant_id, Owner::Project(project_id))
                        .await
                        .map_err(|_| TrainError::Unavailable)?
                    {
                        return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
                    }
                    if current.archived {
                        return Err(TrainError::Archived);
                    }
                    let description_differs = input
                        .description
                        .as_ref()
                        .is_some_and(|d| current.description.as_ref() != Some(d));
                    if !description_differs
                        && input.start_date == current.start_date
                        && input.end_date == current.end_date
                    {
                        return Ok((current, false));
                    }
                    let change = TrainChange {
                        patch: TrainPatch {
                            description: input.description.clone(),
                            start_date: Some(input.start_date.clone()),
                            end_date: Some(input.end_date.clone()),
                            archived: None,
                        },
                        at: self.next_time(&current),
                    };
                    match self
                        .repository
                        .update(&context.tenant_id, &current.id, &current.etag(), change)
                        .await
                    {
                        Ok(updated) => {
                            self.audited(context, "release_train", &updated.id);
                            return Ok((updated, false));
                        }
                        Err(TrainError::PreconditionFailed) if if_match.is_none() => continue,
                        Err(other) => return Err(other),
                    }
                }
            }
        }
        Err(TrainError::Conflict(
            "the train was changed at the same time".to_owned(),
        ))
    }

    pub async fn get(&self, context: &AuthContext, id: &str) -> Result<TrainItem, TrainError> {
        if !is_id(id) {
            return Err(TrainError::NotFound);
        }
        self.repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(TrainError::NotFound)
    }

    pub async fn update(
        &self,
        context: &AuthContext,
        id: &str,
        if_match: Option<&str>,
        patch: TrainPatch,
    ) -> Result<TrainItem, TrainError> {
        let current = self.get(context, id).await?;
        let expected = if_match.ok_or(TrainError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(TrainError::BadIfMatch);
        }
        if expected != current.etag() {
            return Err(TrainError::PreconditionFailed);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Train(id))
            .await
            .map_err(|_| TrainError::Unavailable)?
        {
            return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
        }
        let mut problems = Vec::new();
        if patch == TrainPatch::default() {
            problems.push(problem("", "at least one field"));
        }
        if let Some(p) = patch
            .description
            .as_deref()
            .and_then(|d| check_description("/description", d))
        {
            problems.push(p);
        }
        problems.extend(check_dates(
            patch.start_date.as_deref(),
            patch.end_date.as_deref(),
        ));
        if problems.is_empty() {
            let start = patch.start_date.as_ref().unwrap_or(&current.start_date);
            let end = patch.end_date.as_ref().unwrap_or(&current.end_date);
            if end < start {
                problems.push(problem("/endDate", "must not be before startDate"));
            }
        }
        if !problems.is_empty() {
            return Err(TrainError::Invalid(problems));
        }
        // Only archiving or restoring is allowed on an archived train.
        if current.archived && patch.archived != Some(false) {
            return Err(TrainError::Archived);
        }
        let change = TrainChange {
            patch,
            at: self.next_time(&current),
        };
        let updated = self
            .repository
            .update(&context.tenant_id, id, expected, change)
            .await?;
        self.audited(context, "release_train", &updated.id);
        Ok(updated)
    }

    pub async fn list(
        &self,
        context: &AuthContext,
        project_id: &str,
        query: TrainQuery,
    ) -> Result<Vec<TrainItem>, TrainError> {
        if !is_id(project_id) {
            return Err(TrainError::NotFound);
        }
        let mut problems = Vec::new();
        for (pointer, value) in [("#/query/from", &query.from), ("#/query/to", &query.to)] {
            if value.as_deref().is_some_and(|d| !is_date(d)) {
                problems.push(problem(pointer, "must be a date, YYYY-MM-DD"));
            }
        }
        if query.from.is_some() != query.to.is_some() {
            problems.push(problem("#/query/from", "give from and to together"));
        }
        if !problems.is_empty() {
            return Err(TrainError::Invalid(problems));
        }
        if let Some((_, id)) = &query.after
            && !is_id(id)
        {
            return Err(TrainError::BadCursor);
        }
        self.repository
            .list(&context.tenant_id, project_id, &query)
            .await
    }

    pub async fn add_member(
        &self,
        context: &AuthContext,
        train_id: &str,
        service_version_id: &str,
    ) -> Result<MemberOutcome, TrainError> {
        if !is_id(train_id) || !is_id(service_version_id) {
            return Err(TrainError::NotFound);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Train(train_id))
            .await
            .map_err(|_| TrainError::Unavailable)?
        {
            return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
        }
        let outcome = self
            .repository
            .add_member(
                &context.tenant_id,
                train_id,
                service_version_id,
                Self::actor(context),
                self.now(),
            )
            .await?;
        if outcome == MemberOutcome::Added {
            self.audited(context, "train_member", service_version_id);
        }
        Ok(outcome)
    }

    pub async fn remove_member(
        &self,
        context: &AuthContext,
        train_id: &str,
        service_version_id: &str,
    ) -> Result<(), TrainError> {
        if !is_id(train_id) || !is_id(service_version_id) {
            return Err(TrainError::NotFound);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Train(train_id))
            .await
            .map_err(|_| TrainError::Unavailable)?
        {
            return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
        }
        self.repository
            .remove_member(&context.tenant_id, train_id, service_version_id)
            .await?;
        self.audited(context, "train_member", service_version_id);
        Ok(())
    }

    pub async fn member_ids(
        &self,
        context: &AuthContext,
        train_id: &str,
    ) -> Result<Vec<String>, TrainError> {
        if !is_id(train_id) {
            return Err(TrainError::NotFound);
        }
        self.repository
            .member_ids(&context.tenant_id, train_id)
            .await
    }

    pub async fn version_trains(
        &self,
        context: &AuthContext,
        service_version_id: &str,
    ) -> Result<Vec<TrainItem>, TrainError> {
        if !is_id(service_version_id) {
            return Err(TrainError::NotFound);
        }
        self.repository
            .version_trains(&context.tenant_id, service_version_id)
            .await
    }

    pub async fn milestones(
        &self,
        context: &AuthContext,
        train_id: &str,
    ) -> Result<Vec<MilestoneItem>, TrainError> {
        if !is_id(train_id) {
            return Err(TrainError::NotFound);
        }
        self.repository
            .milestones(&context.tenant_id, train_id)
            .await
    }

    /// Creates or updates a milestone by name; `true` if created.
    pub async fn put_milestone(
        &self,
        context: &AuthContext,
        train_id: &str,
        name: &str,
        kind: Option<String>,
        planned_date: String,
    ) -> Result<(MilestoneItem, bool), TrainError> {
        if !is_id(train_id) {
            return Err(TrainError::NotFound);
        }
        let mut problems: Vec<FieldProblem> = check_name("#/path/name", name).into_iter().collect();
        if !is_date(&planned_date) {
            problems.push(problem("/plannedDate", "must be a date, YYYY-MM-DD"));
        }
        if kind
            .as_deref()
            .is_some_and(|k| k.chars().count() > KIND_MAX)
        {
            problems.push(problem("/kind", "at most 40 characters"));
        }
        if !problems.is_empty() {
            return Err(TrainError::Invalid(problems));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Train(train_id))
            .await
            .map_err(|_| TrainError::Unavailable)?
        {
            return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
        }
        let (item, created) = self
            .repository
            .put_milestone(
                &context.tenant_id,
                MilestoneRecord {
                    train_id: train_id.to_owned(),
                    name: name.to_owned(),
                    kind: kind.unwrap_or_default(),
                    planned_date,
                    actor: Self::actor(context),
                    at: self.now(),
                },
            )
            .await?;
        self.audited(context, "train_milestone", &item.id);
        Ok((item, created))
    }

    pub async fn delete_milestone(
        &self,
        context: &AuthContext,
        train_id: &str,
        name: &str,
    ) -> Result<(), TrainError> {
        if !is_id(train_id) {
            return Err(TrainError::NotFound);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Train(train_id))
            .await
            .map_err(|_| TrainError::Unavailable)?
        {
            return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
        }
        self.repository
            .delete_milestone(&context.tenant_id, train_id, name)
            .await?;
        self.audited(context, "train_milestone", name);
        Ok(())
    }

    /// REQ-TRN-009: the first time is recorded as given; a different later time needs a reason.
    pub async fn reached(
        &self,
        context: &AuthContext,
        train_id: &str,
        name: &str,
        reached_at: Option<&str>,
        reason: Option<&str>,
    ) -> Result<MilestoneItem, TrainError> {
        if !is_id(train_id) {
            return Err(TrainError::NotFound);
        }
        let mut problems = Vec::new();
        let given = match reached_at {
            None => None,
            Some(text) => {
                let parsed = parse_rfc3339(text).map(truncate_to_micros);
                if parsed.is_none() {
                    problems.push(problem("/reachedAt", tracersaurus_domain::NOT_A_TIME));
                }
                parsed
            }
        };
        if reason.is_some_and(|r| r.trim().is_empty() || r.chars().count() > REASON_MAX) {
            problems.push(problem("/reason", "1 to 1000 characters"));
        }
        if !problems.is_empty() {
            return Err(TrainError::Invalid(problems));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Train(train_id))
            .await
            .map_err(|_| TrainError::Unavailable)?
        {
            return Err(TrainError::Conflict(ARCHIVED_PROJECT.to_owned()));
        }
        let at = self.now();
        let new = given.unwrap_or(at);
        for _ in 0..2 {
            let current = self
                .repository
                .milestones(&context.tenant_id, train_id)
                .await?
                .into_iter()
                .find(|m| m.name == name)
                .ok_or(TrainError::NotFound)?;
            if current.reached_at == Some(new) {
                return Ok(current);
            }
            // Without a time in the request, a milestone reached already stays as it is.
            if current.reached_at.is_some() && given.is_none() {
                return Ok(current);
            }
            if current.reached_at.is_some() && reason.is_none() {
                return Err(TrainError::Invalid(vec![problem(
                    "/reason",
                    "a different reached time needs a reason",
                )]));
            }
            match self
                .repository
                .set_reached(
                    &context.tenant_id,
                    train_id,
                    name,
                    current.reached_at,
                    new,
                    at,
                )
                .await
            {
                Ok(item) => {
                    self.audited(context, "train_milestone", &item.id);
                    return Ok(item);
                }
                Err(TrainError::PreconditionFailed) => continue,
                Err(other) => return Err(other),
            }
        }
        Err(TrainError::Conflict(
            "the milestone was changed at the same time".to_owned(),
        ))
    }

    /// The timeline of a range (REQ-TRN-011, 012).
    pub async fn timeline(
        &self,
        context: &AuthContext,
        query: TimelineQuery,
    ) -> Result<Timeline, TrainError> {
        let mut problems = Vec::new();
        for (pointer, value) in [("#/query/from", &query.from), ("#/query/to", &query.to)] {
            if !is_date(value) {
                problems.push(problem(pointer, "must be a date, YYYY-MM-DD"));
            }
        }
        for (pointer, value) in [
            ("#/query/projectId", &query.project_id),
            ("#/query/trainId", &query.train_id),
            ("#/query/serviceId", &query.service_id),
        ] {
            if value.as_deref().is_some_and(|v| !is_id(v)) {
                problems.push(problem(pointer, "must be an ID"));
            }
        }
        if !problems.is_empty() {
            return Err(TrainError::Invalid(problems));
        }
        match days_between(&query.from, &query.to) {
            Some(days) if (0..RANGE_MAX_DAYS).contains(&days) => {}
            _ => {
                return Err(TrainError::Invalid(vec![problem(
                    "#/query/to",
                    "must not be before from, and the range is at most 400 days",
                )]));
            }
        }
        let limit = TIMELINE_MAX_TRAINS;
        let mut rows = self
            .repository
            .timeline(&context.tenant_id, &TimelineQuery { limit, ..query })
            .await?;
        let truncated = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        // One read for the members of all trains, not one for each.
        let member_ids: Vec<String> = rows.iter().flat_map(|r| r.member_ids.clone()).collect();
        let overviews = self
            .events
            .overviews(&context.tenant_id, &member_ids)
            .await
            .map_err(|_| TrainError::Unavailable)?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let windows = windows(&overviews, &row.member_ids);
            items.push(TimelineTrainItem {
                train: row.train,
                milestones: row.milestones,
                windows,
            });
        }
        Ok(Timeline { items, truncated })
    }
}

/// Per stage, the earliest and latest planned or actual date of the members.
fn windows(overviews: &HashMap<String, Overview>, member_ids: &[String]) -> Vec<StageWindowItem> {
    let mut windows: Vec<StageWindowItem> = Vec::new();
    let mut order: Vec<(String, String)> = Vec::new();
    for overview in member_ids.iter().filter_map(|id| overviews.get(id)) {
        let (items, _) = statuses(overview);
        for item in items {
            if !order.iter().any(|(s, _)| *s == item.stage_id) {
                order.push((item.stage_id.clone(), item.stage_name.clone()));
            }
            let date = match item.state {
                StageState::Planned => item.planned_date.clone(),
                StageState::Released => item.actual_at.map(date_of),
                _ => None,
            };
            let Some(date) = date else { continue };
            match windows.iter_mut().find(|w| w.stage_id == item.stage_id) {
                Some(w) => {
                    if date < w.from {
                        w.from.clone_from(&date);
                    }
                    if date > w.to {
                        w.to = date;
                    }
                }
                None => windows.push(StageWindowItem {
                    stage_id: item.stage_id,
                    stage_name: item.stage_name,
                    from: date.clone(),
                    to: date,
                }),
            }
        }
    }
    windows.sort_by_key(|w| order.iter().position(|(s, _)| *s == w.stage_id));
    windows
}
